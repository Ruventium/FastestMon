//! Optional PresentMon 3.4 frame-event API from Intel's locally installed SDK.
//! The worker owns the loader, session and query. The window only drains a bounded queue.
use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::null_mut,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::*,
};

type Handle = *mut c_void;
type Version = unsafe extern "C" fn(*mut [u16; 20]) -> u32;
type Open = unsafe extern "C" fn(*mut Handle) -> u32;
type Release = unsafe extern "C" fn(Handle) -> u32;

type Command = unsafe extern "C" fn(Handle, u32) -> u32;
type Register = unsafe extern "C" fn(Handle, *mut Handle, *mut Element, u64, *mut u32) -> u32;
type Consume = unsafe extern "C" fn(Handle, u32, *mut u8, *mut u32) -> u32;
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Element {
    metric: u32,
    stat: u32,
    device: u32,
    index: u32,
    offset: u64,
    size: u64,
}
const _: () = assert!(size_of::<Element>() == 32);

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
#[path = "generation.rs"]
#[allow(dead_code)] // The standalone diagnostic has no overlay.
pub mod generation;

// Closing a session can block inside the vendor DLL. Only SDK workers may
// wait for ownership. Keep the permit through Session::drop and FreeLibrary
// so a stuck shutdown cannot accumulate new sessions on every focus change.
static SDK_OWNER: Mutex<()> = Mutex::new(());
static CLOSING: Mutex<Option<Instant>> = Mutex::new(None);

fn acquire_session<'a>(
    owner: &'a Mutex<()>,
    stop: &Receiver<()>,
    timeout: Duration,
) -> Option<MutexGuard<'a, ()>> {
    let start = Instant::now();
    loop {
        if !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return None;
        }
        match owner.try_lock() {
            // Cancellation can race the previous owner's release. Once the
            // exit barrier sees an idle SDK no queued worker may reopen it.
            Ok(guard) => {
                return matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)).then_some(guard);
            }
            Err(std::sync::TryLockError::Poisoned(_)) => return None,
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        let delay = timeout
            .checked_sub(start.elapsed())?
            .min(Duration::from_millis(10));
        if !matches!(
            stop.recv_timeout(delay),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return None;
        }
    }
}

// Only call after the last capture/tracker has been dropped, all files
// flushed and the UI destroyed. Windows kills other threads before DLL
// detach. If the SDK is still active, its detach can then wait forever on
// a completion port whose producer no longer exists.
pub fn finish_process(exit_code: u32) {
    let (_keep_alive, stop) = mpsc::channel();
    if acquire_session(&SDK_OWNER, &stop, Duration::from_secs(2)).is_none() {
        // Last resort for this process only. Skip DLL detach if the SDK
        // never returned ownership. Keep the original command exit status.
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        unsafe {
            TerminateProcess(GetCurrentProcess(), exit_code);
        }
    }
}

// Report once per slow close. Never hold this lock across a DLL call.
#[allow(dead_code)] // Only the interactive monitor writes the local warning.
pub fn take_slow_close() -> Option<Duration> {
    let mut started = CLOSING.try_lock().ok()?;
    let elapsed = started.as_ref()?.elapsed();
    if elapsed < Duration::from_secs(2) {
        return None;
    }
    *started = None;
    Some(elapsed)
}

struct Session {
    display_offsets: Option<(usize, usize)>,
    latency_offsets: [Option<usize>; 2],
    _dll: Library,
    session: Handle,
    query: Handle,
    pid: u32,
    close: Release,
    free: Release,
    stop: Command,
    consume: Consume,
    stride: usize,
    chain: usize,
    stamp: usize,
    frequency: f64,
    flush_status: u32,
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            if self.pid != 0 {
                (self.stop)(self.session, self.pid);
            }
            if !self.query.is_null() {
                (self.free)(self.query);
            }
            if let Ok(mut at) = CLOSING.lock() {
                *at = Some(Instant::now());
            }
            (self.close)(self.session);
            if let Ok(mut at) = CLOSING.lock() {
                *at = None;
            }
        }
    }
}
pub fn loader_path() -> Option<PathBuf> {
    let base = crate::console::install_root()?;
    ["SDK", "PresentMonApplication"]
        .into_iter()
        .map(|dir| base.join(dir).join("PresentMonAPI2Loader.dll"))
        .find(|p| p.is_absolute() && p.is_file())
}
fn valid_elements(elements: &[Element], stride: u32) -> bool {
    (16..=4096).contains(&stride)
        && elements.iter().enumerate().all(|(index, e)| {
            let expected_size = if index == 2 { 4 } else { 8 };
            e.size == expected_size
                && e.offset <= u64::from(stride) - e.size
                && elements[..index]
                    .iter()
                    .all(|p| e.offset + e.size <= p.offset || p.offset + p.size <= e.offset)
        })
}

