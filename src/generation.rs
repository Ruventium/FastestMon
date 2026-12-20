//! Optional display timeline. Independent of vendor DLL names.
//! Only tagged display events can replace the raw frame graph.
use super::{Duration, Instant, Session, mpsc, thread};
use std::collections::VecDeque;
const APP: u32 = 2;
const XEFG: u32 = 50;
const AFMF: u32 = 100;
const RESET: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Latency {
    pub display_ms: Option<f64>,
    pub input_ms: Option<f64>,
}

#[derive(Clone, Copy)]
pub(crate) struct DisplayEvent {
    kind: u32,
    ms: f64,
    latency: Latency,
}
impl DisplayEvent {
    pub(super) fn reset() -> Self {
        Self {
            kind: RESET,
            ms: 0.,
            latency: Latency::default(),
        }
    }
}
#[derive(Default)]
struct LatencySamples {
    values: VecDeque<(Instant, f64)>,
}
impl LatencySamples {
    fn observe(&mut self, value: Option<f64>, now: Instant) {
        if let Some(value) = value.filter(|x| x.is_finite() && *x > 0. && *x <= 5000.) {
            self.values.push_back((now, value));
        }
        self.prune(now);
        while self.values.len() > 256 {
            self.values.pop_front();
        }
    }
    fn prune(&mut self, now: Instant) {
        while self
            .values
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > Duration::from_secs(2))
        {
            self.values.pop_front();
        }
    }
    fn median(&mut self, now: Instant) -> Option<f64> {
        self.prune(now);
        let mut v: Vec<_> = self.values.iter().map(|(_, v)| *v).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        Some((v[(v.len() - 1) / 2] + v[v.len() / 2]) * 0.5)
    }
}

#[derive(Default)]
pub struct Tracker {
    pid: u32,
    rx: Option<mpsc::Receiver<Vec<DisplayEvent>>>,
    worker: Option<thread::JoinHandle<()>>,
    stop: Option<mpsc::Sender<()>>,
    shared: bool,
    latency_enabled: bool,
    display_latency: LatencySamples,
    input_latency: LatencySamples,
    retry: Option<Instant>,
    last: Option<Instant>,
    recent: VecDeque<(u32, f64)>,
    pub fresh: Vec<f64>,
}

