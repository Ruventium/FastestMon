//! Sustained hardware health alert detection without synthetic sensor values.
use crate::{config::AlertConfig, locale::tr, metrics::Snapshot};
use std::time::{Duration, Instant};

const COUNT: usize = 9;
const CONFIRM: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    GpuOverheat = 0,
    CpuOverheat = 1,
    GpuThrottle = 2,
    CpuThrottle = 3,
    VramPressure = 4,
    RamPressure = 5,
    BatteryLow = 6,
    BatteryCritical = 7,
    BatteryDrainOnAc = 8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub critical: bool,
}

struct Check {
    kind: Kind,
    triggered: bool,
    cleared: bool,
    critical: bool,
}

#[derive(Default)]
pub struct Monitor {
    streaks: [u8; COUNT],
    last_sent: [Option<Instant>; COUNT],
    active: [bool; COUNT],
}

impl Monitor {
    pub fn reset(&mut self) {
        self.streaks = [0; COUNT];
        self.last_sent = [None; COUNT];
        self.active = [false; COUNT];
    }

    fn evaluate(
        &mut self,
        check: Check,
        cooldown: Duration,
        now: Instant,
        message: impl FnOnce() -> (String, String),
    ) -> Option<Alert> {
        let idx = check.kind as usize;
        if check.cleared && !check.triggered {
            self.streaks[idx] = 0;
            self.active[idx] = false;
            return None;
        }
        if !check.triggered {
            if !self.active[idx] {
                self.streaks[idx] = 0;
            }
            return None;
        }
        self.streaks[idx] = self.streaks[idx].saturating_add(1);
        if self.streaks[idx] < CONFIRM {
            return None;
        }
        let ready =
            self.last_sent[idx].is_none_or(|prev| now.saturating_duration_since(prev) >= cooldown);
        if !ready {
            return None;
        }
        self.last_sent[idx] = Some(now);
        self.active[idx] = true;
        let (title, body) = message();
        Some(Alert {
            kind: check.kind,
            title,
            body,
            critical: check.critical,
        })
    }