impl Session {
    fn open(pid: u32, display: bool, latency: bool) -> Option<Self> {
        let path = loader_path()?;
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Each symbol uses the x64 ABI from the installed PresentMonAPI.h.
        // Check the version and all returned blob offsets before decoding any samples.
        unsafe {
            let module = LoadLibraryExW(
                path.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let library = Library(module);
            macro_rules! symbol {
                ($name:expr,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module, $name.as_ptr().cast())?,
                    )
                };
            }
            let version = symbol!(c"pmGetApiVersion", Version);
            let mut v = [0u16; 20];
            if version(&mut v) != 0 || v[0] != 3 || v[1] < 4 {
                return None;
            }
            let open = symbol!(c"pmOpenSession", Open);
            let close = symbol!(c"pmCloseSession", Release);
            let register = symbol!(c"pmRegisterFrameQuery", Register);
            let free = symbol!(c"pmFreeFrameQuery", Release);
            let start = symbol!(c"pmStartTrackingProcess", Command);
            let stop = symbol!(c"pmStopTrackingProcess", Command);
            let consume = symbol!(c"pmConsumeFrames", Consume);
            let period = symbol!(c"pmSetEtwFlushPeriod", Command);
            let frequency = crate::frames::qpc_frequency()?;
            let mut session = null_mut();
            if open(&mut session) != 0 || session.is_null() {
                return None;
            }
            let mut out = Self {
                display_offsets: None,
                latency_offsets: [None; 2],
                _dll: library,
                session,
                query: null_mut(),
                pid: 0,
                close,
                free,
                stop,
                consume,
                stride: 0,
                chain: 0,
                stamp: 0,
                frequency,
                flush_status: 0,
            };
            // SDK 3.4 metric IDs: swap-chain and Present QPC, frame type and
            // displayed duration, display latency and all-input-to-photon.
            // A failed optional registration must not disable frame collection.
            let counts: &[usize] = if !display {
                &[2]
            } else if latency {
                &[6, 5, 4, 2]
            } else {
                &[4, 2]
            };
            for &count in counts {
                let mut elements = [1, 77, 63, 17, 24, 65].map(|metric| Element {
                    metric,
                    ..Default::default()
                });
                let mut stride = 0;
                let mut query = null_mut();
                let rc = register(
                    session,
                    &mut query,
                    elements.as_mut_ptr(),
                    count as u64,
                    &mut stride,
                );
                if rc != 0 || query.is_null() || !valid_elements(&elements[..count], stride) {
                    if !query.is_null() {
                        free(query);
                    }
                    continue;
                }
                out.query = query;
                out.stride = stride as usize;
                out.chain = elements[0].offset as usize;
                out.stamp = elements[1].offset as usize;
                if count >= 4 {
                    out.display_offsets =
                        Some((elements[2].offset as usize, elements[3].offset as usize));
                }
                if count >= 5 {
                    out.latency_offsets[0] = Some(elements[4].offset as usize);
                }
                if count >= 6 {
                    out.latency_offsets[1] = Some(elements[5].offset as usize);
                }
                break;
            }
            if out.query.is_null() {
                return None;
            }
            // Request a short flush before activating the stream. The service
            // chooses its initial wake-up interval when tracking starts.
            out.flush_status = period(session, 16);
            if start(session, pid) != 0 {
                return None;
            }
            out.pid = pid;

            Some(out)
        }
    }
}
#[derive(Default)]
struct Stream {
    chains: crate::chains::Selector,
    start: u64,
}
impl Stream {
    fn interval(&mut self, chain: u64, stamp: u64, frequency: f64) -> Option<f64> {
        if stamp < self.start {
            return None;
        }
        let previous = self.chains.observe(chain, stamp, frequency)?;
        if previous == 0 {
            return None;
        }
        let ms = (stamp - previous) as f64 * 1000. / frequency;
        (ms < 1800.).then_some(ms)
    }
}
// Measure the SDK before the window queue, so a delayed producer and a
// slow repaint can be distinguished using an ordinary diagnostic report.
#[derive(Default)]
pub(crate) struct Counters {
    pub(crate) trace: Option<Arc<Trace>>,
    sessions: AtomicU32,
    raw_events: AtomicU32,
    intervals: AtomicU32,
    max_batch: AtomicU32,
    skipped_history: AtomicU32,
    flush_status: AtomicU32,
    last_flush_error: AtomicU32,
    flush_requests: AtomicU32,
    delayed_packets: AtomicU32,
    delayed_empty_polls: AtomicU32,
    longest_call_us: AtomicU32,
    longest_gap_ms: AtomicU32,
    longest_poll_ms: AtomicU32,
    most_empty_polls: AtomicU32,
    dropped: AtomicU32,
}