impl Tracker {
    // Independent clocks must agree on the output rate. Discard repeated
    // frames, unstable cadence and non-integral simulation/display ratios.
    pub fn corroborate(&self, base: f64, present_ms: f64) -> Option<(f64, f64)> {
        if !base.is_finite() || base <= 0. || !present_ms.is_finite() || present_ms <= 0. {
            return None;
        }
        let mut elapsed = 0.;
        let mut count = 0;
        let mut squares = 0.;
        for &(kind, ms) in self.recent.iter().rev() {
            if kind > APP {
                return None;
            }
            elapsed += ms;
            squares += ms * ms;
            count += 1;
            if elapsed >= 900. {
                break;
            }
        }
        if elapsed < 600. || count < 16 || squares * f64::from(count) > elapsed * elapsed * 1.25 {
            return None;
        }
        let display = 1000. * f64::from(count) / elapsed;
        let multiple = (display / base).round();
        if !(2. ..=6.).contains(&multiple)
            || (display / base - multiple).abs() > 0.16
            || (display * present_ms / 1000. - 1.).abs() > 0.2
        {
            return None;
        }
        Some((display, base))
    }
    pub fn label(&self) -> &'static str {
        match self
            .recent
            .iter()
            .rev()
            .map(|x| x.0)
            .find(|v| *v == XEFG || *v == AFMF)
        {
            Some(XEFG) => "XeFG",
            Some(AFMF) => "AFMF",
            _ => "FG",
        }
    }
    pub fn latency(&mut self) -> Latency {
        let now = Instant::now();
        Latency {
            display_ms: self.display_latency.median(now),
            input_ms: self.input_latency.median(now),
        }
    }
    pub fn stop_external(&mut self) {
        // Closing the receiver unblocks a producer waiting on a full queue.
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.rx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    fn reset_if_changed(&mut self, pid: u32, latency_enabled: bool, shared: bool) {
        if self.pid != pid || self.latency_enabled != latency_enabled || self.shared != shared {
            self.stop_external();
            *self = Self {
                pid,
                latency_enabled,
                shared,
                ..Self::default()
            };
        }
        self.fresh.clear();
    }

    fn clear_timeline(&mut self) {
        self.last = None;
        self.recent.clear();
        self.fresh.clear();
        self.display_latency.values.clear();
        self.input_latency.values.clear();
    }

    fn ingest(&mut self, events: Vec<DisplayEvent>) {
        let now = Instant::now();
        // A stalled worker may resume before the next empty poll. Never blend
        // its old display clock or input samples into a new burst.
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_millis(1800))
        {
            self.clear_timeline();
        }
        for DisplayEvent { kind, ms, latency } in events {
            if kind == RESET {
                self.clear_timeline();
                continue;
            }
            self.last = Some(now);
            if self.latency_enabled {
                self.display_latency.observe(latency.display_ms, now);
                self.input_latency.observe(latency.input_ms, now);
            }
            self.fresh.push(ms);
            self.recent.push_back((kind, ms));
            if self.recent.len() > 512 {
                self.recent.pop_front();
            }
        }
    }

    fn current_rates(&mut self) -> Option<(f64, f64)> {
        if self
            .last
            .is_some_and(|at| at.elapsed() > Duration::from_millis(1800))
        {
            self.clear_timeline();
        }
        rates(&self.recent)
    }

    pub fn poll_shared(
        &mut self,
        pid: u32,
        latency_enabled: bool,
        events: Vec<DisplayEvent>,
    ) -> Option<(f64, f64)> {
        self.reset_if_changed(pid, latency_enabled, true);
        self.ingest(events);
        self.current_rates()
    }

    pub fn poll(&mut self, pid: u32, latency_enabled: bool) -> Option<(f64, f64)> {
        self.reset_if_changed(pid, latency_enabled, false);
        if pid == 0 {
            return None;
        }
        if self.rx.is_none() && self.retry.is_none_or(|t| Instant::now() >= t) {
            let (tx, rx) = mpsc::sync_channel(16);
            let (stop, end) = mpsc::channel();
            self.stop = Some(stop);
            self.rx = Some(rx);
            self.retry = Some(Instant::now() + Duration::from_secs(30));
            self.worker = Some(thread::spawn(move || {
                let _ = collect(pid, latency_enabled, tx, end);
            }));
        }
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(events) => self.ingest(events),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.stop_external();
                    self.clear_timeline();
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        self.current_rates()
    }
}

fn rates(events: &VecDeque<(u32, f64)>) -> Option<(f64, f64)> {
    let mut provider = None;
    let (mut app, mut generated, mut elapsed) = (0, 0, 0.);
    for &(kind, ms) in events.iter().rev() {
        match kind {
            APP => app += 1,
            XEFG | AFMF => {
                if provider.is_some_and(|id| id != kind) {
                    return None;
                }
                provider = Some(kind);
                generated += 1;
            }
            _ => return None,
        }
        elapsed += ms;
        if elapsed >= 500. {
            break;
        }
    }
    if generated < 2 || app < 2 || elapsed < 150. {
        return None;
    }
    Some((
        1000. * f64::from(app + generated) / elapsed,
        1000. * f64::from(app) / elapsed,
    ))
}

