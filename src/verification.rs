//! Test-only observation path enabled by --verify-switch. The live pipeline
//! discards primary events during the outage. Compare the backup afterwards,
//! over the same Present_Start window, not two consecutive game scenes.
use crate::frames::{Reference, qpc_frequency};
use std::{collections::HashMap, fmt::Write};

#[derive(Default)]
pub struct Comparison {
    chains: HashMap<u64, Vec<u64>>,
    backup: Vec<(u64, f64)>,
    max_gap_ms: u128,
    gaps_500ms: u64,
    pub empty_graph: usize,
}

struct Match {
    reference: usize,
    exact: usize,
    aligned: usize,
    spanning: usize,
    interior: usize,
    absent: usize,
    p95_skew_us: f64,
    p95_delta_us: f64,
    fps: f64,
    reference_fps: f64,
}

// Independent ETW sessions can timestamp one call a few ticks apart.
// A close endpoint alone is insufficient: the preceding interval must
// also agree. Do not match one reference event to multiple samples.
const TOLERANCE_US: f64 = 50.;

fn nearest(stamps: &[u64], tick: u64) -> usize {
    let i = stamps.partition_point(|&s| s < tick);
    if i > 0 && (i == stamps.len() || tick - stamps[i - 1] < stamps[i] - tick) {
        i - 1
    } else {
        i
    }
}

fn p95(mut values: Vec<u64>, frequency: f64) -> f64 {
    values.sort_unstable();
    values[(values.len() * 95).div_ceil(100) - 1] as f64 * 1e6 / frequency
}

impl Comparison {
    pub fn record_gap(&mut self, gap_ms: u128) {
        self.max_gap_ms = self.max_gap_ms.max(gap_ms);
        self.gaps_500ms += u64::from(gap_ms >= crate::benchmark::LATE_MS);
    }

    pub fn observe(&mut self, events: &Reference) {
        for &(chain, tick) in &events.dxgi {
            self.chains.entry(chain).or_default().push(tick);
        }
        self.backup.extend_from_slice(&events.backup);
    }

    // Include every reference chain, but never serialize its native address.
    // The anonymous index is local to this cycle, not an SDK chain ID.
    pub fn trace(&self, cycle: usize, log: &mut String) {
        for (index, ticks) in self.chains.values().enumerate() {
            let _ = writeln!(
                log,
                "dxgi_trace={cycle} chain_index={index} present_qpc={ticks:?}"
            );
        }
        let _ = writeln!(
            log,
            "accepted_trace={cycle} present_qpc={:?}",
            self.backup.iter().map(|v| v.0).collect::<Vec<_>>()
        );
    }

    fn compare(&mut self, frequency: f64, raw: Option<&[u64]>) -> Option<Match> {
        let &(first, ms) = self.backup.first()?;
        let start = first.checked_sub((ms * frequency / 1000.).round() as u64)?;
        let end = self.backup.last()?.0;
        if end <= start {
            return None;
        }
        // A game may have multiple swap chains. Select the one containing
        // the most matching endpoints; never sum events from other windows.
        let mut best = None;
        for stamps in self.chains.values_mut() {
            stamps.sort_unstable();
            let a = nearest(stamps, start);
            let b = nearest(stamps, end);
            if b <= a {
                continue;
            }
            let mut exact = 0;
            let mut aligned = 0;
            let mut spanning = 0;
            let mut interior = 0;
            let mut absent = 0;
            let mut last_match = None;
            let mut skews = vec![];
            let mut errors = vec![];
            let tolerance = (frequency * TOLERANCE_US / 1e6).floor() as u64;
            for &(stamp, value) in &self.backup {
                let i = nearest(stamps, stamp);
                if i == 0 {
                    continue;
                }
                let skew = stamp.abs_diff(stamps[i]);
                let ticks = (value * frequency / 1000.).round() as u64;
                let error = (stamps[i] - stamps[i - 1]).abs_diff(ticks);
                // Evidence only: both endpoints agree, but the backup interval
                // spans multiple DXGI submissions. Never split it or credit it
                // as multiple matches. The broker hashes chain IDs independently.
                if skew <= tolerance
                    && let Some(begin) = stamp.checked_sub(ticks)
                {
                    let j = nearest(stamps, begin);
                    if j + 1 < i && stamps[j].abs_diff(begin) <= tolerance {
                        spanning += 1;
                        interior += i - j - 1;
                        // Raw events cover every chain. Never credit a nearby
                        // timestamp as an extra accepted interval.
                        if let Some(raw) = raw {
                            for &tick in &stamps[j + 1..i] {
                                if raw.is_empty()
                                    || raw[nearest(raw, tick)].abs_diff(tick) > tolerance
                                {
                                    absent += 1;
                                }
                            }
                        }
                    }
                }
                skews.push(skew);
                errors.push(error);
                if skew <= tolerance && error <= tolerance && last_match != Some(i) {
                    aligned += 1;
                    exact += usize::from(skew == 0 && error == 0);
                    last_match = Some(i);
                }
            }
            if !skews.is_empty() && best.as_ref().is_none_or(|m: &Match| m.aligned < aligned) {
                let duration: f64 = self.backup.iter().map(|(_, value)| value).sum();
                best = Some(Match {
                    reference: b - a,
                    exact,
                    aligned,
                    spanning,
                    interior,
                    absent,
                    p95_skew_us: p95(skews, frequency),
                    p95_delta_us: p95(errors, frequency),
                    fps: self.backup.len() as f64 * 1000. / duration,
                    reference_fps: (b - a) as f64 * frequency / (stamps[b] - stamps[a]) as f64,
                });
            }
        }
        best
    }

