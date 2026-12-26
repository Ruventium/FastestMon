//! Rolling frame-time histogram and text readout state, independent of Win32 GDI.
use crate::config::{Layout, default_graph, default_readout};

pub const COLUMNS: usize = 150;
// Mark stale readings at the same threshold as benchmark delivery gaps.
// Time spent waiting for packets is never added to a game frame.
pub const WAIT_WARN_MS: u128 = crate::benchmark::LATE_MS;

#[derive(Clone, PartialEq)]
pub struct FrameView {
    pub bars: [f64; COLUMNS],
    pub latency: crate::service::generation::Latency,
    pub fg_label: &'static str,
    pub tagged: bool,
    pub estimated_display: Option<f64>,
    pub app_fps: Option<f64>,
    pub mean: Option<f64>,
    pid: u32,
    offset: f64,
    pending: std::collections::VecDeque<f64>,
    graph_tick: f64,
    last_text: u128,
    last_data: u128,
    event_age_ms: u16,
    readout_ms: u16,
    graph_seconds: u8,
    pub waiting_ms: u16,
}

impl FrameView {
    pub fn new() -> Self {
        Self {
            bars: [0.; COLUMNS],
            latency: Default::default(),
            fg_label: "",
            tagged: false,
            estimated_display: None,
            app_fps: None,
            mean: None,
            pid: 0,
            offset: 0.,
            pending: Default::default(),
            graph_tick: 0.,
            last_text: 0,
            last_data: 0,
            event_age_ms: 0,
            readout_ms: default_readout(),
            graph_seconds: default_graph(),
            waiting_ms: 0,
        }
    }

    pub fn refreshed_at(&self, now: u128) -> bool {
        self.last_text == now
    }

    pub fn configure(&mut self, p: &Layout) {
        if self.graph_seconds != p.graph_seconds {
            // Old columns use another time base. Do not relabel those samples.
            self.bars.fill(0.);
            self.offset = 0.;
            self.pending.clear();
            self.graph_seconds = p.graph_seconds;
        }
        self.readout_ms = p.readout_ms;
    }

    fn advance(&mut self, ms: f64, value: f64) {
        let bin_ms = self.graph_seconds as f64 * 1000. / COLUMNS as f64;
        let mut left = ms.min(COLUMNS as f64 * bin_ms);
        while left > 0. {
            if self.offset >= bin_ms {
                self.bars.rotate_left(1);
                self.bars[COLUMNS - 1] = 0.;
                self.offset = 0.;
            }
            let part = left.min(bin_ms - self.offset);
            self.bars[COLUMNS - 1] = self.bars[COLUMNS - 1].max(value);
            self.offset += part;
            left -= part;
        }
    }

    // Pace only the tail of a burst. Healthy streams stay allocation-free.
    // Never interpolate a sample or delay the numeric readout and statistics.
    fn drain_graph(&mut self, at: u128, flush: bool) {
        let mut budget = at as f64 - self.graph_tick;
        while let Some(&ms) = self.pending.front() {
            if !flush && budget < ms {
                break;
            }
            self.pending.pop_front();
            self.advance(ms, ms);
            budget -= ms;
        }
        if self.pending.is_empty() {
            self.graph_tick = at as f64;
        } else {
            self.graph_tick = at as f64 - budget;
        }
    }

    pub fn update(&mut self, pid: u32, at: u128, history: &[f64], fresh: &[f64], changed: bool) {
        self.update_timed(pid, at, history, fresh, changed, None);
    }

