//! Frame collection uses DXGI present submissions and optionally the installed PresentMon console.
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::System::{
        Diagnostics::Etw::*,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    },
    core::GUID,
};

// All native sources timestamp Present_Start on this machine's QPC clock.
// Never compare FILETIME or the packet arrival time with a QPC event.
pub(crate) fn qpc_now() -> u64 {
    let mut value = 0;
    unsafe { QueryPerformanceCounter(&mut value) };
    value.max(0) as u64
}

pub(crate) fn qpc_frequency() -> Option<f64> {
    let mut freq = 0;
    (unsafe { QueryPerformanceFrequency(&mut freq) } != 0 && freq > 0).then_some(freq as f64)
}

fn after_boundary(stamp: u64, ms: f64, freq: f64, boundary: u64) -> bool {
    // The first complete interval must start on or after the last accepted
    // endpoint. Round back to integer ticks to tolerate CSV decimal encoding.
    stamp > boundary && stamp - boundary >= (ms * freq / 1000.).round() as u64
}

const HISTORY: usize = 150;
// Launch the fallback before the graph expires. A single delayed ETW
// flush should not start a second collector on a healthy stream.
const WARMUP: Duration = Duration::from_millis(170);
const STARTUP_BURST: Duration = Duration::from_millis(350);

// Never sleep a whole extra tick if rendering crossed the failover deadline.
// Round up: 169.7 ms is still too early to switch at a 170 ms threshold.
fn until_fallback(age: Duration) -> u32 {
    WARMUP
        .saturating_sub(age)
        .as_nanos()
        .div_ceil(1_000_000)
        .clamp(1, 100) as u32
}

fn startup_wait(elapsed: Duration, received: bool) -> u32 {
    if !received && elapsed < STARTUP_BURST {
        20
    } else {
        30
    }
}
const STALE: Duration = Duration::from_millis(1800);
const CHAIN_WINDOW: Duration = Duration::from_millis(250);
const KERNEL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT_START: u16 = 42;
const TEST_PRESENT: u32 = 1;

#[repr(C)]
struct Properties {
    properties: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}

impl Properties {
    fn new(name: &[u16]) -> Self {
        let mut value = Self {
            properties: Default::default(),
            name: [0; 128],
        };
        value.name[..name.len()].copy_from_slice(name);
        value.properties.Wnode.BufferSize = size_of::<Self>() as u32;
        value.properties.Wnode.ClientContext = 1;
        value.properties.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        value.properties.LogFileMode =
            EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        value.properties.BufferSize = 64;
        value.properties.MinimumBuffers = 8;
        value.properties.MaximumBuffers = 64;
        value.properties.FlushTimer = 1;
        value.properties.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        value
    }
}

#[derive(Clone, Copy)]
struct Present {
    kernel: bool,
    pid: u32,
    chain: u64,
    timestamp: i64,
}

struct ChainState {
    stamp: i64,
    seen: Instant,
    recent: VecDeque<Instant>,
}

// Reflex simulation starts are independent of the number of presented frames.
const PCL: GUID = GUID::from_u128(0x0d216f06_82a6_4d49_bc4f_8f38ae56efab);
struct Context {
    client_session: Option<u32>,
    markers: SyncSender<(u32, i64)>,
    pid: Arc<AtomicU32>,
    counts: Arc<[AtomicU32; 4]>,
    ids: Arc<[AtomicU32; 256]>,
    tx: SyncSender<Present>,
}

// Check ETW's session on every event, including after PID reuse.
unsafe fn matches_session(event: &EVENT_RECORD, expected: u32) -> bool {
    if expected == 0 || event.ExtendedData.is_null() {
        return false;
    }
    let items =
        unsafe { std::slice::from_raw_parts(event.ExtendedData, event.ExtendedDataCount as usize) };
    items.iter().any(|item| {
        u32::from(item.ExtType) == EVENT_HEADER_EXT_TYPE_TS_ID
            && item.DataSize == 4
            && item.DataPtr != 0
            && unsafe { (item.DataPtr as *const u32).read_unaligned() } == expected
    })
}

#[test]
fn relay_requires_matching_session_on_every_record() {
    let mut event = EVENT_RECORD::default();
    assert!(!unsafe { matches_session(&event, 7) });
    let id = 7u32;
    let mut item = EVENT_HEADER_EXTENDED_DATA_ITEM {
        ExtType: EVENT_HEADER_EXT_TYPE_TS_ID as u16,
        DataSize: 4,
        DataPtr: std::ptr::addr_of!(id) as u64,
        ..Default::default()
    };
    event.ExtendedDataCount = 1;
    event.ExtendedData = &mut item;
    assert!(unsafe { matches_session(&event, 7) });
    assert!(!unsafe { matches_session(&event, 8) });
    assert!(!unsafe { matches_session(&event, 0) });
    item.DataSize = 2;
    event.ExtendedData = &mut item;
    assert!(!unsafe { matches_session(&event, 7) });
}

unsafe extern "system" fn on_event(event: *mut EVENT_RECORD) {
    // The worker owns the context for the duration of ProcessTrace.
    let Some(event) = (unsafe { event.as_ref() }) else {
        return;
    };
    let Some(context) = (unsafe { event.UserContext.cast::<Context>().as_ref() }) else {
        return;
    };
    let header = &event.EventHeader;
    context.counts[0].fetch_add(1, Ordering::Relaxed);
    if header.ProcessId == 0
        || header.ProcessId != context.pid.load(Ordering::Relaxed)
        || event.UserData.is_null()
        || context
            .client_session
            .is_some_and(|id| !unsafe { matches_session(event, id) })
    {
        return;
    }
    context.counts[1].fetch_add(1, Ordering::Relaxed);
    if let Some(c) = context.ids.get(header.EventDescriptor.Id as usize) {
        c.fetch_add(1, Ordering::Relaxed);
    }
    let provider = |id: GUID| {
        header.ProviderId.data1 == id.data1
            && header.ProviderId.data2 == id.data2
            && header.ProviderId.data3 == id.data3
            && header.ProviderId.data4 == id.data4
    };
    if provider(PCL) {
        // TraceLogging payloads vary by producer. Ask TDH for the named field.
        let descriptor = PROPERTY_DATA_DESCRIPTOR {
            PropertyName: windows_sys::w!("Marker") as u64,
            ArrayIndex: u32::MAX,
            Reserved: 0,
        };
        let mut value = [0u8; 8];
        if unsafe {
            TdhGetProperty(
                event,
                0,
                std::ptr::null(),
                1,
                &descriptor,
                8,
                value.as_mut_ptr(),
            )
        } == 0
            && u64::from_le_bytes(value) == 0
        {
            let _ = context
                .markers
                .try_send((header.ProcessId, header.TimeStamp));
        }
        return;
    }
    let width = if u32::from(header.Flags) & EVENT_HEADER_FLAG_32_BIT_HEADER != 0 {
        4
    } else {
        8
    };
    if provider(KERNEL) && header.EventDescriptor.Id == 184 {
        // DxgKrnl Present v0/v1 starts with a context ID, HWND and four ULONGs.
        // Keep only successful submissions and group them by destination HWND.
        if header.EventDescriptor.Version <= 1 && usize::from(event.UserDataLength) >= 20 + width {
            let payload = unsafe {
                std::slice::from_raw_parts(
                    event.UserData.cast::<u8>(),
                    usize::from(event.UserDataLength),
                )
            };
            if payload[16 + width..20 + width] != [0; 4] {
                return;
            }
            let mut hwnd = [0; 8];
            hwnd[..width].copy_from_slice(&payload[4..4 + width]);
            context.counts[3].fetch_add(1, Ordering::Relaxed);
            let _ = context.tx.try_send(Present {
                kernel: true,
                pid: header.ProcessId,
                chain: u64::from_le_bytes(hwnd),
                timestamp: header.TimeStamp,
            });
        }
        return;
    }
    if !provider(DXGI) || header.EventDescriptor.Id != PRESENT_START {
        return;
    }
    context.counts[2].fetch_add(1, Ordering::Relaxed);
    if usize::from(event.UserDataLength) < width + 4 {
        return;
    }
    let mut chain = [0; 8];
    let mut flags = [0; 4];
    // Present_Start begins with the swap-chain pointer followed by DXGI present flags.
    unsafe {
        let payload = event.UserData.cast::<u8>();
        std::ptr::copy_nonoverlapping(payload, chain.as_mut_ptr(), width);
        std::ptr::copy_nonoverlapping(payload.add(width), flags.as_mut_ptr(), 4);
    }
    if u32::from_le_bytes(flags) & TEST_PRESENT == 0 {
        let _ = context.tx.try_send(Present {
            kernel: false,
            pid: header.ProcessId,
            chain: u64::from_le_bytes(chain),
            timestamp: header.TimeStamp,
        });
    }
}