// A repeated burst is evidence for an estimate only. A few short presents
// or an ordinary high-refresh stream must not change the readout.
pub fn estimate(mode: i8, history: &[f64], mean: f64) -> Option<(f64, f64)> {
    if !(mean.is_finite() && mean > 0.) {
        return None;
    }
    let fps = 1000. / mean;
    match mode {
        2..=6 => return Some((fps * f64::from(mode), fps)),
        -6..=-2 => return Some((fps, fps / f64::from(-mode))),
        0 => (),
        _ => return None,
    }
    let mut bursts = history
        .iter()
        .rev()
        .take(96)
        .enumerate()
        .filter_map(|(i, &ms)| (ms >= 2.).then_some(i));
    let first = bursts.next()?;
    let step = bursts.next()? - first;
    if !(2..=6).contains(&step) || first >= step {
        return None;
    }
    let n = step * 10;
    let slice = history.get(history.len().checked_sub(n)?..)?;
    if !slice.iter().rev().enumerate().all(|(i, &ms)| {
        if i % step == first {
            ms >= 2.
        } else {
            ms > 0. && ms < 0.85
        }
    }) {
        return None;
    }
    Some((fps, fps / step as f64))
}

#[test]
fn burst_estimate_is_distinct_from_tagged_measurements() {
    let paired = [16., 0.25].repeat(16);
    assert_eq!(estimate(0, &paired, 8.), Some((125., 62.5)));
    assert_eq!(estimate(0, &[0.4; 64], 0.4), None);
    assert_eq!(estimate(0, &[8.; 64], 8.), None);
    assert_eq!(estimate(1, &paired, 8.), None);
    assert_eq!(estimate(3, &[], 20.), Some((150., 50.)));
    assert_eq!(estimate(-4, &[], 5.), Some((200., 50.)));
    let mut v = VecDeque::new();
    for _ in 0..10 {
        v.extend([(AFMF, 8.), (APP, 12.)]);
    }
    assert_eq!(rates(&v), Some((100., 50.)));
}

pub(super) struct Decoder {
    start: u64,
    selector: crate::chains::Selector,
}
impl Decoder {
    pub(super) fn new(start: u64) -> Self {
        Self {
            start,
            selector: Default::default(),
        }
    }
    pub(super) fn decode(&mut self, s: &Session, buf: &[u64], count: usize) -> Vec<DisplayEvent> {
        let Some((kind, time)) = s.display_offsets else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for i in 0..count {
            // Session validated the returned stride, sizes and offsets.
            let (chain, stamp, ty, ms, latency) = unsafe {
                let p = buf.as_ptr().cast::<u8>().add(i * s.stride);
                (
                    p.add(s.chain).cast::<u64>().read_unaligned(),
                    p.add(s.stamp).cast::<u64>().read_unaligned(),
                    p.add(kind).cast::<u32>().read_unaligned(),
                    p.add(time).cast::<f64>().read_unaligned(),
                    Latency {
                        display_ms: s.latency_offsets[0]
                            .map(|offset| p.add(offset).cast::<f64>().read_unaligned()),
                        input_ms: s.latency_offsets[1]
                            .map(|offset| p.add(offset).cast::<f64>().read_unaligned()),
                    },
                )
            };
            if stamp < self.start {
                continue;
            }
            let Some(previous) = self.selector.observe(chain, stamp, s.frequency) else {
                continue;
            };
            if previous == 0 || (stamp - previous) as f64 > s.frequency * 1.8 {
                events.push(DisplayEvent::reset());
            }
            if ms.is_finite() && ms > 0. && ms < 1800. {
                // Generated/repeated frames don't have independent input timing.
                let latency = if ty <= APP {
                    latency
                } else {
                    Latency::default()
                };
                events.push(DisplayEvent {
                    kind: ty,
                    ms,
                    latency,
                });
            }
        }
        events
    }
}