    pub fn update_timed(
        &mut self,
        pid: u32,
        at: u128,
        history: &[f64],
        fresh: &[f64],
        changed: bool,
        age: Option<f64>,
    ) {
        if self.pid != pid || history.is_empty() {
            *self = Self {
                readout_ms: self.readout_ms,
                graph_seconds: self.graph_seconds,
                ..Self::new()
            };
            self.pid = pid;
        }
        // A batch may already be stale when it arrives. QPC age is only
        // available on receipt, so carry it forward until the next batch.
        let previous_age = self.event_age_ms;
        let age_ms = if !fresh.is_empty() && !history.is_empty() {
            self.event_age_ms = age.unwrap_or_default().clamp(0., 60000.) as u16;
            u128::from(self.event_age_ms)
        } else if self.mean.is_some() {
            at.saturating_sub(self.last_data)
                .saturating_add(self.event_age_ms.into())
        } else {
            0
        };
        self.waiting_ms = if age_ms >= WAIT_WARN_MS {
            age_ms.min(60000) as u16 / 250 * 250
        } else {
            0
        };
        self.drain_graph(at, changed || !fresh.is_empty());
        if history.is_empty() || fresh.is_empty() {
            return;
        }
        let span = fresh.iter().sum::<f64>();
        if changed && self.mean.is_some() {
            // Compare event endpoints, not arrival times of differently aged packets.
            let gap = at.saturating_sub(self.last_data) as f64 + f64::from(previous_age)
                - f64::from(self.event_age_ms)
                - span;
            if gap > 0. {
                self.advance(gap, 0.);
            }
        }
        let mut split = fresh.len();
        if !changed && self.mean.is_some() && span > 200. && age_ms < 150 {
            let tail = ((span - 200.) * 0.5).min(120.);
            let mut pending_ms = 0.;
            while split > 1 && fresh.len() - split < 256 {
                let ms = fresh[split - 1];
                if pending_ms + ms > tail {
                    break;
                }
                pending_ms += ms;
                split -= 1;
            }
            self.pending.extend(&fresh[split..]);
        }
        for &ms in &fresh[..split] {
            self.advance(ms, ms);
        }
        self.last_data = at;
        if changed
            || self.mean.is_none()
            || at.saturating_sub(self.last_text) >= u128::from(self.readout_ms)
        {
            let (mut sum, mut n) = (0., 0);
            for ms in history.iter().rev() {
                sum += ms;
                n += 1;
                if sum >= 500. {
                    break;
                }
            }
            self.mean = Some(sum / n as f64);
            self.last_text = at;
        }
    }
}

pub fn estimate_label(mode: i8) -> &'static str {
    match mode.unsigned_abs() {
        2 => "≈FG ×2",
        3 => "≈FG ×3",
        4 => "≈FG ×4",
        5 => "≈FG ×5",
        6 => "≈FG ×6",
        _ => "≈FG",
    }
}

pub fn rate_label(mode: i8, total: f64, base: f64) -> &'static str {
    if mode == 0 && base > 0. {
        // Automatic estimates already require an integral ratio. Label the
        // inferred multiplier without claiming a particular vendor or API.
        return estimate_label((total / base).round() as i8);
    }
    estimate_label(mode)
}