// Optional smoke-test evidence. No disk I/O on the SDK worker, no process
// names, pointers or chain addresses. Keep bounded even on a full-buffer loop.
#[derive(Default)]
pub(crate) struct Trace {
    batches: std::sync::Mutex<Vec<Poll>>,
    lost: AtomicU32,
}
struct Poll {
    session: u32,
    begin: u64,
    end: u64,
    rc: u32,
    stamps: Vec<u64>,
}
impl Trace {
    fn record(&self, poll: Poll) {
        if let Ok(mut batches) = self.batches.try_lock()
            && batches.len() < 16384
        {
            batches.push(poll);
        } else {
            self.lost.fetch_add(1, Relaxed);
        }
    }
    #[allow(dead_code)] // Standalone diagnostics never enable the trace.
    pub(crate) fn report(&self, log: &mut String) -> Option<Vec<u64>> {
        use std::fmt::Write;
        let Ok(mut guard) = self.batches.lock() else {
            return None;
        };
        let polls = std::mem::take(&mut *guard);
        let lost = self.lost.load(Relaxed);
        drop(guard);
        let _ = writeln!(log, "sdk_trace_polls={} trace_drops={lost}", polls.len());
        for p in &polls {
            let _ = writeln!(
                log,
                "sdk_poll={} begin_qpc={} end_qpc={} rc={} present_qpc={:?}",
                p.session, p.begin, p.end, p.rc, p.stamps
            );
        }
        let valid = !polls.is_empty()
            && lost == 0
            && polls
                .iter()
                .all(|p| p.rc == 0 && p.begin != 0 && p.end >= p.begin);
        valid.then(|| {
            let mut raw: Vec<_> = polls.into_iter().flat_map(|p| p.stamps).collect();
            raw.sort_unstable();
            raw
        })
    }
}

#[test]
fn trace_retains_empty_polls_and_rejects_missing_or_failed_reads() {
    let trace = Trace::default();
    let poll = |rc| Poll {
        session: 1,
        begin: 50,
        end: 51,
        rc,
        stamps: vec![],
    };
    let mut log = String::new();
    assert!(trace.report(&mut log).is_none());
    trace.record(poll(0));
    trace.record(Poll {
        stamps: vec![10, 20],
        ..poll(0)
    });
    assert_eq!(trace.report(&mut log), Some(vec![10, 20]));
    assert!(log.contains("sdk_trace_polls=2 trace_drops=0"));
    assert!(log.contains("rc=0 present_qpc=[]"));
    assert!(log.contains("rc=0 present_qpc=[10, 20]"));
    trace.record(poll(5));
    assert!(trace.report(&mut log).is_none());
    let guard = trace.batches.lock().unwrap();
    trace.record(poll(0));
    drop(guard);
    trace.record(poll(0));
    assert!(trace.report(&mut log).is_none());
    assert!(log.contains("sdk_trace_polls=1 trace_drops=1"));
}