fn collect(
    pid: u32,
    latency: bool,
    tx: mpsc::SyncSender<Vec<DisplayEvent>>,
    end: mpsc::Receiver<()>,
) -> Option<()> {
    let start = crate::frames::qpc_now();
    let s = Session::open(pid, true, latency)?;
    s.display_offsets?;
    let mut decoder = Decoder::new(start);
    const LIMIT: usize = 256;
    let mut buf = vec![0u64; (s.stride * LIMIT).div_ceil(8)];
    let mut heartbeat = Instant::now();
    loop {
        let mut n = LIMIT as u32;
        // The session validated every offset and the driver receives LIMIT slots.
        let rc = unsafe { (s.consume)(s.query, pid, buf.as_mut_ptr().cast(), &mut n) };
        if rc != 0 || n as usize > LIMIT {
            return None;
        }
        let events = decoder.decode(&s, &buf, n as usize);
        // A heartbeat also stops an idle worker when the foreground PID changes.
        if !events.is_empty() || heartbeat.elapsed() >= Duration::from_millis(250) {
            tx.send(events).ok()?;
            heartbeat = Instant::now();
        }
        let delay = if n as usize == LIMIT {
            Duration::ZERO
        } else {
            Duration::from_millis(25)
        };
        if !matches!(
            end.recv_timeout(delay),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return Some(());
        }
    }
}

#[test]
fn tagged_display_rates_exclude_unmarked_streams_and_expire_on_disable() {
    let mut v = VecDeque::from([(APP, 10.); 50]);
    assert_eq!(rates(&v), None);
    for _ in 0..25 {
        v.extend([(XEFG, 9.), (APP, 11.)]);
    }
    assert_eq!(rates(&v), Some((100., 50.)));
    v.extend([(APP, 10.); 50]);
    assert_eq!(rates(&v), None);
    v.extend([(XEFG, 10.), (XEFG, 10.), (1, 10.)]);
    assert_eq!(rates(&v), None);
}

#[test]
fn simulation_estimates_require_independent_agreement() {
    let mut t = Tracker::default();
    t.recent.extend([(APP, 10.); 100]);
    assert_eq!(t.corroborate(50., 10.), Some((100., 50.)));
    assert_eq!(t.corroborate(100., 10.), None);
    assert_eq!(t.corroborate(50., 20.), None);
    t.recent.push_back((3, 10.));
    assert_eq!(t.corroborate(50., 10.), None);
}

#[test]
fn latency_samples_expire_and_reject_missing_values() {
    let now = Instant::now();
    let mut samples = LatencySamples::default();
    for value in [0., f64::NAN, -1., 10000., 12., 18., 24.] {
        samples.observe(Some(value), now);
    }
    assert_eq!(samples.median(now), Some(18.));
    assert_eq!(samples.median(now + Duration::from_secs(3)), None);
}

#[test]
fn shared_stream_keeps_single_sdk_owner_and_resets_for_other_pid() {
    let mut tracker = Tracker::default();
    let events = (0..50)
        .map(|i| DisplayEvent {
            kind: if i % 2 == 0 { APP } else { XEFG },
            ms: 10.,
            latency: Latency {
                display_ms: Some(22.),
                input_ms: None,
            },
        })
        .collect();
    assert_eq!(tracker.poll_shared(42, true, events), Some((100., 50.)));
    assert!(tracker.worker.is_none());
    assert_eq!(tracker.latency().display_ms, Some(22.));
    assert_eq!(tracker.poll_shared(43, true, Vec::new()), None);
    assert_eq!(tracker.latency(), Latency::default());
}

#[test]
fn a_resumed_stream_drops_old_frames_and_latency_before_ingest() {
    let mut t = Tracker {
        last: Some(Instant::now() - Duration::from_secs(2)),
        latency_enabled: true,
        ..Default::default()
    };
    t.display_latency.observe(Some(32.), Instant::now());
    for _ in 0..20 {
        t.recent.extend([(XEFG, 10.), (APP, 10.)]);
    }
    assert!(rates(&t.recent).is_some());
    t.recent.push_back((AFMF, 10.));
    assert!(rates(&t.recent).is_none());
    t.ingest(vec![DisplayEvent {
        kind: APP,
        ms: 8.,
        latency: Latency::default(),
    }]);
    assert_eq!(t.recent.len(), 1);
    assert_eq!(t.fresh, vec![8.]);
    assert_eq!(t.latency(), Latency::default());
    assert!(t.corroborate(f64::NAN, 8.).is_none());
}