#[path = "broker.rs"]
#[allow(dead_code)] // The standalone diagnostic only uses the client.
pub(crate) mod broker;

struct Etw {
    remote: Option<broker::Client>,
    frequency: f64,
    session: CONTROLTRACE_HANDLE,
    kernel_status: u32,
    next_check: Instant,
    lost: u32,
    next_flush: Instant,
    worker: Option<JoinHandle<()>>,
    props: Properties,
    pid: Arc<AtomicU32>,
    counts: Arc<[AtomicU32; 4]>,
    ids: Arc<[AtomicU32; 256]>,
    rx: Receiver<Present>,
    markers: Receiver<(u32, i64)>,
    simulation: VecDeque<u64>,
}

impl Etw {
    fn start(target: Option<u32>, client_session: Option<u32>) -> Result<Self, u32> {
        let frequency = qpc_frequency().ok_or(50u32)?;
        let mut name: Vec<u16> = format!("FastestMon-rust-dxgi-{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let mut props = Properties::new(&name);
        let mut session = CONTROLTRACE_HANDLE::default();
        let pid = Arc::new(AtomicU32::new(0));
        let (tx, rx) = mpsc::sync_channel(4096);
        let counts = Arc::new(std::array::from_fn(|_| AtomicU32::new(0)));
        let ids = Arc::new(std::array::from_fn(|_| AtomicU32::new(0)));
        let (markers, marker_rx) = mpsc::sync_channel(1024);
        let mut ctx = Some(Box::new(Context {
            client_session,
            markers,
            ids: ids.clone(),
            counts: counts.clone(),
            pid: pid.clone(),
            tx,
        }));
        let mut log = EVENT_TRACE_LOGFILEW {
            LoggerName: name.as_mut_ptr(),
            Anonymous1: EVENT_TRACE_LOGFILEW_0 {
                ProcessTraceMode: PROCESS_TRACE_MODE_REAL_TIME
                    | PROCESS_TRACE_MODE_EVENT_RECORD
                    | PROCESS_TRACE_MODE_RAW_TIMESTAMP,
            },
            Anonymous2: EVENT_TRACE_LOGFILEW_1 {
                EventRecordCallback: Some(on_event),
            },
            Context: (ctx.as_deref_mut().unwrap() as *mut Context).cast(),
            ..Default::default()
        };
        let status = unsafe { StartTraceW(&mut session, name.as_ptr(), &mut props.properties) };
        let remote = if status == 5
            && let Some(target) = target
        {
            Some(broker::Client::connect(target, ctx.take().unwrap())?)
        } else {
            if status != 0 {
                return Err(status);
            }
            None
        };
        let mut result = Self {
            remote,
            frequency,
            session,
            kernel_status: 0,
            markers: marker_rx,
            simulation: VecDeque::new(),
            next_check: Instant::now(),
            lost: 0,
            next_flush: Instant::now(),
            props,
            counts,
            ids,
            worker: None,
            pid,
            rx,
        };
        if result.remote.is_some() {
            return Ok(result);
        }
        let options = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableProperty: if client_session.is_some() {
                EVENT_ENABLE_PROPERTY_TS_ID
            } else {
                0
            },
            ..Default::default()
        };
        let params = if client_session.is_some() {
            &options as *const _
        } else {
            std::ptr::null()
        };
        let status = unsafe {
            EnableTraceEx2(
                session,
                &DXGI,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                255,
                0x8000_0000_0000_0002,
                0x8000_0000_0000_0002,
                0,
                params,
            )
        };
        if status != 0 {
            return Err(status);
        }
        // This optional provider may be unavailable. DXGI remains independent.
        unsafe {
            EnableTraceEx2(
                session,
                &PCL,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                5,
                u64::MAX,
                0,
                0,
                params,
            );
        }
        // Limit high-volume kernel tracing to the Present event alone.
        let ids = EVENT_FILTER_EVENT_ID {
            FilterIn: true,
            Count: 1,
            Events: [184],
            ..Default::default()
        };
        let mut filter = EVENT_FILTER_DESCRIPTOR {
            Ptr: std::ptr::addr_of!(ids) as u64,
            Size: size_of::<EVENT_FILTER_EVENT_ID>() as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableProperty: options.EnableProperty,
            EnableFilterDesc: &mut filter,
            FilterDescCount: 1,
            ..Default::default()
        };
        result.kernel_status = unsafe {
            EnableTraceEx2(
                session,
                &KERNEL,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                255,
                0x08000000,
                0x08000000,
                0,
                &params,
            )
        };
        let trace = unsafe { OpenTraceW(&mut log) };
        if trace.Value == u64::MAX {
            return Err(unsafe { windows_sys::Win32::Foundation::GetLastError() });
        }
        result.worker = Some(thread::spawn(move || {
            unsafe {
                ProcessTrace(&trace, 1, std::ptr::null(), std::ptr::null());
                CloseTrace(trace);
            }
            drop(ctx);
        }));
        Ok(result)
    }
}
impl Drop for Etw {
    fn drop(&mut self) {
        if self.remote.is_some() {
            return;
        }
        unsafe {
            ControlTraceW(
                self.session,
                std::ptr::null(),
                &mut self.props.properties,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct External {
    name: Vec<u16>,
    child: Child,
    _console: crate::console::Console,
}

pub fn presentmon_path() -> Option<OsString> {
    if let Some(path) = crate::console::development_override() {
        return Some(path.clone());
    }
    let dir = crate::console::install_root()?.join("PresentMonConsoleApplication");
    if let Some(path) = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("PresentMon-") && n.ends_with("-x64.exe"))
        })
        .max()
    {
        return Some(path.into_os_string());
    }
    None
}

// Legacy custom providers may have no event clock. Never convert their arrival time into a frame timestamp.
#[derive(Debug, PartialEq)]
pub struct Interval {
    pub ms: f64,
    pub clock: Option<(u64, f64)>,
    pub chain: Option<u64>,
}
fn chain_address(field: &str) -> Option<u64> {
    let s = field.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse().ok()
    }
}
fn read_csv(reader: impl std::io::Read, tx: SyncSender<Interval>) {
    let mut csv = csv::ReaderBuilder::new().flexible(true).from_reader(reader);
    let Ok(headers) = csv.headers() else { return };
    let Some(column) = headers.iter().position(|v| {
        v.trim().eq_ignore_ascii_case("FrameTime")
            || v.trim().eq_ignore_ascii_case("MsBetweenPresents")
    }) else {
        return;
    };
    let clock = headers
        .iter()
        .position(|v| v.trim().eq_ignore_ascii_case("QPCTime"))
        .zip(qpc_frequency());
    let swap = headers
        .iter()
        .position(|v| v.trim().eq_ignore_ascii_case("SwapChainAddress"));
    let mut selector = crate::chains::Selector::default();
    for row in csv.records().filter_map(Result::ok) {
        let stamp = match clock {
            Some((column, frequency)) => {
                let Some(ticks) = row
                    .get(column)
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|n| *n > 0)
                else {
                    continue;
                };
                Some((ticks, frequency))
            }
            None => None,
        };
        let chain = if let (Some((ticks, freq)), Some(index)) = (stamp, swap) {
            let Some(chain) = row.get(index).and_then(chain_address) else {
                continue;
            };
            if selector.observe(chain, ticks, freq).is_none() {
                continue;
            }
            Some(chain)
        } else {
            None
        };
        let Some(ms) = row
            .get(column)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| valid_ms(*v))
        else {
            continue;
        };
        if let Err(mpsc::TrySendError::Disconnected(_)) = tx.try_send(Interval {
            ms,
            clock: stamp,
            chain,
        }) {
            break;
        }
    }
}