#[test]
fn automatic_and_manual_estimates_show_the_multiplier() {
    assert_eq!(rate_label(0, 44., 22.), "≈FG ×2");
    assert_eq!(rate_label(0, 44., 0.), "≈FG");
    assert_eq!(rate_label(3, 44., 22.), "≈FG ×3");
    assert_eq!(estimate_label(0), "≈FG");
    for mode in 2..=6 {
        assert_eq!(estimate_label(mode), estimate_label(-mode));
        assert_eq!(estimate_label(mode), format!("≈FG ×{mode}"));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn burst_tail_preserves_peaks_and_catches_up_without_another_packet() {
        let mut view = FrameView::new();
        view.update(1, 0, &[5.], &[5.], true);
        let mut burst = [10.; 48];
        burst[47] = 30.;
        view.update(1, 500, &burst, &burst, false);
        assert_eq!(view.pending.iter().sum::<f64>(), 120.);
        assert_eq!(view.mean, Some(500. / 48.));
        view.update(1, 560, &burst, &[], false);
        assert_eq!(view.pending.iter().sum::<f64>(), 60.);
        view.update(1, 620, &burst, &[], false);
        assert!(view.pending.is_empty());
        assert!(view.bars.contains(&30.));
        let mut immediate = FrameView::new();
        immediate.update(1, 0, &[5.], &[5.], true);
        immediate.update(1, 500, &burst, &burst, true);
        assert_eq!(view.bars, immediate.bars);
        assert_eq!(view.offset, immediate.offset);
    }

    #[test]
    fn pending_frames_never_leak_into_another_target_or_time_scale() {
        let mut view = FrameView::new();
        view.update(1, 0, &[5.], &[5.], true);
        view.update(1, 500, &[5.], &[5.; 100], false);
        assert!(!view.pending.is_empty());
        let mut resized = view.clone();
        let mut layout = Config::default().layouts[0].clone();
        layout.graph_seconds = 6;
        resized.configure(&layout);
        resized.update(1, 700, &[5.], &[], false);
        assert!(resized.bars.iter().all(|v| *v == 0.));
        view.update(2, 510, &[8.], &[8.], true);
        assert!(view.pending.is_empty());
        assert!(!view.bars.contains(&5.));
        view.update_timed(2, 1000, &[8.], &[8.; 60], false, Some(520.));
        assert!(view.pending.is_empty());
        assert_eq!(view.waiting_ms, 500);
    }

    #[test]
    fn late_handoff_does_not_insert_transport_delay_into_the_graph() {
        let mut view = FrameView::new();
        view.update_timed(1, 100, &[10.], &[10.; 10], true, Some(20.));
        view.update_timed(1, 500, &[10.], &[10.; 10], true, Some(320.));
        assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 10);
        assert!(view.bars[COLUMNS - 10..].iter().all(|v| *v == 10.));
    }

    #[test]
    fn delayed_batch_does_not_clear_stale_warning_or_inflate_frame_times() {
        let mut view = FrameView::new();
        view.update_timed(1, 1000, &[8.], &[8.], true, Some(780.));
        assert_eq!(view.waiting_ms, 750);
        assert_eq!(view.mean, Some(8.));
        view.update(1, 1250, &[8.], &[], false);
        assert_eq!(view.waiting_ms, 1000);
        view.update_timed(1, 1300, &[8.], &[8.], false, Some(12.));
        assert_eq!(view.waiting_ms, 0);
        view.update(1, 1788, &[8.], &[], false);
        assert_eq!(view.waiting_ms, 500);
        view.update(2, 1800, &[8.], &[8.], true);
        assert_eq!(view.waiting_ms, 0);
    }

    #[test]
    fn graph_preserves_peaks_and_text_uses_a_slower_clock() {
        let mut view = FrameView::new();
        view.update(1, 100, &[5.; 20], &[5.; 20], true);
        assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 5);
        view.update(1, 200, &[10.; 10], &[10.; 10], false);
        assert_eq!(view.mean, Some(5.));
        assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 10);
        view.update(1, 400, &[10.; 50], &[40., 5.], false);
        assert_eq!(view.mean, Some(10.));
        assert!(view.bars.contains(&40.));
        view.update(1, 700, &[8.], &[8.], true);
        assert!(view.bars.contains(&40.));
        assert_eq!(view.mean, Some(8.));
        view.update(2, 710, &[], &[], true);
        assert_eq!(view.mean, None);
        assert!(view.bars.iter().all(|v| *v == 0.));
    }

    #[test]
    fn packet_wait_is_not_a_frame_and_speed_survives_reset() {
        let mut view = FrameView::new();
        let mut layout = Config::default().layouts[0].clone();
        layout.graph_seconds = 6;
        layout.readout_ms = 1500;
        view.configure(&layout);
        view.update(7, 0, &[5.; 40], &[5.; 40], true);
        assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 5);
        let bars = view.bars;
        view.update(7, 499, &[5.], &[], false);
        assert_eq!(view.waiting_ms, 0);
        view.update(7, 500, &[5.], &[], false);
        assert_eq!(view.waiting_ms, 500);
        assert_eq!(bars, view.bars);
        view.update(7, 1297, &[5.], &[], false);
        assert_eq!(view.waiting_ms, 1250);
        assert_eq!(bars, view.bars);
        view.update(7, 1300, &[10.], &[10.; 90], false);
        assert_eq!(view.waiting_ms, 0);
        assert_eq!(view.mean, Some(5.));
        view.update(7, 1501, &[10.], &[10.; 10], false);
        assert_eq!(view.mean, Some(10.));
        view.update(8, 2000, &[], &[], true);
        assert_eq!(view.waiting_ms, 0);
        assert_eq!(view.graph_seconds, 6);
        assert_eq!(view.mean, None);
    }
}