    pub fn observe(&mut self, cfg: &AlertConfig, s: &Snapshot, now: Instant) -> Vec<Alert> {
        if !cfg.enabled {
            self.streaks = [0; COUNT];
            self.active = [false; COUNT];
            return Vec::new();
        }
        let cooldown = Duration::from_secs(u64::from(cfg.repeat_min) * 60);
        let mut out = Vec::new();

        let gpu_temp = cfg.overheat.then_some(s.sensors.core_c).flatten();
        let gpu_limit = f64::from(cfg.gpu_temp_c);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::GpuOverheat,
                triggered: gpu_temp.is_some_and(|t| t >= gpu_limit),
                cleared: !cfg.overheat || gpu_temp.is_some_and(|t| t < gpu_limit - 5.),
                critical: gpu_temp.is_some_and(|t| t >= gpu_limit + 10.),
            },
            cooldown,
            now,
            || {
                let t = gpu_temp.unwrap_or_default();
                (
                    tr("FastestMon · GPU temperature", "FastestMon · Нагрев GPU").into(),
                    crate::local_format!(
                        "GPU reached {t:.0} °C (limit {} °C)",
                        "Температура GPU достигла {t:.0} °C (порог {} °C)",
                        cfg.gpu_temp_c
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        let cpu_temp = cfg.overheat.then_some(s.package.celsius).flatten();
        let cpu_limit = f64::from(cfg.cpu_temp_c);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::CpuOverheat,
                triggered: cpu_temp.is_some_and(|t| t >= cpu_limit),
                cleared: !cfg.overheat || cpu_temp.is_some_and(|t| t < cpu_limit - 5.),
                critical: cpu_temp.is_some_and(|t| t >= cpu_limit + 5.),
            },
            cooldown,
            now,
            || {
                let t = cpu_temp.unwrap_or_default();
                (
                    tr("FastestMon · CPU temperature", "FastestMon · Нагрев CPU").into(),
                    crate::local_format!(
                        "CPU reached {t:.0} °C (limit {} °C)",
                        "Температура CPU достигла {t:.0} °C (порог {} °C)",
                        cfg.cpu_temp_c
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        // Ignore routine GPU power cap ("PWR"); report thermal or hardware faults.
        let gpu_throt = s.sensors.throttle;
        let gpu_fault = cfg.throttling && (gpu_throt.contains("THM") || gpu_throt.contains("HW"));
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::GpuThrottle,
                triggered: gpu_fault,
                cleared: !cfg.throttling || !gpu_fault,
                critical: false,
            },
            cooldown,
            now,
            || {
                (
                    tr("FastestMon · GPU throttling", "FastestMon · Троттлинг GPU").into(),
                    crate::local_format!(
                        "GPU clock limited ({gpu_throt})",
                        "Снижение частот GPU ({gpu_throt})"
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        let cpu_throt = cfg.throttling && s.package.throttling == Some(true);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::CpuThrottle,
                triggered: cpu_throt,
                cleared: !cfg.throttling || s.package.throttling == Some(false),
                critical: false,
            },
            cooldown,
            now,
            || {
                (
                    tr("FastestMon · CPU throttling", "FastestMon · Троттлинг CPU").into(),
                    tr(
                        "CPU package thermal throttling is active (THROT)",
                        "Активен тепловой троттлинг CPU (THROT)",
                    )
                    .into(),
                )
            },
        ) {
            out.push(alert);
        }

        let vram_pct = s
            .video
            .zip(s.capacity)
            .filter(|&(_, cap)| cap > 0)
            .map(|(used, cap)| used as f64 * 100. / cap as f64);
        let over_budget = s.over_budget();
        let pressure = s.budget_pressure();
        let mem_limit = f64::from(cfg.memory_pct);
        let vram_hit =
            cfg.memory && (vram_pct.is_some_and(|p| p >= mem_limit) || over_budget || pressure);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::VramPressure,
                triggered: vram_hit,
                cleared: !cfg.memory
                    || (!over_budget && !pressure && vram_pct.is_none_or(|p| p < mem_limit - 5.)),
                critical: over_budget || vram_pct.is_some_and(|p| p >= 98.),
            },
            cooldown,
            now,
            || {
                let body = if over_budget {
                    tr(
                        "Game video memory exceeds Windows VRAM budget",
                        "Память игры превышает выделенный бюджет VRAM",
                    )
                    .into()
                } else if pressure {
                    tr(
                        "App budget at 95% or higher with rising evictions",
                        "Занято от 95% бюджета игры, растёт счётчик вытеснений",
                    )
                    .into()
                } else {
                    crate::local_format!(
                        "VRAM usage at {:.0}% (limit {}%)",
                        "Занято {:.0}% VRAM (порог {}%)",
                        vram_pct.unwrap_or_default(),
                        cfg.memory_pct
                    )
                };
                (
                    tr("FastestMon · Low VRAM", "FastestMon · Мало VRAM").into(),
                    body,
                )
            },
        ) {
            out.push(alert);
        }

        let ram_pct = if s.total > 0 {
            Some(s.used as f64 * 100. / s.total as f64)
        } else {
            None
        };
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::RamPressure,
                triggered: cfg.memory && ram_pct.is_some_and(|p| p >= mem_limit),
                cleared: !cfg.memory || ram_pct.is_none_or(|p| p < mem_limit - 5.),
                critical: ram_pct.is_some_and(|p| p >= 98.),
            },
            cooldown,
            now,
            || {
                (
                    tr("FastestMon · Low RAM", "FastestMon · Мало ОЗУ").into(),
                    crate::local_format!(
                        "System RAM usage at {:.0}% (limit {}%)",
                        "Занято {:.0}% ОЗУ (порог {}%)",
                        ram_pct.unwrap_or_default(),
                        cfg.memory_pct
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        let bat = cfg.battery.then_some(s.battery_state).flatten();
        let bat_pct = bat.and_then(|b| b.pct);
        let on_ac = bat.is_some_and(|b| b.on_ac);
        let bat_crit = bat.is_some_and(|b| !b.on_ac) && bat_pct.is_some_and(|p| p <= 7);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::BatteryCritical,
                triggered: bat_crit,
                cleared: !cfg.battery || bat.is_none() || on_ac || bat_pct.is_some_and(|p| p >= 10),
                critical: true,
            },
            cooldown,
            now,
            || {
                (
                    tr(
                        "FastestMon · Critical battery",
                        "FastestMon · Критический заряд",
                    )
                    .into(),
                    crate::local_format!(
                        "Battery critically low: {}%",
                        "Критический заряд батареи: {}%",
                        bat_pct.unwrap_or_default()
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        let bat_low =
            bat.is_some_and(|b| !b.on_ac) && bat_pct.is_some_and(|p| p > 7 && p <= cfg.battery_pct);
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::BatteryLow,
                triggered: bat_low,
                cleared: !cfg.battery
                    || bat.is_none()
                    || on_ac
                    || bat_pct.is_some_and(|p| p >= cfg.battery_pct.saturating_add(3)),
                critical: false,
            },
            cooldown,
            now,
            || {
                (
                    tr("FastestMon · Low battery", "FastestMon · Низкий заряд").into(),
                    crate::local_format!(
                        "Battery at {}% (limit {}%)",
                        "Заряд батареи {}% (порог {}%)",
                        bat_pct.unwrap_or_default(),
                        cfg.battery_pct
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        let ac_drain_w = bat
            .filter(|b| b.on_ac)
            .and_then(|b| b.discharge_w)
            .filter(|w| w.is_finite());
        if let Some(alert) = self.evaluate(
            Check {
                kind: Kind::BatteryDrainOnAc,
                triggered: ac_drain_w.is_some_and(|w| w > 1.0),
                cleared: !cfg.battery
                    || bat.is_none()
                    || !on_ac
                    || ac_drain_w.is_none_or(|w| w <= 0.3),
                critical: false,
            },
            cooldown,
            now,
            || {
                (
                    tr(
                        "FastestMon · Battery draining on AC",
                        "FastestMon · Разряд от сети",
                    )
                    .into(),
                    crate::local_format!(
                        "Battery discharging at {:.1} W while plugged in",
                        "Батарея разряжается ({:.1} Вт) при подключённом питании",
                        ac_drain_w.unwrap_or_default()
                    ),
                )
            },
        ) {
            out.push(alert);
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::BatteryReading;

    #[test]
    fn requires_sustained_samples_and_respects_cooldown() {
        let mut monitor = Monitor::default();
        let cfg = AlertConfig::default();
        let mut snap = Snapshot::default();
        snap.sensors.core_c = Some(88.);
        let t0 = Instant::now();

        assert!(monitor.observe(&cfg, &snap, t0).is_empty());
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(1))
                .is_empty()
        );
        let third = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(2));
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].kind, Kind::GpuOverheat);
        assert!(!third[0].critical);

        // Cooldown prevents repeat at +60s, allows again after repeat_min (15m).
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(60))
                .is_empty()
        );
        let repeated = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(15 * 60 + 2));
        assert_eq!(repeated.len(), 1);

        // Cool below hysteresis resets the streak; after cooldown, 3 fresh samples fire again.
        snap.sensors.core_c = Some(78.);
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(15 * 60 + 5))
                .is_empty()
        );
        snap.sensors.core_c = Some(97.);
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(31 * 60 + 10))
                .is_empty()
        );
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(31 * 60 + 11))
                .is_empty()
        );
        let crit = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(31 * 60 + 12));
        assert_eq!(crit.len(), 1);
        assert!(crit[0].critical);
    }

    #[test]
    fn gpu_pwr_throttle_is_ignored_while_thm_hw_and_cpu_fire() {
        let mut monitor = Monitor::default();
        let cfg = AlertConfig::default();
        let mut snap = Snapshot::default();
        snap.sensors.throttle = "PWR";
        let t0 = Instant::now();
        for i in 0..4 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(i))
                    .is_empty()
            );
        }

        snap.sensors.throttle = "THM+PWR";
        snap.package.throttling = Some(true);
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(10))
                .is_empty()
        );
        assert!(
            monitor
                .observe(&cfg, &snap, t0 + Duration::from_secs(11))
                .is_empty()
        );
        let alerts = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(12));
        let kinds: Vec<_> = alerts.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, vec![Kind::GpuThrottle, Kind::CpuThrottle]);
    }

    #[test]
    fn memory_pressure_covers_vram_budget_and_ram() {
        let mut monitor = Monitor::default();
        let cfg = AlertConfig::default();
        let mut snap = Snapshot {
            capacity: Some(1000),
            video: Some(960),
            total: 1000,
            used: 955,
            ..Default::default()
        };
        let t0 = Instant::now();
        for i in 0..2 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(i))
                    .is_empty()
            );
        }
        let alerts = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(2));
        assert_eq!(
            alerts.iter().map(|a| a.kind).collect::<Vec<_>>(),
            vec![Kind::VramPressure, Kind::RamPressure]
        );

        monitor.reset();
        snap.video = Some(700);
        snap.used = 500;
        snap.game_memory.local_bytes = Some(900);
        snap.game_memory.budget_bytes = Some(800);
        for i in 0..2 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(20 + i))
                    .is_empty()
            );
        }
        let budget = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(22));
        assert_eq!(budget.len(), 1);
        assert_eq!(budget[0].kind, Kind::VramPressure);
        assert!(budget[0].critical);
    }

    #[test]
    fn eviction_pressure_needs_a_tight_budget_and_sustained_samples() {
        let mut s = Snapshot {
            eviction_delta: Some(1),
            ..Default::default()
        };
        let mut m = Monitor::default();
        let cfg = AlertConfig::default();
        let t = Instant::now();
        s.game_memory.local_bytes = Some(94);
        s.game_memory.budget_bytes = Some(100);
        assert!(!s.budget_pressure());
        s.game_memory.local_bytes = Some(95);
        s.eviction_delta = None;
        assert!(!s.budget_pressure());
        s.eviction_delta = Some(1);
        for i in 0..3 {
            let alerts = m.observe(&cfg, &s, t + Duration::from_secs(i));
            assert_eq!(alerts.len(), usize::from(i == 2));
        }
    }

    #[test]
    fn battery_and_missing_sensors_behave_safely() {
        let mut monitor = Monitor::default();
        let cfg = AlertConfig::default();
        let mut snap = Snapshot::default();
        let t0 = Instant::now();
        for i in 0..5 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(i))
                    .is_empty()
            );
        }

        snap.battery_state = Some(BatteryReading {
            pct: Some(18),
            discharge_w: Some(15.0),
            on_ac: false,
            ..Default::default()
        });
        for i in 0..2 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(10 + i))
                    .is_empty()
            );
        }
        let low = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(12));
        assert_eq!(
            low.iter().map(|a| a.kind).collect::<Vec<_>>(),
            vec![Kind::BatteryLow]
        );

        snap.battery_state = Some(BatteryReading {
            pct: Some(6),
            discharge_w: Some(12.0),
            on_ac: false,
            ..Default::default()
        });
        for i in 0..2 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(20 + i))
                    .is_empty()
            );
        }
        let crit = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(22));
        assert_eq!(
            crit.iter().map(|a| a.kind).collect::<Vec<_>>(),
            vec![Kind::BatteryCritical]
        );
        assert!(crit[0].critical);

        snap.battery_state = Some(BatteryReading {
            pct: Some(70),
            discharge_w: Some(5.4),
            on_ac: true,
            ..Default::default()
        });
        for i in 0..2 {
            assert!(
                monitor
                    .observe(&cfg, &snap, t0 + Duration::from_secs(30 + i))
                    .is_empty()
            );
        }
        let drain = monitor.observe(&cfg, &snap, t0 + Duration::from_secs(32));
        assert_eq!(
            drain.iter().map(|a| a.kind).collect::<Vec<_>>(),
            vec![Kind::BatteryDrainOnAc]
        );
    }
}
