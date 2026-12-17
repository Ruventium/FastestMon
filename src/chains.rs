//! Pick one presenting swap chain per process. Both backup transports
//! use event timestamps so delivery in bursts cannot bias the choice.
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub struct Selector {
    active: Option<u64>,
    recent: HashMap<u64, VecDeque<u64>>,
    latest: u64,
}
impl Selector {
    // Some(0) starts a new sequence. No interval can span two chains.
    // Keep the incumbent on near ties to avoid oscillating between windows.
    pub fn observe(&mut self, chain: u64, stamp: u64, frequency: f64) -> Option<u64> {
        if chain == 0
            || stamp == 0
            || stamp < self.latest
            || frequency <= 0.
            || !frequency.is_finite()
        {
            return None;
        }
        self.latest = stamp;
        let cutoff = stamp.saturating_sub((frequency * 0.25) as u64);
        // Bound the work even if a producer reports invalid chain IDs.
        if self.recent.len() >= 128 && !self.recent.contains_key(&chain) {
            self.recent
                .retain(|_, q| q.back().is_some_and(|&t| t >= cutoff));
            if self.recent.len() >= 128 {
                return None;
            }
        }
        let count = |q: &mut VecDeque<u64>| {
            while q.front().is_some_and(|&t| t < cutoff) {
                q.pop_front();
            }
            q.len()
        };
        let q = self.recent.entry(chain).or_default();
        if q.back() == Some(&stamp) {
            return None;
        }
        let previous = q.back().copied().unwrap_or(0);
        // Only the count in the current window matters. Keep the newest
        // timestamp across long pauses to show real slow frames.
        if q.len() >= 4096 {
            q.pop_front();
        }
        q.push_back(stamp);
        let seen = count(q);
        if let Some(active) = self.active {
            if active == chain {
                return Some(previous);
            }
            let incumbent = self.recent.get_mut(&active).map(count).unwrap_or_default();
            if incumbent > 0 && seen <= incumbent + incumbent.div_ceil(5) {
                return None;
            }
        }
        self.active = Some(chain);
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frequent_chain_wins_even_when_a_secondary_window_presented_first() {
        let mut s = Selector::default();
        assert_eq!(s.observe(2, 1, 1000.), Some(0));
        for i in 1..=100 {
            let t = i * 5;
            if i % 4 == 0 {
                assert_eq!(s.observe(2, t - 1, 1000.), None);
            }
            if i >= 4 {
                assert_eq!(s.observe(1, t, 1000.), Some(t - 5));
            } else {
                s.observe(1, t, 1000.);
            }
        }
        assert_eq!(s.observe(1, 500, 1000.), None);
        assert_eq!(s.observe(2, 480, 1000.), None);
        assert_eq!(s.observe(2, 900, 1000.), Some(0));
        assert_eq!(s.observe(2, 920, 1000.), Some(900));
    }
    #[test]
    fn simultaneous_equal_rate_windows_do_not_double_fps() {
        let mut s = Selector::default();
        for i in 1..=300 {
            assert!(s.observe(1, i * 8, 1000.).is_some());
            assert_eq!(s.observe(2, i * 8, 1000.), None);
        }
    }
}
