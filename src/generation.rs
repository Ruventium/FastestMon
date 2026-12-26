//! Optional display timeline. Independent of vendor DLL names.
//! Only tagged display events can replace the raw frame graph.
use super::{Counters, Duration, Instant, Service, Session, mpsc};
use crate::frames::Interval;
use std::{collections::VecDeque, sync::Arc};

type WarmStream = (Service, mpsc::Receiver<Interval>);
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
    worker: Option<WarmStream>,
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
    pub fn corroborate(&self, base: f64, present_ms: f64, history: &[f64]) -> Option<(f64, f64)> {
        if !base.is_finite() || base <= 0. || !present_ms.is_finite() || present_ms <= 0. {
            return None;
        }
        // A system without the SDK can still supply simulation markers.
        // Use pairs only when the independent simulation rate agrees and
        // there is no display timeline to contradict them.
        if self.recent.is_empty() {
            let total = 1000. / present_ms;
            return (paired_presents(history) && (total / base - 2.).abs() <= 0.16)
                .then_some((total, base));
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
    // Move both queues and their single SDK owner together. Only Capture
    // may publish intervals, and it still applies its QPC overlap guard.
    pub(crate) fn take_stream(&mut self, pid: u32) -> Option<WarmStream> {
        let stream = self.worker.take()?;
        // Display events are optional. Conversely, a delayed burst can arrive
        // just now but describe old Presents. Check the actual SDK QPC clock.
        if self.pid != pid || pid == 0 || !stream.0.has_recent_submission() {
            return None;
        }
        // The decoder and clock follow this worker. Switching its owner must
        // not discard the rolling display window or replay the previous batch.
        self.shared = true;
        self.fresh.clear();
        Some(stream)
    }

    pub(crate) fn resume_stream(&mut self, pid: u32, stream: WarmStream) {
        self.shared = false;
        self.reset_if_changed(pid, self.latency_enabled, false);
        self.worker = Some(stream);
        self.retry = Some(Instant::now() + Duration::from_secs(30));
    }

    fn reset_if_changed(&mut self, pid: u32, latency_enabled: bool, shared: bool) {
        if self.pid != pid || self.shared != shared {
            *self = Self {
                pid,
                latency_enabled,
                shared,
                ..Self::default()
            };
        } else if self.latency_enabled != latency_enabled {
            // Both display paths already request latency. Changing the profile
            // only changes which samples we retain, not the SDK subscription.
            self.latency_enabled = latency_enabled;
            self.display_latency.values.clear();
            self.input_latency.values.clear();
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

    pub fn poll(
        &mut self,
        pid: u32,
        latency_enabled: bool,
        stats: &Arc<Counters>,
    ) -> Option<(f64, f64)> {
        self.reset_if_changed(pid, latency_enabled, false);
        if pid == 0 {
            return None;
        }
        if self.worker.is_none() && self.retry.is_none_or(|t| Instant::now() >= t) {
            self.retry = Some(Instant::now() + Duration::from_secs(30));
            self.worker = Some(Service::start(pid, true, true, stats.clone()));
        }
        // While ETW is primary only the display timeline is consumed here.
        // Drain standby submissions so the bounded queue cannot accumulate
        // history. Never pass them to the overlay, CSV or reference path.
        if let Some((_, intervals)) = &self.worker {
            for _ in intervals.try_iter().take(4096) {}
        }
        while let Some((service, _)) = &self.worker {
            match service.display_events.try_recv() {
                Ok(events) => self.ingest(events),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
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

// Some x2 streams take over a millisecond to submit the second Present.
// Require a full run with the same phase and a tenfold separation in
// every pair. Never extend this tolerance to arbitrary multi-frame bursts.
fn paired_presents(history: &[f64]) -> bool {
    const WINDOW: usize = 20;
    let Some(tail) = history.last_chunk::<WINDOW>() else {
        return false;
    };
    let short = usize::from(tail[1] < tail[0]);
    tail.as_chunks::<2>().0.iter().all(|pair| {
        let (a, b) = (pair[short], pair[1 - short]);
        a > 0. && a < 3. && b.is_finite() && b >= 8. && b >= 10. * a
    })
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
    if paired_presents(history) {
        return Some((fps, fps / 2.));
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
fn paired_presents_allow_jitter_in_either_phase_but_never_double_the_total() {
    let mut history = [0.93, 39., 1.27, 42., 0.76, 46., 2.25, 35., 1., 48.].repeat(2);
    let mean = history.iter().sum::<f64>() / history.len() as f64;
    let total = 1000. / mean;
    assert_eq!(estimate(0, &history[..19], mean), None);
    for _ in 0..2 {
        assert_eq!(estimate(0, &history, mean), Some((total, total / 2.)));
        assert_eq!(estimate(1, &history, mean), None);
        assert_eq!(estimate(2, &history, mean), Some((total * 2., total)));
        history.rotate_left(1);
    }
    history.swap(8, 9);
    assert_eq!(estimate(0, &history, mean), None);
}

#[test]
fn ordinary_jitter_and_isolated_hitches_do_not_imply_generation() {
    for pair in [
        [1.2, 6.],
        [2.4, 18.],
        [3., 44.],
        [8., 16.],
        [1., f64::INFINITY],
    ] {
        assert_eq!(estimate(0, &pair.repeat(10), 10.), None);
    }
    let mut history = [1.; 20];
    history[13] = 42.;
    assert_eq!(estimate(0, &history, 3.), None);
    for step in 3..=6 {
        let mut burst = vec![0.25; step];
        burst[0] = 36.;
        assert_eq!(
            estimate(0, &burst.repeat(10), 10.),
            Some((100., 100. / step as f64))
        );
    }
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
    let paired = [39., 1.].repeat(10);
    assert_eq!(t.corroborate(25., 20., &paired), Some((50., 25.)));
    assert_eq!(t.corroborate(50., 20., &paired), None);
    assert_eq!(t.corroborate(25., 20., &[20.; 20]), None);
    t.recent.extend([(APP, 10.); 100]);
    assert_eq!(t.corroborate(25., 20., &paired), None);
    assert_eq!(t.corroborate(50., 10., &[]), Some((100., 50.)));
    assert_eq!(t.corroborate(100., 10., &[]), None);
    assert_eq!(t.corroborate(50., 20., &[]), None);
    t.recent.push_back((3, 10.));
    assert_eq!(t.corroborate(50., 10., &[]), None);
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

#[cfg(test)]
pub(crate) fn warm_tracker_for_test(pid: u32, rx: mpsc::Receiver<Interval>) -> Tracker {
    let mut tracker = Tracker::default();
    let service = Service::silent_for_test();
    service
        .latest_submission
        .store(crate::frames::qpc_now(), super::Relaxed);
    tracker.resume_stream(pid, (service, rx));
    tracker
}

#[test]
fn rejecting_a_stale_stream_never_waits_for_native_cleanup() {
    // Keep simulated pmCloseSession blocked until the window has returned
    // from take_stream. A synchronous join would time out this test.
    let (release, blocked) = mpsc::channel();
    let (done, completed) = mpsc::channel();
    let (stopped, cancelled) = mpsc::channel();
    let (returned, result) = mpsc::channel();
    let ui = std::thread::spawn(move || {
        let mut tracker = Tracker::default();
        let mut service = Service::silent_for_test();
        let (stop, end) = mpsc::channel();
        service.stop = stop;
        service.worker = Some(std::thread::spawn(move || {
            end.recv().unwrap();
            stopped.send(()).unwrap();
            blocked.recv().unwrap();
            done.send(()).unwrap();
        }));
        tracker.resume_stream(42, (service, mpsc::sync_channel(1).1));
        assert!(tracker.take_stream(42).is_none());
        returned.send(()).unwrap();
    });
    cancelled.recv_timeout(Duration::from_secs(3)).unwrap();
    let responsive = result.recv_timeout(Duration::from_secs(1));
    release.send(()).unwrap();
    completed.recv_timeout(Duration::from_secs(3)).unwrap();
    ui.join().unwrap();
    responsive.expect("UI waited for SDK shutdown");
}

#[test]
fn transfer_requires_a_live_stream_for_the_same_target() {
    for (target, age, expected) in [(42, 0, true), (43, 0, false), (42, 400, false)] {
        let mut tracker = Tracker::default();
        let (tx, rx) = mpsc::sync_channel(1);
        let service = Service::silent_for_test();
        let ticks = (crate::frames::qpc_frequency().unwrap() * age as f64 / 1000.) as u64;
        service.latest_submission.store(
            crate::frames::qpc_now().saturating_sub(ticks),
            super::Relaxed,
        );
        tracker.resume_stream(42, (service, rx));
        tracker.last = Some(Instant::now() - Duration::from_millis(age));
        let stream = tracker.take_stream(target);
        assert_eq!(stream.is_some(), expected);
        assert!(tracker.take_stream(target).is_none());
        assert_eq!(
            tx.try_send(Interval {
                ms: 12.,
                clock: None,
                chain: None
            })
            .is_ok(),
            expected
        );
    }
}

#[test]
fn recent_submissions_are_eligible_without_display_events() {
    let (_tx, rx) = mpsc::sync_channel(1);
    let mut tracker = warm_tracker_for_test(42, rx);
    assert!(tracker.last.is_none());
    assert!(tracker.take_stream(42).is_some());
}

#[test]
fn a_display_update_alone_cannot_prove_the_submission_stream_is_live() {
    let mut tracker = Tracker::default();
    let (_tx, rx) = mpsc::sync_channel(1);
    tracker.resume_stream(42, (Service::silent_for_test(), rx));
    tracker.last = Some(Instant::now());
    assert!(tracker.take_stream(42).is_none());
}

#[test]
fn changing_latency_visibility_preserves_worker_and_frame_history() {
    let (_tx, rx) = mpsc::sync_channel(1);
    let mut tracker = warm_tracker_for_test(42, rx);
    let retry = tracker.retry;
    tracker.reset_if_changed(42, true, false);
    tracker.ingest(vec![DisplayEvent {
        kind: APP,
        ms: 10.,
        latency: Latency {
            display_ms: Some(15.),
            input_ms: Some(25.),
        },
    }]);
    assert_eq!(tracker.latency().input_ms, Some(25.));
    for enabled in [false, true, false] {
        tracker.reset_if_changed(42, enabled, false);
        assert!(tracker.worker.is_some());
        assert_eq!(tracker.retry, retry);
        assert_eq!(tracker.recent.len(), 1);
        assert!(tracker.fresh.is_empty());
        assert_eq!(tracker.latency(), Latency::default());
    }
}

#[test]
fn warm_round_trip_preserves_rates_and_latency_without_replaying_frames() {
    let (_tx, rx) = mpsc::sync_channel(1);
    let mut tracker = warm_tracker_for_test(42, rx);
    tracker.latency_enabled = true;
    tracker.ingest(
        (0..50)
            .map(|i| DisplayEvent {
                kind: if i % 2 == 0 { APP } else { XEFG },
                ms: 10.,
                latency: Latency {
                    display_ms: Some(22.),
                    input_ms: None,
                },
            })
            .collect(),
    );
    let stream = tracker.take_stream(42).unwrap();
    assert_eq!(tracker.poll_shared(42, true, vec![]), Some((100., 50.)));
    assert!(tracker.fresh.is_empty());
    tracker.resume_stream(42, stream);
    assert_eq!(tracker.current_rates(), Some((100., 50.)));
    assert_eq!(tracker.latency().display_ms, Some(22.));
    assert!(tracker.fresh.is_empty());
    tracker.reset_if_changed(43, true, false);
    assert_eq!(tracker.current_rates(), None);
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
    assert!(t.corroborate(f64::NAN, 8., &[]).is_none());
}