    pub fn report(&mut self, cycle: usize, log: &mut String, raw: Option<&[u64]>) -> bool {
        let _ = writeln!(
            log,
            "cycle_delivery={cycle} max_gap_ms={} gaps_500ms={} empty_graph={}",
            self.max_gap_ms, self.gaps_500ms, self.empty_graph
        );
        let Some(m) = qpc_frequency().and_then(|frequency| self.compare(frequency, raw)) else {
            let _ = writeln!(log, "cycle={cycle} dxgi_comparison=unavailable");
            // DxgKrnl-only games do not expose a corresponding DXGI stream.
            return self.chains.is_empty();
        };
        if raw.is_some() {
            let _ = writeln!(
                log,
                "sdk_coverage={cycle} interior_dxgi={} absent_from_raw_50us={}",
                m.interior, m.absent
            );
        }
        let total = self.backup.len();
        let ok = total >= 30
            && m.aligned * 100 >= 99 * total.max(m.reference)
            && (m.fps / m.reference_fps - 1.).abs() <= 0.01;
        let _ = writeln!(
            log,
            "cycle={cycle} dxgi_comparison={} backup_intervals={total} dxgi_intervals={} identical_intervals={} within_50us={} p95_stamp_skew_us={:.2} p95_frame_error_us={:.2} backup_fps={:.3} dxgi_fps={:.3} spanning_intervals={} interior_dxgi={}",
            if ok { "pass" } else { "fail" },
            m.reference,
            m.exact,
            m.aligned,
            m.p95_skew_us,
            m.p95_delta_us,
            m.fps,
            m.reference_fps,
            m.spanning,
            m.interior
        );
        ok
    }
}

#[test]
fn qpc_trace_excludes_chain_addresses_and_keeps_reference_separate() {
    let mut c = Comparison::default();
    c.observe(&Reference {
        dxgi: vec![(999999, 100), (999999, 104)],
        backup: vec![(105, 5.)],
    });
    let mut log = String::new();
    c.trace(2, &mut log);
    assert!(log.contains("dxgi_trace=2 chain_index=0 present_qpc=[100, 104]"));
    assert!(log.contains("accepted_trace=2 present_qpc=[105]"));
    assert!(!log.contains("999999"));
}

#[test]
fn delivery_evidence_survives_an_unavailable_reference() {
    let mut c = Comparison::default();
    for gap in [499, 500, 984, 120] {
        c.record_gap(gap);
    }
    c.empty_graph = 2;
    let mut log = String::new();
    c.report(3, &mut log, None);
    assert!(log.contains("cycle_delivery=3 max_gap_ms=984 gaps_500ms=2 empty_graph=2\n"));
    assert!(log.contains("cycle=3 dxgi_comparison=unavailable"));
}

#[test]
fn compares_only_matching_swap_chain_and_time_range() {
    let mut comparison = Comparison::default();
    comparison.observe(&Reference {
        dxgi: vec![
            (1, 15),
            (2, 16),
            (1, 10),
            (1, 25),
            (1, 20),
            (1, 30),
            (2, 24),
        ],
        backup: vec![(15, 5.), (20, 5.), (25, 5.)],
    });
    let m = comparison.compare(1000., None).unwrap();
    assert_eq!(
        (m.reference, m.exact, m.fps, m.reference_fps),
        (3, 3, 200., 200.)
    );
    assert_eq!((m.spanning, m.interior), (0, 0));
    comparison.backup = vec![(15, 5.), (25, 10.)];
    let m = comparison.compare(1000., None).unwrap();
    assert_eq!((m.reference, m.exact), (3, 1));
    assert_eq!((m.spanning, m.interior, m.aligned), (1, 1, 1));
    assert!(m.fps < m.reference_fps);
    assert_eq!(
        comparison.compare(1000., Some(&[15, 25])).unwrap().absent,
        1
    );
    assert_eq!(
        comparison
            .compare(1000., Some(&[15, 20, 25]))
            .unwrap()
            .absent,
        0
    );
}

#[test]
fn spanning_requires_two_matching_endpoints_and_does_not_repair_coverage() {
    let mut c = Comparison::default();
    c.observe(&Reference {
        dxgi: (1..=7).map(|n| (1, n * 5000)).collect(),
        backup: vec![(10000, 5.), (25010, 15.02), (35000, 9.90)],
    });
    let m = c.compare(1e6, None).unwrap();
    assert_eq!((m.reference, m.aligned), (6, 1));
    assert_eq!((m.spanning, m.interior), (1, 2));
}

#[test]
fn clock_skew_does_not_mask_bad_intervals() {
    let mut c = Comparison::default();
    c.observe(&Reference {
        dxgi: vec![(1, 1000), (1, 6000), (1, 11000), (1, 16000), (1, 21000)],
        backup: vec![(6003, 5.002), (11008, 5.005), (16001, 4.90), (21100, 5.)],
    });
    let m = c.compare(1e6, None).unwrap();
    assert_eq!((m.reference, m.exact, m.aligned), (4, 0, 2));
    assert_eq!((m.p95_skew_us, m.p95_delta_us), (100., 100.));
}