impl External {
    fn start(pid: u32) -> Option<(Self, Receiver<Interval>)> {
        let console = crate::console::Console::prepare()?;
        let mut child = Command::new(&console.path)
            .current_dir(console.path.parent()?)
            .args([
                "--process_id",
                &pid.to_string(),
                "--session_name",
                &format!("FastestMon-rust-pm-{}", std::process::id()),
                "--output_stdout",
                "--v1_metrics",
                "--qpc_time",
                "--no_track_display",
                "--no_track_input",
                "--no_track_gpu",
                "--no_console_stats",
            ])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::sync_channel(4096);
        thread::spawn(move || read_csv(stdout, tx));
        let name = format!("FastestMon-rust-pm-{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        Some((
            Self {
                child,
                name,
                _console: console,
            },
            rx,
        ))
    }
    fn flush(&self) {
        let mut props = Properties::new(&self.name);
        unsafe {
            FlushTraceW(
                CONTROLTRACE_HANDLE::default(),
                self.name.as_ptr(),
                &mut props.properties,
            );
        }
    }
}
impl Drop for External {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // End the owned trace after forced termination. The unique name avoids affecting other clients.
        let name: Vec<u16> = format!("FastestMon-rust-pm-{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let mut props = Properties::new(&name);
        unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                name.as_ptr(),
                &mut props.properties,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }
}

fn valid_ms(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value <= 5000.0
}

fn push(history: &mut VecDeque<f64>, value: f64) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

// One late ETW batch does not prove the primary stream has recovered.
// Hold the backup until a second independent batch arrives within WARMUP.
#[derive(Default)]
struct Recovery(Option<Instant>);
impl Recovery {
    // A low-FPS title may deliver just one interval per poll, with more
    // than WARMUP between them. Require two independent post-backup batches
    // when the current batch alone cannot establish recovery.
    fn confirmed_slow_batch(&self, now: Instant, backup: Option<Instant>) -> bool {
        self.0.zip(backup).is_some_and(|(first, last)| {
            first > last
                && (WARMUP..Duration::from_millis(350)).contains(&now.duration_since(first))
        })
    }
    fn ready(
        &mut self,
        now: Instant,
        has_batch: bool,
        backup: Option<Instant>,
        fresh_primary: bool,
    ) -> bool {
        // Do not discard a current ETW batch while waiting for another
        // confirmation when the fallback has itself stopped updating.
        if has_batch && fresh_primary && backup.is_some_and(|t| now.duration_since(t) >= WARMUP) {
            self.0 = None;
            return true;
        }
        if backup.is_none_or(|t| now.duration_since(t) >= STALE) {
            self.0 = None;
            return true;
        }
        if !has_batch {
            return false;
        }
        if let Some(first) = self.0 {
            let span = now.duration_since(first);
            if span < WARMUP {
                return span >= Duration::from_millis(40);
            }
        }
        self.0 = Some(now);
        false
    }
}
#[test]
fn slow_recovery_requires_two_post_backup_batches_and_current_data() {
    let t = Instant::now();
    let first = t + Duration::from_millis(200);
    let mut recovery = Recovery::default();
    assert!(!recovery.ready(first, true, Some(t), false));
    let second = first + Duration::from_millis(202);
    assert!(!recovery.confirmed_slow_batch(second, Some(first)));
    assert!(!recovery.confirmed_slow_batch(first + Duration::from_millis(350), Some(t)));
    assert!(recovery.confirmed_slow_batch(second, Some(t)));
    assert!(recovery.ready(second, true, Some(t), true));
    assert!(!recovery.confirmed_slow_batch(second, Some(t)));
}
#[test]
fn current_etw_can_resume_immediately_after_a_silent_backup() {
    let t = Instant::now();
    for (age, current, expected) in [
        (169, true, false),
        (170, true, true),
        (800, false, false),
        (800, true, true),
    ] {
        let mut recovery = Recovery::default();
        assert_eq!(
            recovery.ready(t + Duration::from_millis(age), true, Some(t), current),
            expected
        );
    }
}
#[test]
fn late_primary_burst_does_not_displace_live_backup() {
    let mut r = Recovery::default();
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    assert!(!r.ready(t, true, Some(t), false));
    assert!(!r.ready(at(5), true, Some(t), false));
    assert!(!r.ready(at(100), false, Some(t), false));
    assert!(!r.ready(at(300), true, Some(t), false));
    assert!(r.ready(at(380), true, Some(t), false));
    assert!(r.ready(at(1900), true, Some(t), false));
    assert!(r.ready(at(2000), true, None, false));
}
#[derive(Default)]
pub struct Reference {
    pub dxgi: Vec<(u64, u64)>,
    pub backup: Vec<(u64, f64)>,
}

pub struct Capture {
    recovery: Recovery,
    pub fresh: Vec<f64>,
    // Only --verify-switch keeps a side channel for offline DXGI comparison.
    // These events never feed the graph during the forced outage.
    pub reference: Option<Reference>,
    published_qpc: u64,
    rejected_overlap: u64,
    pub latest_qpc: Option<(u64, f64)>,
    pub discontinuity: bool,
    pid: u32,
    etw: Option<Etw>,
    pub pause_primary: bool,
    pub draining: bool,
    pub test_sdk: bool,
    tried_etw: bool,
    broker_retry: Option<(Instant, u8)>,
    broker_error: Option<(u8, u32)>,
    etw_error: Option<u32>,
    service: Option<crate::service::Service>,
    service_ready: bool,
    service_since: Instant,
    backup_label: &'static str,
    backup_chain: Option<u64>,
    service_attempted: bool,
    console_failed: bool,
    external: Option<External>,
    pub console_start: Option<Instant>,
    pub console_launches: u32,
    pub console_exit: Option<i32>,
    denied_retries: u32,
    pub sdk_start_retries: u8,
    pub(crate) sdk_stats: Arc<crate::service::Counters>,
    pub(crate) sdk_trace: Option<Arc<crate::service::Trace>>,
    warm_handoffs: u32,
    feed: Option<Receiver<Interval>>,
    last: HashMap<u64, ChainState>,
    kernel: bool,
    last_dxgi: Option<Instant>,
    primary_chain: Option<u64>,
    primary: VecDeque<f64>,
    backup: VecDeque<f64>,
    last_primary: Instant,
    last_backup: Option<Instant>,
    backup_clocked: bool,
    next_retry: Instant,
}

impl Capture {
    pub fn new() -> Self {
        Self {
            recovery: Recovery::default(),
            pid: 0,
            fresh: Vec::new(),
            reference: None,
            published_qpc: 0,
            rejected_overlap: 0,
            latest_qpc: None,
            discontinuity: false,
            etw: None,
            pause_primary: false,
            draining: false,
            test_sdk: false,
            tried_etw: false,
            broker_retry: None,
            broker_error: None,
            etw_error: None,
            service: None,
            service_ready: false,
            service_since: Instant::now(),
            backup_label: "PresentMon",
            backup_chain: None,
            service_attempted: false,
            console_failed: false,
            external: None,
            console_start: None,
            console_exit: None,
            console_launches: 0,
            denied_retries: 0,
            sdk_start_retries: 0,
            sdk_stats: Arc::default(),
            sdk_trace: None,
            warm_handoffs: 0,
            feed: None,
            last: HashMap::new(),
            kernel: false,
            last_dxgi: None,
            primary_chain: None,
            primary: VecDeque::new(),
            backup: VecDeque::new(),
            last_primary: Instant::now(),
            last_backup: None,
            backup_clocked: false,
            next_retry: Instant::now(),
        }
    }