pub struct Service {
    // Session-local: cumulative counters survive reconnects, liveness must not.
    latest_submission: Arc<AtomicU64>,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
    pub ready: Receiver<bool>,
    pub display_events: Receiver<Vec<generation::DisplayEvent>>,
}
impl Counters {
    fn record_flush(&self, status: u32) {
        self.flush_requests.fetch_add(1, Relaxed);
        self.flush_status.store(status, Relaxed);
        if status != 0 {
            self.last_flush_error.store(status, Relaxed);
        }
    }
    fn record_gap(&self, elapsed: Duration, empty_polls: u32) {
        let ms = elapsed.as_millis().min(u32::MAX as u128) as u32;
        self.longest_gap_ms.fetch_max(ms, Relaxed);
        if ms >= 500 {
            self.delayed_packets.fetch_add(1, Relaxed);
            self.delayed_empty_polls.fetch_max(empty_polls, Relaxed);
        }
    }
    pub(crate) fn diagnostics(&self) -> String {
        let c = self;
        if c.sessions.load(Relaxed) == 0 {
            return String::new();
        }
        format!(
            "sdk_prestart={} sdk_flush_rc={} sdk_max_call_us={} sdk_max_gap_ms={} sdk_queue_drops={} sdk_raw={} sdk_intervals={} sdk_max_batch={} sdk_sessions={} sdk_max_poll_ms={} sdk_max_empty_polls={} sdk_flush_requests={} sdk_last_flush_error={} sdk_gaps_500ms={} sdk_max_empty_before_gap={}",
            c.skipped_history.load(Relaxed),
            c.flush_status.load(Relaxed),
            c.longest_call_us.load(Relaxed),
            c.longest_gap_ms.load(Relaxed),
            c.dropped.load(Relaxed),
            c.raw_events.load(Relaxed),
            c.intervals.load(Relaxed),
            c.max_batch.load(Relaxed),
            c.sessions.load(Relaxed),
            c.longest_poll_ms.load(Relaxed),
            c.most_empty_polls.load(Relaxed),
            c.flush_requests.load(Relaxed),
            c.last_flush_error.load(Relaxed),
            c.delayed_packets.load(Relaxed),
            c.delayed_empty_polls.load(Relaxed)
        )
    }
}
#[test]
fn empty_reconnect_keeps_the_previous_delivery_gap() {
    let stats = Counters::default();
    assert!(stats.diagnostics().is_empty());
    stats.sessions.fetch_add(1, Relaxed);
    stats.raw_events.fetch_add(42, Relaxed);
    stats.record_gap(Duration::from_millis(1007), 31);
    stats.sessions.fetch_add(1, Relaxed);
    let report = stats.diagnostics();
    assert!(report.contains("sdk_max_gap_ms=1007 "));
    assert!(report.contains("sdk_raw=42 "));
    assert!(report.contains("sdk_sessions=2"));
}
#[test]
fn successful_reconnect_preserves_errors_and_only_counts_late_streaks() {
    let stats = Counters::default();
    stats.sessions.fetch_add(1, Relaxed);
    stats.record_flush(5);
    stats.record_gap(Duration::from_millis(1007), 31);
    stats.sessions.fetch_add(1, Relaxed);
    stats.record_flush(0);
    stats.record_gap(Duration::from_millis(499), 40);
    stats.record_gap(Duration::from_millis(500), 15);
    let report = stats.diagnostics();
    assert!(report.contains("sdk_flush_rc=0 "));
    assert!(report.contains("sdk_flush_requests=2 sdk_last_flush_error=5 "));
    assert!(report.contains("sdk_gaps_500ms=2 sdk_max_empty_before_gap=31"));
}
fn recent_submission(now: u64, stamp: u64, frequency: f64) -> bool {
    stamp != 0
        && now
            .checked_sub(stamp)
            .is_some_and(|age| age as f64 * 1000. < frequency * 350.)
}

#[test]
fn submission_age_rejects_missing_future_and_expired_timestamps() {
    for (stamp, expected) in [
        (0, false),
        (1001, false),
        (1000, true),
        (651, true),
        (650, false),
    ] {
        assert_eq!(recent_submission(1000, stamp, 1000.), expected);
    }
}

