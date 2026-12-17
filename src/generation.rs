//! Optional display timeline. Independent of vendor DLL names.
//! Only tagged display events can replace the raw frame graph.
use super::{Duration, Instant, Session, mpsc, thread};
use std::collections::VecDeque;
const APP: u32 = 2;
const XEFG: u32 = 50;
const AFMF: u32 = 100;
const RESET: u32 = u32::MAX;

#[derive(Default)]
pub struct Tracker {
    pid: u32,
    rx: Option<mpsc::Receiver<Vec<(u32, f64)>>>,
    retry: Option<Instant>,
    last: Option<Instant>,
    recent: VecDeque<(u32, f64)>,
    pub fresh: Vec<f64>,
}

impl Tracker {
    // Independent clocks must agree on the output rate. Discard repeated
    // frames, unstable cadence and non-integral simulation/display ratios.
    pub fn corroborate(&self, base: f64, present_ms: f64) -> Option<(f64, f64)> {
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
    pub fn poll(&mut self, pid: u32) -> Option<(f64, f64)> {
        if self.pid != pid {
            *self = Self {
                pid,
                ..Self::default()
            };
        }
        if pid == 0 {
            return None;
        }
        if self.rx.is_none() && self.retry.is_none_or(|t| Instant::now() >= t) {
            let (tx, rx) = mpsc::sync_channel(16);
            self.rx = Some(rx);
            self.retry = Some(Instant::now() + Duration::from_secs(30));
            thread::spawn(move || {
                let _ = collect(pid, tx);
            });
        }
        self.fresh.clear();
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(events) => {
                    for (kind, ms) in events {
                        if kind == RESET {
                            self.recent.clear();
                            self.fresh.clear();
                            continue;
                        }
                        self.last = Some(Instant::now());
                        self.fresh.push(ms);
                        self.recent.push_back((kind, ms));
                        if self.recent.len() > 512 {
                            self.recent.pop_front();
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.recent.clear();
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_millis(1800))
        {
            self.recent.clear();
        }
        rates(&self.recent)
    }
}

fn rates(events: &VecDeque<(u32, f64)>) -> Option<(f64, f64)> {
    let (mut app, mut generated, mut elapsed) = (0, 0, 0.);
    for &(kind, ms) in events.iter().rev() {
        match kind {
            APP => app += 1,
            XEFG | AFMF => generated += 1,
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

fn collect(pid: u32, tx: mpsc::SyncSender<Vec<(u32, f64)>>) -> Option<()> {
    let start = crate::frames::qpc_now();
    let s = Session::open(pid, true)?;
    let (kind, time) = s.display_offsets?;
    let mut selector = crate::chains::Selector::default();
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
        let mut events = Vec::new();
        for i in 0..n as usize {
            let (chain, stamp, ty, ms) = unsafe {
                let p = buf.as_ptr().cast::<u8>().add(i * s.stride);
                (
                    p.add(s.chain).cast::<u64>().read_unaligned(),
                    p.add(s.stamp).cast::<u64>().read_unaligned(),
                    p.add(kind).cast::<u32>().read_unaligned(),
                    p.add(time).cast::<f64>().read_unaligned(),
                )
            };
            if stamp < start {
                continue;
            }
            let Some(previous) = selector.observe(chain, stamp, s.frequency) else {
                continue;
            };
            if previous == 0 || (stamp - previous) as f64 > s.frequency * 1.8 {
                events.push((RESET, 0.));
            }
            // Dropped presents have no positive display duration.
            if ms.is_finite() && ms > 0. && ms < 1800. {
                events.push((ty, ms));
            }
        }
        // A heartbeat also stops an idle worker when the foreground PID changes.
        if !events.is_empty() || heartbeat.elapsed() >= Duration::from_millis(250) {
            tx.send(events).ok()?;
            heartbeat = Instant::now();
        }
        if (n as usize) < LIMIT {
            thread::sleep(Duration::from_millis(25));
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