    // PresentMon 2.6.1 drains at ~100 ms. Flush its trace more frequently
    // so Windows and the CSV reader do not each add another full UI tick.
    pub fn wait_ms(&self) -> u32 {
        if let Some(t) = self.console_start
            && self.external.is_some()
        {
            return startup_wait(t.elapsed(), self.last_backup.is_some_and(|last| last >= t));
        }
        // A cold SDK worker can remain in standby briefly after ETW returns.
        // Keep ETW's normal wake-up deadline, not the faster SDK startup timer.
        if self.service.is_some()
            && self.last_backup.is_none()
            && !self.primary.is_empty()
            && self.last_primary >= self.service_since
            && self.last_primary.elapsed() < WARMUP
        {
            return until_fallback(self.last_primary.elapsed());
        }
        // The SDK worker can deliver its first batch between two normal
        // 100 ms ticks. Poll briefly during startup only, not on every stall.
        if self.service.is_some()
            && self
                .last_backup
                .is_none_or(|last| last < self.service_since)
            && self.service_since.elapsed() < STARTUP_BURST
        {
            return 20;
        }
        if !self.draining
            && self.etw.is_some()
            && self.feed.is_none()
            && self.fresh.is_empty()
            && Instant::now() >= self.next_retry
        {
            return until_fallback(self.last_primary.elapsed());
        }
        100
    }
    // A relay grants access to our events only. A child console still
    // runs with the client's token and cannot open its own ETW session.
    fn needs_relay(&self) -> bool {
        self.etw_error == Some(5) || self.etw.as_ref().is_some_and(|e| e.remote.is_some())
    }
    fn prefer_sdk(&self, custom_console: bool) -> bool {
        // In the explicit SDK test a failed service must never be masked by
        // launching the console. Normal monitoring keeps automatic failover.
        self.test_sdk
            || ((self.etw.as_ref().is_none_or(|e| e.remote.is_some()) || self.console_failed)
                && !self.service_attempted
                && !custom_console)
    }
    pub fn sdk_connected(&self) -> bool {
        self.service_ready
    }
    /// Query the native counter once when constructing a diagnostic report.
    /// Missing or failed queries remain unknown.
    #[allow(dead_code)]
    pub fn etw_lost_events(&self) -> Option<u32> {
        let e = self.etw.as_ref()?;
        if let Some(remote) = &e.remote {
            return remote.losses;
        }
        let mut props = Properties::new(&[0]);
        (unsafe {
            ControlTraceW(
                e.session,
                std::ptr::null(),
                &mut props.properties,
                EVENT_TRACE_CONTROL_QUERY,
            )
        } == 0)
            .then_some(props.properties.EventsLost)
    }
    pub fn etw_error(&self) -> Option<u32> {
        self.etw_error
    }
    #[allow(dead_code)] // Overlay only.
    pub fn simulation_fps(&self) -> Option<f64> {
        let etw = self.etw.as_ref()?;
        let q = &etw.simulation;
        let end = *q.back()?;
        let elapsed = (end - q.front()?) as f64 / etw.frequency;
        if q.len() < 12
            || elapsed < 0.6
            || qpc_now().saturating_sub(end) as f64 > etw.frequency * 0.5
        {
            return None;
        }
        Some((q.len() - 1) as f64 / elapsed)
    }
    pub fn latest_age_ms(&self) -> Option<f64> {
        let (stamp, freq) = self.latest_qpc?;
        Some(qpc_now().checked_sub(stamp)? as f64 * 1000. / freq)
    }

    fn release_service(&mut self) -> bool {
        if self.service.take().is_some() {
            self.service_ready = false;
            return true;
        }
        false
    }
    fn console_ended(&mut self, now: Instant) {
        if crate::console::development_override().is_some() {
            return;
        }
        self.console_failed = true;
        let loss = self.etw.as_ref().is_some_and(|e| e.lost > 0);
        self.schedule_console_retry(now, loss);
    }
    fn schedule_console_retry(&mut self, now: Instant, loss: bool) {
        if (self.needs_relay() || loss) && self.last_backup.is_none() {
            // Both paths can require ETW permissions. Don't unpack and
            // respawn the same console every few seconds for an entire game.
            let delay = (3u64 << self.denied_retries.min(4)).min(30);
            self.denied_retries = self.denied_retries.saturating_add(1);
            self.next_retry = now + Duration::from_secs(delay);
        } else if self.etw.is_some() {
            self.next_retry = now;
        }
    }
    pub fn diagnostics(&self) -> String {
        let mut events = vec![];
        let mut losses = None;
        if let Some(e) = &self.etw
            && e.remote.is_none()
        {
            for (id, count) in e.ids.iter().enumerate() {
                let n = count.load(Ordering::Relaxed);
                if n != 0 {
                    events.push((id, n));
                }
            }
            let mut props = Properties::new(&[0]);
            let rc = unsafe {
                ControlTraceW(
                    e.session,
                    std::ptr::null(),
                    &mut props.properties,
                    EVENT_TRACE_CONTROL_QUERY,
                )
            };
            losses = Some((
                rc,
                props.properties.EventsLost,
                props.properties.RealTimeBuffersLost,
                props.properties.BuffersWritten,
            ));
        }
        let kernel_status = self
            .etw
            .as_ref()
            .filter(|e| e.remote.is_none())
            .map(|e| e.kernel_status);
        let broker = self.etw.as_ref().is_some_and(|e| e.remote.is_some());
        let counts = self
            .etw
            .as_ref()
            .map(|e| e.counts.each_ref().map(|c| c.load(Ordering::Relaxed)));
        let sdk = self.sdk_stats.diagnostics();
        format!(
            "etw_total_target_present={counts:?} kernel_status={kernel_status:?} ids={events:?} losses={losses:?} etw_error={:?} sdk_ready={} rejected_overlap={} console_launches={} console_exit={:?} broker={broker} broker_error={:?} sdk_warm_handoffs={} {sdk}",
            self.etw_error,
            self.service_ready,
            self.rejected_overlap,
            self.console_launches,
            self.console_exit,
            self.broker_error,
            self.warm_handoffs
        )
    }
    fn observe_present(&mut self, event: Present, frequency: f64, now: Instant) {
        if event.kernel {
            if self
                .last_dxgi
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
            {
                return;
            }
        } else {
            self.last_dxgi = Some(now);
        }
        if self.kernel != event.kernel {
            self.kernel = event.kernel;
            self.last.clear();
            self.primary_chain = None;
            self.primary.clear();
            self.fresh.clear();
            self.discontinuity = true;
        }
        if self.last.len() >= 128 && !self.last.contains_key(&event.chain) {
            self.last.clear();
        }
        let cutoff = now.checked_sub(CHAIN_WINDOW);
        for state in self.last.values_mut() {
            if let Some(limit) = cutoff {
                while state.recent.front().is_some_and(|&t| t < limit) {
                    state.recent.pop_front();
                }
            }
        }
        let (gap, previous, delta, chain_recent) = {
            let state = self.last.entry(event.chain).or_insert(ChainState {
                stamp: event.timestamp,
                seen: now,
                recent: VecDeque::new(),
            });
            let gap = now.duration_since(state.seen);
            state.seen = now;
            if event.timestamp < state.stamp {
                return;
            }
            let previous = state.stamp as u64;
            let delta = (event.timestamp - state.stamp) as f64 * 1000. / frequency;
            state.stamp = event.timestamp;
            state.recent.push_back(now);
            (gap, previous, delta, state.recent.len())
        };
        let max_recent = self
            .last
            .values()
            .map(|state| state.recent.len())
            .max()
            .unwrap_or(0);
        let primary_leads = self
            .primary_chain
            .and_then(|chain| self.last.get(&chain))
            .is_some_and(|state| state.recent.len() == max_recent && max_recent > 0);
        let dominant = if self.primary_chain == Some(event.chain) {
            chain_recent >= max_recent
        } else if primary_leads {
            chain_recent > max_recent
        } else {
            chain_recent >= max_recent
        };
        if previous < self.published_qpc && delta > 0. {
            self.rejected_overlap += 1;
            return;
        }
        // Arrival silence alone does not mean the backup covered this
        // interval. For a clocked backup the overlap check above is exact.
        // Keep the conservative rebase for legacy CSV with no QPC clock.
        if self.last_backup.is_some() && !self.backup_clocked && gap >= WARMUP {
            return;
        }
        if dominant && valid_ms(delta) {
            if self.primary_chain != Some(event.chain)
                || (self.last_backup.is_some() && self.fresh.is_empty())
                || now.duration_since(self.last_primary) >= STALE
            {
                self.primary.clear();
                self.fresh.clear();
                self.discontinuity = true;
                self.primary_chain = Some(event.chain);
            }
            push(&mut self.primary, delta);
            self.latest_qpc = Some((event.timestamp as u64, frequency));
            self.fresh.push(delta);
            self.last_primary = now;
        }
    }

    pub fn poll(&mut self, pid: u32) -> (String, Vec<f64>) {
        self.poll_inner(pid, None)
    }

    #[allow(dead_code)] // Used by the overlay, not the standalone diagnostic.
    pub fn poll_with_tracker(
        &mut self,
        pid: u32,
        tracker: &mut crate::service::generation::Tracker,
    ) -> (String, Vec<f64>) {
        self.poll_inner(pid, Some(tracker))
    }

    #[allow(dead_code)]
    pub fn sdk_display_events(&self) -> Option<Vec<crate::service::generation::DisplayEvent>> {
        let sdk = self.service.as_ref()?;
        let mut events = Vec::new();
        while let Ok(batch) = sdk.display_events.try_recv() {
            events.extend(batch);
        }
        Some(events)
    }

