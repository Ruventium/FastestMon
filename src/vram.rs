//! Keep adapter residency, process counters and the Windows budget separate.
use crate::metrics::Snapshot;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct History(Option<(u32, String, u64, Instant)>);

impl History {
    pub fn observe(&mut self, s: &mut Snapshot, pid: u32, now: Instant) {
        s.eviction_delta = None;
        let (Some(key), Some(value)) = (s.adapter_key.as_ref(), s.game_memory.evicted_bytes) else {
            self.0 = None;
            return;
        };
        if pid == 0 {
            self.0 = None;
            return;
        }
        // A gap or a reset starts a new baseline. Never attribute old evictions
        // to the first sample after resume, or to a different game or adapter.
        if let Some((last_pid, last_key, old, at)) = &self.0
            && *last_pid == pid
            && last_key == key
            && now.saturating_duration_since(*at) <= Duration::from_secs(2)
        {
            s.eviction_delta = value.checked_sub(*old);
        }
        match &mut self.0 {
            Some((old_pid, old_key, old_value, at)) if old_key == key => {
                *old_pid = pid;
                *old_value = value;
                *at = now;
            }
            _ => self.0 = Some((pid, key.clone(), value, now)),
        }
    }
}

impl Snapshot {
    pub fn free_vram(&self) -> Option<u64> {
        self.capacity.filter(|&c| c > 0)?.checked_sub(self.video?)
    }

    pub fn over_budget(&self) -> bool {
        self.game_memory
            .local_bytes
            .zip(self.game_memory.budget_bytes)
            .is_some_and(|(used, budget)| budget > 0 && used > budget)
    }

    // The legacy eviction counter is advisory. Normal resource turnover
    // can increment it even when plenty of memory is available.
    pub fn budget_pressure(&self) -> bool {
        self.eviction_delta.is_some_and(|n| n > 0)
            && self
                .game_memory
                .local_bytes
                .zip(self.game_memory.budget_bytes)
                .is_some_and(|(used, budget)| {
                    budget > 0 && u128::from(used) * 100 >= u128::from(budget) * 95
                })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Opt-in local comparison. The report contains no process names, paths or PIDs.
    #[test]
    #[ignore = "requires a live Windows GPU process"]
    fn compare_live_memory_sources() {
        let pid = std::env::var("FASTESTMON_TEST_GPU_PID")
            .expect("set FASTESTMON_TEST_GPU_PID")
            .parse::<u32>()
            .unwrap();
        let mut sampler = crate::metrics::Sampler::new().unwrap();
        let mut compared = 0;
        let mut history = History::default();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(1000));
            let mut s = sampler.sample_with("", true, false).unwrap();
            let Some(key) = s.adapter_key.as_deref() else {
                continue;
            };
            let Some(dedicated) = s
                .gpu_rows
                .iter()
                .find(|row| row.pid == pid)
                .and_then(|r| r.bytes)
            else {
                continue;
            };
            let Some(g) = crate::wddm::process_memory(key, pid) else {
                continue;
            };
            s.game_memory = g;
            history.observe(&mut s, pid, Instant::now());
            if let Some(local) = g.local_bytes {
                println!(
                    "gpu={} used={:?} free={:?} pdh={} local={} budget={:?} nonlocal={:?} eviction_delta={:?}",
                    s.gpu,
                    s.video,
                    s.free_vram(),
                    dedicated,
                    local,
                    g.budget_bytes,
                    g.nonlocal_bytes,
                    s.eviction_delta
                );
                compared += 1;
            }
        }
        assert!(compared >= 2, "missing paired samples");
    }

    #[test]
    fn consecutive_evictions_only() {
        let mut h = History::default();
        let start = Instant::now();
        let mut s = Snapshot::default();
        for (t, pid, key, value, want) in [
            (0, 1, "a", Some(600), None),
            (1, 1, "a", Some(660), Some(60)),
            (2, 1, "a", Some(660), Some(0)),
            (3, 2, "a", Some(700), None),
            (4, 2, "b", Some(800), None),
            (5, 2, "b", Some(10), None),
            (8, 2, "b", Some(50), None),
            (9, 2, "b", None, None),
            (10, 2, "b", Some(90), None),
            (11, 0, "b", Some(100), None),
        ] {
            s.adapter_key = Some(key.into());
            s.game_memory.evicted_bytes = value;
            h.observe(&mut s, pid, start + Duration::from_secs(t));
            assert_eq!(s.eviction_delta, want);
        }
    }

    #[test]
    fn shared_memory_is_not_subtracted_from_dedicated_capacity() {
        let mut s = Snapshot {
            capacity: Some(1200),
            video: Some(1100),
            gpu_shared: Some(700),
            ..Default::default()
        };
        assert_eq!(s.free_vram(), Some(100));
        s.video = Some(1300);
        assert_eq!(s.free_vram(), None);
        s.video = None;
        assert_eq!(s.free_vram(), None);
    }
}