impl Service {
    pub(super) fn has_recent_submission(&self) -> bool {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            return false;
        }
        let stamp = self.latest_submission.load(Relaxed);
        crate::frames::qpc_frequency()
            .is_some_and(|frequency| recent_submission(crate::frames::qpc_now(), stamp, frequency))
    }
    #[cfg(test)]
    pub fn silent_for_test() -> Self {
        let (stop, _) = mpsc::channel();
        let (signal, ready) = mpsc::channel();
        signal.send(true).unwrap();
        Self {
            latest_submission: Arc::default(),
            stop,
            worker: None,
            ready,
            display_events: mpsc::sync_channel(1).1,
        }
    }
    pub fn start(
        pid: u32,
        display: bool,
        latency: bool,
        stats: Arc<Counters>,
    ) -> (Self, Receiver<crate::frames::Interval>) {
        let (sender, receiver) = mpsc::sync_channel(4096);
        let (display_sender, display_events) = mpsc::sync_channel(16);
        let (stop, end) = mpsc::channel();
        let (signal, ready) = mpsc::channel();
        // One set of counters per capture target. A fresh SDK session during
        // the probe drain must not overwrite the previous delivery history.
        let session_id = stats.sessions.fetch_add(1, Relaxed).wrapping_add(1);
        // A second client can already own a shared ring containing several
        // seconds of this PID's frames. Start at this request, never at ring 0.
        let start = crate::frames::qpc_now();
        let latest_submission = Arc::new(AtomicU64::new(0));
        let published = latest_submission.clone();
        let worker = thread::spawn(move || {
            let Some(_owner) = acquire_session(&SDK_OWNER, &end, Duration::from_millis(250)) else {
                let _ = signal.send(false);
                return;
            };
            let Some(s) = Session::open(pid, display, latency) else {
                let _ = signal.send(false);
                return;
            };
            stats.record_flush(s.flush_status);
            let _ = signal.send(true);
            const LIMIT: usize = 256;
            let mut buf = vec![0u64; (LIMIT * s.stride).div_ceil(8)];
            let mut stream = Stream {
                start,
                ..Default::default()
            };
            let mut decoder = generation::Decoder::new(start);
            let mut display_discontinuity = false;
            let mut received = false;
            let mut last_packet = Instant::now();
            let mut last_poll = last_packet;
            let mut empty_polls = 0u32;
            loop {
                let mut count = LIMIT as u32;
                // pmConsumeFrames fills at most count records of the registered stride.
                let begin = stats.trace.as_ref().map(|_| crate::frames::qpc_now());
                let call = Instant::now();
                // Separate a stalled worker from repeated successful reads with no data.
                stats.longest_poll_ms.fetch_max(
                    call.duration_since(last_poll)
                        .as_millis()
                        .min(u32::MAX as u128) as u32,
                    Relaxed,
                );
                last_poll = call;
                let rc = unsafe { (s.consume)(s.query, pid, buf.as_mut_ptr().cast(), &mut count) };
                stats.longest_call_us.fetch_max(
                    call.elapsed().as_micros().min(u32::MAX as u128) as u32,
                    Relaxed,
                );
                let mut poll = begin.map(|begin| Poll {
                    session: session_id,
                    begin,
                    end: crate::frames::qpc_now(),
                    rc,
                    stamps: Vec::new(),
                });
                if rc != 0 || count as usize > LIMIT {
                    if let (Some(trace), Some(poll)) = (&stats.trace, poll) {
                        trace.record(poll);
                    }
                    break;
                }
                // Associate a late nonempty reply with its own preceding empty
                // streak, before resetting it or decoding a potentially large batch.
                if count > 0 {
                    let now = Instant::now();
                    if received {
                        stats.record_gap(now.duration_since(last_packet), empty_polls);
                    }
                    last_packet = now;
                    received = true;
                }
                if count == 0 && received {
                    empty_polls = empty_polls.saturating_add(1);
                    stats.most_empty_polls.fetch_max(empty_polls, Relaxed);
                } else {
                    empty_polls = 0;
                }
                if count > 0 {
                    stats.raw_events.fetch_add(count, Relaxed);
                    stats.max_batch.fetch_max(count, Relaxed);
                }
                if display && count > 0 {
                    let mut events = decoder.decode(&s, &buf, count as usize);
                    if !events.is_empty() {
                        if display_discontinuity {
                            events.insert(0, generation::DisplayEvent::reset());
                        }
                        display_discontinuity = display_sender.try_send(events).is_err();
                    }
                }
                for i in 0..count as usize {
                    let read = |offset| unsafe {
                        buf.as_ptr()
                            .cast::<u8>()
                            .add(i * s.stride + offset)
                            .cast::<u64>()
                            .read_unaligned()
                    };
                    let stamp = read(s.stamp);
                    if let Some(poll) = &mut poll {
                        poll.stamps.push(stamp);
                    }
                    if stamp < start {
                        stats.skipped_history.fetch_add(1, Relaxed);
                    }
                    let chain = read(s.chain);
                    if let Some(ms) = stream.interval(chain, stamp, s.frequency) {
                        stats.intervals.fetch_add(1, Relaxed);
                        match sender.try_send(crate::frames::Interval {
                            ms,
                            clock: Some((stamp, s.frequency)),
                            chain: Some(chain),
                        }) {
                            Ok(_) => published.store(stamp, Relaxed),
                            Err(mpsc::TrySendError::Disconnected(_)) => return,
                            Err(mpsc::TrySendError::Full(_)) => {
                                stats.dropped.fetch_add(1, Relaxed);
                            }
                        }
                    }
                }
                if let (Some(trace), Some(poll)) = (&stats.trace, poll) {
                    trace.record(poll);
                }
                // The window drains this queue on its normal refresh timer.
                // Waking it for every SDK packet makes the graph cadence depend
                // on the selected capture backend.
                // A full buffer may have more events waiting. Drain immediately,
                // but still check the stop signal. Back off on a static desktop.
                let delay = if count as usize == LIMIT {
                    0
                } else if last_packet.elapsed() > Duration::from_millis(1500) {
                    100
                } else {
                    20
                };
                if !matches!(
                    end.recv_timeout(Duration::from_millis(delay)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        (
            Self {
                latest_submission,
                stop,
                worker: Some(worker),
                ready,
                display_events,
            },
            receiver,
        )
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        // Tracker::take_stream and Capture::poll_inner run on the UI thread.
        // Signal cancellation and let JoinHandle detach on drop. The worker
        // owns all native resources and releases them on its own thread.
        let _ = self.stop.send(());
    }
}
#[test]
fn sdk_owner_is_bounded_cancellable_and_reusable() {
    let owner = Mutex::new(());
    let (stop, end) = mpsc::channel();
    let lease = acquire_session(&owner, &end, Duration::ZERO).unwrap();
    assert!(acquire_session(&owner, &end, Duration::from_millis(10)).is_none());
    drop(lease);
    assert!(acquire_session(&owner, &end, Duration::ZERO).is_some());
    stop.send(()).unwrap();
    assert!(acquire_session(&owner, &end, Duration::ZERO).is_none());
}

#[test]
fn qpc_intervals_do_not_mix_swap_chains() {
    let mut s = Stream::default();
    assert_eq!(s.interval(1, 100, 1000.), None);
    assert_eq!(s.interval(2, 104, 1000.), None);
    assert_eq!(s.interval(1, 110, 1000.), Some(10.));
    assert_eq!(s.interval(1, 110, 1000.), None);
    assert_eq!(s.interval(1, 109, 1000.), None);
    assert_eq!(s.interval(1, 130, 1000.), Some(20.));
    assert_eq!(s.interval(2, 900, 1000.), None);
    assert_eq!(s.interval(2, 920, 1000.), Some(20.));
    assert_eq!(s.interval(2, 2920, 1000.), None);
}

#[test]
fn sdk_ring_history_never_enters_new_session() {
    let mut stream = Stream {
        start: 105,
        ..Default::default()
    };
    assert_eq!(stream.interval(1, 85, 1000.), None);
    assert_eq!(stream.interval(1, 100, 1000.), None);
    assert_eq!(stream.interval(2, 110, 1000.), None);
    assert_eq!(stream.interval(2, 115, 1000.), Some(5.));
    assert_eq!(stream.interval(2, 99, 1000.), None);
    assert_eq!(stream.interval(2, 120, 1000.), Some(5.));
}

#[test]
fn query_layout_cannot_overlap_or_escape_the_buffer() {
    let e = [
        Element {
            size: 8,
            offset: 0,
            ..Default::default()
        },
        Element {
            size: 8,
            offset: 8,
            ..Default::default()
        },
        Element {
            size: 4,
            offset: 16,
            ..Default::default()
        },
        Element {
            size: 8,
            offset: 24,
            ..Default::default()
        },
        Element {
            size: 8,
            offset: 32,
            ..Default::default()
        },
    ];
    assert!(valid_elements(&e, 40));
    assert!(!valid_elements(&e, 32));
    let mut overlap = e;
    overlap[3].offset = 18;
    assert!(!valid_elements(&overlap, 40));
}