    fn poll_inner(
        &mut self,
        pid: u32,
        tracker: Option<&mut crate::service::generation::Tracker>,
    ) -> (String, Vec<f64>) {
        let now = Instant::now();
        self.fresh.clear();
        if let Some(reference) = &mut self.reference {
            reference.dxgi.clear();
            reference.backup.clear();
        }
        self.latest_qpc = None;
        self.discontinuity = self.pid != pid;
        if self.pid != pid {
            if self.etw.as_ref().is_some_and(|e| e.remote.is_some()) {
                self.etw = None;
                self.tried_etw = false;
            }
            if self.etw_error == Some(5) {
                self.tried_etw = false;
            }
            self.broker_retry = None;
            self.broker_error = None;
            self.pid = pid;
            self.published_qpc = qpc_now();
            self.rejected_overlap = 0;
            let mut counters = crate::service::Counters::default();
            counters.trace = self.sdk_trace.clone();
            self.sdk_stats = Arc::new(counters);
            self.warm_handoffs = 0;
            self.console_launches = 0;
            self.console_exit = None;
            self.denied_retries = 0;
            self.sdk_start_retries = 0;
            self.recovery = Recovery::default();
            self.external = None;
            self.console_start = None;
            self.console_failed = false;
            self.service = None;
            self.service_ready = false;
            self.service_attempted = false;
            self.feed = None;
            self.last.clear();
            self.kernel = false;
            self.last_dxgi = None;
            self.primary_chain = None;
            self.primary.clear();
            self.backup.clear();
            self.last_primary = now;
            self.last_backup = None;
            self.backup_clocked = false;
            self.next_retry = now;
        }
        if pid == 0 {
            self.etw = None;
            self.tried_etw = false;
            return (String::new(), Vec::new());
        }
        // Closing the previous target can leave the single pipe busy until
        // ProcessTrace returns. Retry on later ticks, never block the UI.
        if !self.tried_etw || self.broker_retry.is_some_and(|(due, _)| now >= due) {
            let retries = self.broker_retry.take().map_or(0, |(_, n)| n);
            self.etw_error = None;
            match Etw::start(Some(pid), None) {
                Ok(etw) => self.etw = Some(etw),
                Err(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY) => {
                    self.etw_error = Some(5);
                    if retries < 3 {
                        self.broker_retry =
                            Some((now + Duration::from_millis(100 << retries), retries + 1));
                    }
                }
                Err(error) => self.etw_error = Some(error),
            }
            self.tried_etw = true;
        }
        if let Some(remote) = self.etw.as_mut().and_then(|e| e.remote.as_mut())
            && !remote.poll()
        {
            self.broker_error = remote.error;
            self.etw = None;
            self.etw_error = Some(5);
        }
        if let Some(mut etw) = self.etw.take() {
            if self.pause_primary {
                self.last.clear();
            }
            if self.discontinuity || self.pause_primary {
                etw.simulation.clear();
            }
            while let Ok((owner, stamp)) = etw.markers.try_recv() {
                if owner == pid
                    && stamp > 0
                    && !self.pause_primary
                    && etw.simulation.back().is_none_or(|v| *v < stamp as u64)
                {
                    let stamp = stamp as u64;
                    etw.simulation.push_back(stamp);
                    let min = stamp.saturating_sub(etw.frequency as u64);
                    while etw.simulation.len() > 1024
                        || etw.simulation.front().is_some_and(|t| *t < min)
                    {
                        etw.simulation.pop_front();
                    }
                }
            }
            etw.pid.store(
                if self.pause_primary && self.reference.is_none() {
                    0
                } else {
                    pid
                },
                Ordering::Relaxed,
            );
            if etw.remote.is_none()
                && now >= etw.next_check
                && now.duration_since(self.last_primary) >= WARMUP
            {
                let mut props = Properties::new(&[0]);
                if unsafe {
                    ControlTraceW(
                        etw.session,
                        std::ptr::null(),
                        &mut props.properties,
                        EVENT_TRACE_CONTROL_QUERY,
                    )
                } == 0
                {
                    etw.lost = props.properties.EventsLost;
                }
                etw.next_check = now + Duration::from_secs(1);
            }
            // The Windows automatic flush timer is in whole seconds. Request a
            // shorter interval only on our own session, never on other clients.
            if etw.remote.is_none() && now >= etw.next_flush {
                let mut props = Properties::new(&[0]);
                let status =
                    unsafe { FlushTraceW(etw.session, std::ptr::null(), &mut props.properties) };
                etw.next_flush = now
                    + if status == 0 {
                        Duration::from_millis(100)
                    } else {
                        Duration::from_secs(10)
                    };
            }
            self.last
                .retain(|_, state| now.duration_since(state.seen) < STALE);
            let frequency = etw.frequency;
            while let Ok(event) = etw.rx.try_recv() {
                if event.pid != pid || event.timestamp <= 0 {
                    continue;
                }
                if !event.kernel
                    && let Some(reference) = &mut self.reference
                {
                    reference.dxgi.push((event.chain, event.timestamp as u64));
                }
                if self.pause_primary {
                    continue;
                }
                self.observe_present(event, frequency, now);
            }
            self.etw = Some(etw);
        }
        let age = now.duration_since(self.last_primary);
        let primary_label = if self.kernel {
            "DxgKrnl ETW"
        } else {
            "DXGI ETW"
        };
        let fresh_primary = self
            .last_backup
            .is_some_and(|t| now.duration_since(t) >= WARMUP)
            && (self.fresh.len() >= 2
                || (self.backup_clocked
                    && self.recovery.confirmed_slow_batch(now, self.last_backup)))
            && self
                .latest_age_ms()
                .is_some_and(|ms| ms < WARMUP.as_secs_f64() * 1000.);
        let recovered =
            self.recovery
                .ready(now, !self.fresh.is_empty(), self.last_backup, fresh_primary);
        if !recovered {
            // These timestamps are already covered by the active backup.
            // Do not send them to graphs, statistics or CSV twice.
            self.fresh.clear();
            self.latest_qpc = None;
            self.discontinuity = false;
        }
        if recovered && !self.primary.is_empty() && age < WARMUP {
            self.denied_retries = 0;
            self.recovery = Recovery::default();
            self.external = None;
            self.console_start = None;
            self.console_failed = false;
            // A slow title may submit every 200–300 ms. One late primary
            // packet used to tear down a cold SDK worker before its first
            // read. Retain both bounded queues only until the original startup
            // deadline. Never extend it with each ETW packet or publish both.
            let standby = tracker.is_none()
                && !self.draining
                && self.last_backup.is_none()
                && self.service.is_some()
                && self.feed.is_some()
                && now.duration_since(self.service_since) < STARTUP_BURST;
            // Keep the existing display query alive when a healthy SDK stream
            // yields to ETW. Do not retain a silent/failed session.
            if self.service_ready
                && self
                    .last_backup
                    .is_some_and(|last| now.duration_since(last) < WARMUP)
                && let Some(tracker) = tracker
                && let Some(service) = self.service.take()
                && let Some(rx) = self.feed.take()
            {
                tracker.resume_stream(pid, (service, rx));
            }
            if !standby {
                self.release_service();
                self.service_ready = false;
                self.service_attempted = false;
                self.feed = None;
                self.next_retry = now;
            }
            self.last_backup = None;
            self.backup_clocked = false;
            if let Some((stamp, _)) = self.latest_qpc {
                self.published_qpc = stamp;
            }
            return (primary_label.into(), self.primary.iter().copied().collect());
        }
        if let Some(pm) = &self.external {
            pm.flush();
        }
        if let Some(exit) = self
            .external
            .as_mut()
            .and_then(|pm| pm.child.try_wait().ok().flatten())
        {
            // The reader may still be draining the child's last CSV block.
            self.console_exit = exit.code();
            self.external = None;
        }
        if !self.draining
            && self.feed.is_none()
            && now >= self.next_retry
            && (self.etw.is_none() || age >= WARMUP)
        {
            if self.prefer_sdk(crate::console::development_override().is_some()) {
                // Reuse the display worker for this PID rather than stopping
                // and immediately reopening the same SDK tracking session.
                let extended = tracker.is_some();
                let (service, rx) = if let Some(stream) = tracker.and_then(|t| t.take_stream(pid)) {
                    self.warm_handoffs = self.warm_handoffs.saturating_add(1);
                    self.service_ready = true;
                    stream
                } else {
                    crate::service::Service::start(pid, extended, extended, self.sdk_stats.clone())
                };
                self.service_since = now;
                self.service = Some(service);
                self.feed = Some(rx);
                self.service_attempted = true;
                self.console_failed = false;
            } else {
                // A failed console launch must not permanently exclude the
                // service if the same process starts presenting later.
                self.service_attempted = false;
                if let Some((pm, rx)) = External::start(pid) {
                    self.console_start = Some(now);
                    self.console_launches = self.console_launches.saturating_add(1);
                    self.external = Some(pm);
                    self.feed = Some(rx);
                } else {
                    self.console_failed = true;
                }
            }
            // Console and ETW can both be denied under a standard account.
            // Reconnect to the SDK promptly if the console exits.
            self.next_retry = if self.console_failed
                && self.etw.is_some()
                && crate::console::development_override().is_none()
            {
                now + Duration::from_millis(200)
            } else {
                now + Duration::from_secs(if self.needs_relay() { 3 } else { 10 })
            };
        }
        if let Some(service) = &self.service
            && let Ok(ready) = service.ready.try_recv()
        {
            self.service_ready = ready;
        }
        if let Some(feed) = &self.feed {
            loop {
                let Interval {
                    ms: value,
                    clock: stamp,
                    chain,
                } = match feed.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.feed = None;
                        if self.release_service() {
                            self.next_retry = if self.etw.is_some() && !self.needs_relay() {
                                now + Duration::from_secs(5)
                            } else {
                                now
                            };
                            self.service_ready = false;
                        } else {
                            if let Some(exit) = self
                                .external
                                .as_mut()
                                .and_then(|pm| pm.child.try_wait().ok().flatten())
                            {
                                self.console_exit = exit.code();
                            }
                            self.console_ended(now);
                        }
                        self.external = None;
                        break;
                    }
                };
                if let Some((ticks, frequency)) = stamp {
                    if !after_boundary(ticks, value, frequency, self.published_qpc) {
                        self.rejected_overlap += 1;
                        continue;
                    }
                    if let Some(reference) = &mut self.reference {
                        reference.backup.push((ticks, value));
                    }
                    self.published_qpc = ticks;
                }
                let label = if self.service.is_some() {
                    "PresentMon SDK"
                } else {
                    "PresentMon"
                };
                if self.backup_label != label
                    || self.backup_chain != chain
                    || self
                        .last_backup
                        .is_none_or(|last| now.duration_since(last) >= STALE)
                {
                    self.backup.clear();
                    self.discontinuity = true;
                }
                self.latest_qpc = stamp;
                self.backup_label = label;
                self.backup_chain = chain;
                push(&mut self.backup, value);
                self.fresh.push(value);
                self.last_backup = Some(now);
                self.backup_clocked = stamp.is_some();
                self.denied_retries = 0;
            }
        }
        if self
            .last_backup
            .is_some_and(|last| now.duration_since(last) < STALE)
        {
            return (
                self.backup_label.into(),
                self.backup.iter().copied().collect(),
            );
        }
        if !self.primary.is_empty() && age < STALE && self.last_backup.is_none() {
            return (primary_label.into(), self.primary.iter().copied().collect());
        }
        // A running console without a usable CSV stream is not a healthy
        // fallback. Leave custom providers under the caller's control.
        if self.external.is_some()
            && self
                .console_start
                .is_some_and(|t| now.duration_since(t) >= STALE)
            && crate::console::development_override().is_none()
        {
            self.external = None;
            self.feed = None;
            self.console_failed = true;
            self.next_retry = now;
        }
        // An SDK connection may succeed even if the service exports no events.
        // Do not let a silent session keep the console fallback from running.
        // A connected SDK can start with a silent PID stream. With ETW
        // denied, retry it once before falling back to the console, which
        // often needs the same permissions. Keep the longer in-game grace.
        let retry_start = self.service_ready
            && self.needs_relay()
            && self.last_backup.is_none()
            && self.sdk_start_retries == 0;
        if self.service.is_some()
            && now.duration_since(
                self.last_backup
                    .unwrap_or(self.service_since)
                    .max(self.service_since),
            ) >= if !retry_start
                && self.service_ready
                && (self.needs_relay() || self.last_backup.is_some())
            {
                Duration::from_secs(8)
            } else {
                STALE
            }
        {
            self.release_service();
            if retry_start {
                self.sdk_start_retries += 1;
                self.service_attempted = false;
            }
            self.feed = None;
            self.service_ready = false;
            self.next_retry = now;
        }
        if self.service.is_some() {
            return (
                if self.service_ready {
                    crate::locale::tr(
                        "PresentMon SDK · waiting for frames",
                        "PresentMon SDK · ожидание кадров",
                    )
                } else {
                    crate::locale::tr(
                        "PresentMon SDK · connecting",
                        "PresentMon SDK · подключение",
                    )
                }
                .into(),
                Vec::new(),
            );
        }
        if let Some(etw) = &self.etw
            && etw.lost > 0
        {
            return (
                crate::local_format!(
                    "ETW · {} lost · no frames",
                    "ETW · потери {} · нет кадров",
                    etw.lost
                ),
                Vec::new(),
            );
        }
        let status = match (self.etw_error, self.external.is_some()) {
            (_, true) => "Waiting for PresentMon frames".into(),
            (Some(5), false) => "ETW access denied".into(),
            (Some(error), false) => format!("ETW unavailable ({error})"),
            (None, false) => "Waiting for frames".into(),
        };
        (status, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_console_allows_sdk_but_respects_manual_override() {
        let mut c = Capture::new();
        c.console_failed = true;
        assert!(c.prefer_sdk(false));
        assert!(!c.prefer_sdk(true));
        c.service_attempted = true;
        assert!(!c.prefer_sdk(false));
        c.test_sdk = true;
        assert!(c.prefer_sdk(false));
    }
    #[test]
    fn fast_polling_is_bounded_and_stops_at_the_first_packet() {
        assert_eq!(startup_wait(Duration::ZERO, false), 20);
        assert_eq!(startup_wait(Duration::from_millis(50), true), 30);
        assert_eq!(startup_wait(STARTUP_BURST, false), 30);
    }
    #[test]
    fn sdk_startup_polling_ends_after_one_batch_or_the_deadline() {
        let mut c = Capture::new();
        c.service = Some(crate::service::Service::silent_for_test());
        c.service_since = Instant::now();
        c.last_backup = Some(c.service_since - Duration::from_secs(1));
        assert_eq!(c.wait_ms(), 20);
        c.last_backup = Some(c.service_since);
        assert_eq!(c.wait_ms(), 100);
        c.last_backup = None;
        c.service_since = Instant::now() - STARTUP_BURST;
        assert_eq!(c.wait_ms(), 100);
    }
    #[test]
    fn draining_reads_existing_feed_without_starting_another_provider() {
        let mut c = Capture::new();
        c.pid = 7;
        c.tried_etw = true;
        c.draining = true;
        c.last_primary = Instant::now() - STALE;
        c.poll(7);
        assert!(c.service.is_none() && c.external.is_none() && c.feed.is_none());
        let (tx, rx) = mpsc::sync_channel(4);
        c.feed = Some(rx);
        read_csv("Application,FrameTime\napp,8.0\n".as_bytes(), tx);
        c.poll(7);
        assert_eq!(c.fresh, [8.]);
    }
    #[test]
    fn switches_without_mixing_sources_or_processes() {
        let mut c = Capture::new();
        c.pid = 7;
        c.tried_etw = true;
        c.primary.push_back(8.0);
        assert_eq!(c.poll(7), ("DXGI ETW".into(), vec![8.0]));
        c.last_primary = Instant::now() - STALE;
        let (tx, rx) = mpsc::sync_channel(4);
        c.feed = Some(rx);
        read_csv("Application,FrameTime\napp,16.5\napp,16.8\n".as_bytes(), tx);
        assert_eq!(c.poll(7), ("PresentMon".into(), vec![16.5, 16.8]));
        assert_eq!(c.fresh, vec![16.5, 16.8]);
        c.next_retry = Instant::now() + STALE;
        assert_eq!(c.poll(7).1, vec![16.5, 16.8]);
        assert!(c.fresh.is_empty());
        c.last_backup = Some(Instant::now() - STALE);
        assert!(c.poll(7).1.is_empty());
        c.last_primary = Instant::now();
        c.primary = VecDeque::from([9.0]);
        assert_eq!(c.poll(7), ("DXGI ETW".into(), vec![9.0]));
        assert!(c.poll(0).1.is_empty());
        assert!(c.primary.is_empty() && c.backup.is_empty() && c.feed.is_none());
    }
    #[test]
    fn brief_etw_recovery_keeps_starting_sdk_without_publishing_overlap() {
        let mut c = Capture::new();
        c.pid = 8;
        c.tried_etw = true;
        c.service = Some(crate::service::Service::silent_for_test());
        c.service_attempted = true;
        let (tx, rx) = mpsc::sync_channel(4);
        c.feed = Some(rx);
        c.primary.push_back(8.);
        c.service_since = Instant::now() - Duration::from_millis(50);
        c.last_primary = Instant::now();
        c.published_qpc = 100;
        for stamp in [99, 104, 109] {
            tx.send(Interval {
                ms: 5.,
                clock: Some((stamp, 1000.)),
                chain: Some(1),
            })
            .unwrap();
        }
        assert_eq!(c.poll(8), ("DXGI ETW".into(), vec![8.]));
        assert!(c.fresh.is_empty());
        assert!(c.service.is_some() && c.feed.is_some());
        c.last_primary = Instant::now() - WARMUP;
        assert_eq!(c.poll(8), ("PresentMon SDK".into(), vec![5.]));
        assert_eq!(c.published_qpc, 109);
        assert_eq!(c.rejected_overlap, 2);
        c.poll(0);
        assert!(c.service.is_none() && c.feed.is_none());
    }

    #[test]
    fn changing_target_drops_queued_standby_intervals_before_reading_them() {
        for next_pid in [0, 9] {
            let mut c = Capture::new();
            c.pid = 8;
            c.tried_etw = true;
            c.primary.push_back(12.);
            c.reference = Some(Reference::default());
            c.service = Some(crate::service::Service::silent_for_test());
            c.service_attempted = true;
            let (tx, rx) = mpsc::sync_channel(2);
            c.feed = Some(rx);
            c.service_since = Instant::now();
            c.last_primary = Instant::now();
            let interval = || Interval {
                ms: 5.,
                clock: Some((qpc_now(), qpc_frequency().unwrap())),
                chain: Some(1),
            };
            tx.send(interval()).unwrap();
            assert_eq!(c.poll(8).0, "DXGI ETW");
            assert!(c.feed.is_some() && c.service.is_some());
            // Do not launch a real provider for the test's second target.
            c.draining = true;
            assert!(c.poll(next_pid).1.is_empty());
            assert!(c.service.is_none() && c.feed.is_none());
            assert!(matches!(
                tx.try_send(interval()),
                Err(mpsc::TrySendError::Disconnected(_))
            ));
            assert!(c.primary.is_empty() && c.backup.is_empty() && c.fresh.is_empty());
            assert!(c.reference.as_ref().unwrap().backup.is_empty());
            assert_eq!(c.rejected_overlap, 0);
            assert!(!c.service_attempted && !c.service_ready);
        }
    }

    #[test]
    fn sdk_standby_expires_without_renewal_and_never_survives_drain() {
        for (age, draining) in [(STARTUP_BURST, false), (Duration::ZERO, true)] {
            let mut c = Capture::new();
            c.pid = 8;
            c.tried_etw = true;
            c.primary.push_back(12.);
            c.service = Some(crate::service::Service::silent_for_test());
            c.service_attempted = true;
            let (_tx, rx) = mpsc::sync_channel(4);
            c.feed = Some(rx);
            c.service_since = Instant::now() - age;
            c.draining = draining;
            c.last_primary = Instant::now();
            assert_eq!(c.poll(8).0, "DXGI ETW");
            assert!(c.service.is_none() && c.feed.is_none());
            assert!(!c.service_attempted && !c.service_ready);
        }
    }

    #[test]
    fn lost_etw_events_and_silent_backup_limit_repeated_console_launches() {
        let mut c = Capture::new();
        let now = Instant::now();
        for delay in [3, 6, 12, 24, 30] {
            c.schedule_console_retry(now, true);
            assert_eq!(c.next_retry, now + Duration::from_secs(delay));
        }
    }
    #[test]
    fn repeated_access_denials_back_off_without_disabling_recovery() {
        let mut c = Capture::new();
        c.etw_error = Some(5);
        let now = Instant::now();
        for delay in [3, 6, 12, 24, 30, 30] {
            c.console_ended(now);
            assert_eq!(c.next_retry, now + Duration::from_secs(delay));
        }
        c.pid = 3;
        c.poll(0);
        assert_eq!(c.denied_retries, 0);
    }
    #[test]
    fn denied_etw_allows_one_fast_sdk_reconnect_per_target() {
        let mut c = Capture::new();
        c.pid = 8;
        c.tried_etw = true;
        c.etw_error = Some(5);
        for attempt in 0..2 {
            c.service_attempted = true;
            c.service = Some(crate::service::Service::silent_for_test());
            let (_tx, rx) = mpsc::sync_channel(1);
            c.feed = Some(rx);
            c.service_since = Instant::now() - STALE;
            c.next_retry = Instant::now() + Duration::from_secs(30);
            c.poll(8);
            assert_eq!(c.sdk_start_retries, 1);
            if attempt == 0 {
                assert!(c.service.is_none() && c.prefer_sdk(false));
            } else {
                assert!(c.service.is_some());
                c.service_since = Instant::now() - Duration::from_secs(9);
                c.poll(8);
                assert!(c.service.is_none() && !c.prefer_sdk(false));
            }
        }
    }

    #[test]
    fn silent_sdk_releases_console_fallback() {
        let mut c = Capture::new();
        c.pid = 8;
        c.tried_etw = true;
        c.service_attempted = true;
        c.service = Some(crate::service::Service::silent_for_test());
        let (_tx, rx) = mpsc::sync_channel(1);
        c.feed = Some(rx);
        c.service_since = Instant::now() - STALE;
        c.next_retry = Instant::now() + Duration::from_secs(30);
        assert!(c.poll(8).1.is_empty());
        assert!(c.service.is_none() && c.feed.is_none());
        assert!(c.next_retry <= Instant::now());
    }

    #[test]
    fn etw_decodes_kernel_and_dxgi_without_counting_tests_or_failed_presents() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut context = Context {
            client_session: None,
            markers: mpsc::sync_channel(1).0,
            pid: Arc::new(AtomicU32::new(77)),
            tx,
            ids: Arc::new(std::array::from_fn(|_| AtomicU32::new(0))),
            counts: Arc::new(std::array::from_fn(|_| AtomicU32::new(0))),
        };
        for width in [4usize, 8] {
            let mut payload = [0u8; 48];
            let mut event = EVENT_RECORD {
                UserContext: std::ptr::addr_of_mut!(context).cast(),
                UserData: payload.as_mut_ptr().cast(),
                UserDataLength: 48,
                ..Default::default()
            };
            let header = &mut event.EventHeader;
            header.ProcessId = 77;
            header.Flags = if width == 4 {
                EVENT_HEADER_FLAG_32_BIT_HEADER as u16
            } else {
                0
            };
            header.ProviderId = KERNEL;
            header.EventDescriptor.Id = 184;
            header.EventDescriptor.Version = 1;
            payload[4] = 9;
            event.UserData = payload.as_mut_ptr().cast();
            unsafe { on_event(&mut event) };
            let present = rx.try_recv().unwrap();
            assert!(present.kernel && present.chain == 9);
            payload[16 + width] = 1;
            event.UserData = payload.as_mut_ptr().cast();
            unsafe { on_event(&mut event) };
            event.EventHeader.ProviderId = DXGI;
            event.EventHeader.EventDescriptor.Id = PRESENT_START;
            payload.fill(0);
            payload[0] = 8;
            payload[width] = 1;
            event.UserData = payload.as_mut_ptr().cast();
            unsafe { on_event(&mut event) };
            assert!(rx.try_recv().is_err());
            payload[width] = 0;
            event.UserData = payload.as_mut_ptr().cast();
            unsafe { on_event(&mut event) };
            let present = rx.try_recv().unwrap();
            assert!(!present.kernel && present.chain == 8);
            event.EventHeader.ProcessId = 999;
            event.UserData = payload.as_mut_ptr().cast();
            unsafe { on_event(&mut event) };
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn fallback_can_start_before_the_graph_expires() {
        let mut c = Capture::new();
        c.pid = 123;
        c.tried_etw = true;
        c.primary.push_back(9.);
        c.last_primary = Instant::now() - WARMUP;
        let (tx, rx) = mpsc::sync_channel(4);
        c.feed = Some(rx);
        assert_eq!(c.poll(123).1, vec![9.]);
        assert!(c.fresh.is_empty());
        tx.send(Interval {
            ms: 14.,
            clock: None,
            chain: None,
        })
        .unwrap();
        assert_eq!(c.poll(123), ("PresentMon".into(), vec![14.]));
        assert!(c.discontinuity);
        assert_eq!(c.fresh, vec![14.]);
    }
    #[test]
    fn history_is_bounded_and_ordered() {
        let mut history = VecDeque::new();
        for n in 0..200 {
            push(&mut history, f64::from(n));
        }
        assert_eq!(history.len(), HISTORY);
        assert_eq!(history.front(), Some(&50.0));
        assert_eq!(history.back(), Some(&199.0));
    }

    #[test]
    fn missing_poll_cannot_oversleep_the_fallback_deadline() {
        assert_eq!(until_fallback(Duration::ZERO), 100);
        assert_eq!(until_fallback(Duration::from_micros(100_300)), 70);
        assert_eq!(until_fallback(Duration::from_micros(169_900)), 1);
        assert_eq!(until_fallback(WARMUP + Duration::from_millis(2)), 1);
    }

    #[test]
    fn warm_handoff_never_replays_published_etw_intervals() {
        let mut c = Capture::new();
        c.pid = 7;
        c.tried_etw = true;
        c.test_sdk = true;
        c.published_qpc = 100;
        c.reference = Some(Reference::default());
        let (tx, rx) = mpsc::sync_channel(8);
        let mut tracker = crate::service::generation::warm_tracker_for_test(7, rx);
        for stamp in [95, 100, 102, 107, 107, 112] {
            tx.send(Interval {
                ms: 5.,
                clock: Some((stamp, 1000.)),
                chain: Some(1),
            })
            .unwrap();
        }
        let (source, _) = c.poll_with_tracker(7, &mut tracker);
        assert_eq!(source, "PresentMon SDK");
        assert_eq!(c.warm_handoffs, 1);
        assert_eq!(c.rejected_overlap, 4);
        assert_eq!(c.fresh, [5., 5.]);
        assert_eq!(c.published_qpc, 112);
        assert_eq!(c.reference.as_ref().unwrap().backup, [(107, 5.), (112, 5.)]);
        c.poll_with_tracker(7, &mut tracker);
        assert!(c.fresh.is_empty());
        assert!(c.reference.as_ref().unwrap().backup.is_empty());
    }

    #[test]
    fn overlapping_sources_never_replay_a_frame() {
        let mut c = Capture::new();
        c.pid = 7;
        c.tried_etw = true;
        c.published_qpc = 100;
        let (tx, rx) = mpsc::sync_channel(10);
        c.feed = Some(rx);
        for (stamp, value) in [
            (99, 5.),
            (100, 5.),
            (102, 5.),
            (105, 5.),
            (105, 5.),
            (111, 6.),
        ] {
            tx.send(Interval {
                ms: value,
                clock: Some((stamp, 1000.)),
                chain: None,
            })
            .unwrap();
        }
        c.poll(7);
        assert_eq!(c.fresh, [5., 6.]);
        assert_eq!(c.rejected_overlap, 4);
        assert_eq!(c.published_qpc, 111);
    }

    #[test]
    fn console_qpc_uses_integer_ticks_and_rejects_corrupt_rows() {
        let csv = "Application,msBetweenPresents,QPCTime
app,6.25,9999999999
app,7,NA
app,7,0
";
        let (tx, rx) = mpsc::sync_channel(6);
        read_csv(csv.as_bytes(), tx);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            vec![Interval {
                ms: 6.25,
                clock: Some((9999999999, qpc_frequency().unwrap())),
                chain: None
            }]
        );
    }

    #[test]
    fn console_rejects_other_chains_and_invalid_addresses() {
        let csv = "Application,SwapChainAddress,QPCTime,msBetweenPresents\napp,0x12,100000,8\napp,0X13,105000,33\napp,18,110000,8\napp,0,120000,1\napp,NA,124000,2\napp,0x12,130000,8\n";
        let (tx, rx) = mpsc::sync_channel(10);
        read_csv(csv.as_bytes(), tx);
        let samples = rx.try_iter().collect::<Vec<_>>();
        assert_eq!(samples.len(), 3);
        assert!(samples.iter().all(|s| s.chain == Some(18) && s.ms == 8.));
    }

    #[test]
    fn presentmon_261_console_header_and_windows_line_endings() {
        let csv = concat!(
            "Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,Dropped,TimeInSeconds,msInPresentAPI,msBetweenPresents\r\n",
            "sample.exe,1,0x00000001,DXGI,1,0,0,0.02218840000000,0.12630000000000,8.94980000000000\r\n",
            "sample.exe,1,0x00000001,DXGI,1,0,0,0.03001580000000,0.16220000000000,7.82740000000000\r\n"
        );
        let (tx, rx) = mpsc::sync_channel(4);
        read_csv(csv.as_bytes(), tx);
        assert_eq!(
            rx.try_iter().map(|v| v.ms).collect::<Vec<_>>(),
            vec![8.9498, 7.8274]
        );
    }
    #[test]
    fn presentmon_csv_legacy_and_current() {
        for field in ["FrameTime", "MsBetweenPresents", "msBetweenPresents"] {
            let csv = format!("Application,{field}\ngame.exe,8.3\ngame.exe,NaN\ngame.exe,0\n");
            let (tx, rx) = mpsc::sync_channel(10);
            read_csv(csv.as_bytes(), tx);
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                vec![Interval {
                    ms: 8.3,
                    clock: None,
                    chain: None
                }]
            );
        }
    }

    #[test]
    fn slow_etw_after_silent_backup_preserves_uncovered_intervals() {
        // Relative QPC from the 10 MHz DX11 trace, not packet arrival time.
        let t = Instant::now();
        let mut c = Capture::new();
        c.last_backup = Some(t);
        c.backup_label = "PresentMon SDK";
        c.backup_clocked = true;
        c.published_qpc = 82_010_838;
        let present = |timestamp| Present {
            kernel: false,
            pid: 7,
            chain: 1,
            timestamp,
        };
        c.observe_present(
            present(100_765_343),
            10_000_000.,
            t + Duration::from_millis(1400),
        );
        assert!(c.fresh.is_empty());
        c.observe_present(
            present(102_767_292),
            10_000_000.,
            t + Duration::from_millis(1600),
        );
        assert_eq!(c.fresh, [200.1949]);
        assert_eq!(c.latest_qpc, Some((102_767_292, 10_000_000.)));
    }

    #[test]
    fn slow_etw_still_rebases_for_clockless_or_overlapping_backup() {
        for (clocked, boundary, expected_rejections) in [(false, 100, 0), (true, 300, 1)] {
            let mut c = Capture::new();
            let t = Instant::now();
            c.last_backup = Some(t);
            c.backup_clocked = clocked;
            c.published_qpc = boundary;
            for stamp in [200, 400] {
                c.observe_present(
                    Present {
                        kernel: false,
                        pid: 7,
                        chain: 1,
                        timestamp: stamp,
                    },
                    1000.,
                    t + Duration::from_millis(stamp as u64),
                );
            }
            assert!(c.fresh.is_empty());
            assert_eq!(c.rejected_overlap, expected_rejections);
        }
    }

    #[test]
    fn swapchain_switch_recovers_promptly_without_waiting_for_stale() {
        let mut c = Capture::new();
        c.pid = 7;
        c.tried_etw = true;
        c.published_qpc = 0;
        let t0 = Instant::now();
        // Old chain A builds up a large historical lead before going quiet.
        for i in 0..40 {
            let ms = i * 16;
            c.observe_present(
                Present {
                    kernel: false,
                    pid: 7,
                    chain: 0xA,
                    timestamp: 1000 + ms,
                },
                1000.0,
                t0 + Duration::from_millis(ms as u64),
            );
        }
        assert_eq!(c.primary_chain, Some(0xA));
        // Even while chain A sends a slow keep-alive before STALE (1800ms),
        // chain B's recent 250ms activity wins once it surpasses A's window count.
        c.observe_present(
            Present {
                kernel: false,
                pid: 7,
                chain: 0xA,
                timestamp: 2000,
            },
            1000.0,
            t0 + Duration::from_millis(1000),
        );
        c.fresh.clear();
        // First tie keeps A as primary; second/third B frames take over within 32ms.
        for step in 0..3 {
            let ms = 1000 + step * 16;
            c.observe_present(
                Present {
                    kernel: false,
                    pid: 7,
                    chain: 0xB,
                    timestamp: 2000 + step * 16,
                },
                1000.0,
                t0 + Duration::from_millis(ms as u64),
            );
        }
        assert_eq!(c.primary_chain, Some(0xB));
        assert_eq!(c.fresh, vec![16.0, 16.0]);
    }
}
