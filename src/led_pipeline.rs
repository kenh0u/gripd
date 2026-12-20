use crate::config::LedConfig;
use std::fs;
use std::path::Path;
use std::time::Instant;

pub type Rgb = (u8, u8, u8);

pub struct LedPipeline {
    pub config: LedConfig,
    battery_band: Option<usize>,
    power_band: Option<usize>,
    smoothed_power_watts: Option<f64>,
    screen_cache: Option<(Instant, f64)>,
    last_applied: Option<(Rgb, Rgb)>,
    last_write: Option<Instant>,
}

impl LedPipeline {
    pub fn new(config: LedConfig) -> Self {
        Self {
            config,
            battery_band: None,
            power_band: None,
            smoothed_power_watts: None,
            screen_cache: None,
            last_applied: None,
            last_write: None,
        }
    }

    pub fn update_config(&mut self, config: LedConfig) {
        self.config = config;
        self.force_repaint();
    }

    /// Forget cached paint state so the next evaluation writes unconditionally
    /// (used after resume or hidraw reopen).
    pub fn force_repaint(&mut self) {
        self.last_applied = None;
        self.last_write = None;
    }

    /// 5-tier eye-calibrated battery color with 2% hysteresis at band edges.
    pub fn battery_to_rgb(&mut self, pct: f64) -> Rgb {
        let p = pct.clamp(0.0, 100.0);
        let mut band = if p >= 80.0 {
            4
        } else if p >= 60.0 {
            3
        } else if p >= 40.0 {
            2
        } else if p >= 20.0 {
            1
        } else {
            0
        };
        if let Some(prev) = self.battery_band {
            if band != prev {
                let edges = [20.0, 40.0, 60.0, 80.0];
                let decisive = if band > prev {
                    p >= edges[band - 1] + 2.0
                } else {
                    p < edges[band] - 2.0
                };
                if !decisive {
                    band = prev;
                }
            }
        }
        self.battery_band = Some(band);
        const COLORS: [Rgb; 5] = [
            (255, 0, 0),   // <20%: pure red
            (255, 34, 0),  // >=20%: deep amber (G=34 avoids red collapse at 0% screen)
            (255, 140, 0), // >=40%: visual pure yellow
            (140, 255, 0), // >=60%: light green
            (0, 255, 0),   // >=80%: pure green
        ];
        COLORS[band]
    }

    /// Fast-attack (0.80) / smooth-decay (0.20) VU-meter smoothing for package power.
    pub fn smooth_power(&mut self, instant_watts: f64) -> f64 {
        let next = match self.smoothed_power_watts {
            None => instant_watts,
            Some(prev) => {
                let alpha = if instant_watts > prev { 0.80 } else { 0.20 };
                alpha * instant_watts + (1.0 - alpha) * prev
            }
        };
        self.smoothed_power_watts = Some(next);
        next
    }

    /// 6-band discrete power color with 1.0W hysteresis.
    pub fn power_to_rgb(&mut self, watts: f64) -> Rgb {
        let w = watts.clamp(2.0, 40.0);
        const HYST: f64 = 1.0;
        const EDGES: [f64; 5] = [8.0, 12.0, 16.0, 20.0, 24.0];
        let mut band = 0;
        for (i, &edge) in EDGES.iter().enumerate() {
            if w >= edge {
                band = i + 1;
            }
        }
        if let Some(prev) = self.power_band {
            if band > prev && w < EDGES[band - 1] + HYST {
                band = prev;
            } else if band < prev && w > EDGES[band] - HYST {
                band = prev;
            }
        }
        self.power_band = Some(band);
        const COLORS: [Rgb; 6] = [
            (0, 0, 255),   // <8W: pure blue
            (0, 120, 255), // 8-12W: sky blue
            (0, 255, 0),   // 12-16W: pure green
            (255, 140, 0), // 16-20W: visual pure yellow
            (255, 34, 0),  // 20-24W: deep amber
            (255, 0, 0),   // 24W+: pure red
        ];
        COLORS[band]
    }

    /// Luma-preserving brightness scaling: r+g+b sums to factor*255, hue ratios preserved,
    /// nonzero channels stay >= 1.
    pub fn apply_brightness(rgb: Rgb, factor: f64) -> Rgb {
        let (r, g, b) = rgb;
        let total = (r as u32) + (g as u32) + (b as u32);
        if total == 0 {
            return (0, 0, 0);
        }
        let k = (factor * 255.0) / (total as f64);
        let scale = |c: u8| -> u8 {
            if c == 0 {
                0
            } else {
                ((c as f64 * k).round() as i32).clamp(1, 255) as u8
            }
        };
        (scale(r), scale(g), scale(b))
    }

    pub fn screen_brightness_ratio(&mut self, now: Instant) -> f64 {
        if let Some((t, cached)) = self.screen_cache {
            if now.saturating_duration_since(t).as_secs_f64() < 5.0 {
                return cached;
            }
        }
        let raw = read_screen_brightness_raw();
        let lvl = (raw * 10.0).round().clamp(0.0, 10.0);
        let v = lvl / 10.0;
        self.screen_cache = Some((now, v));
        v
    }

    pub fn brightness_factor(&self, screen_ratio: f64) -> f64 {
        let step = (screen_ratio * 10.0).round() / 10.0;
        self.config.min_brightness
            + (self.config.max_brightness - self.config.min_brightness) * step
    }

    /// Evaluate whether an LED paint should happen right now, honoring rate-limiting
    /// (`write_min_interval_secs`) and drift-suppression repaint (`repaint_interval_secs`).
    pub fn next_paint(
        &mut self,
        now: Instant,
        battery_pct: f64,
        instant_watts: f64,
    ) -> Option<(Rgb, Rgb)> {
        if !self.config.enabled {
            return None;
        }
        let watts = self.smooth_power(instant_watts);
        let screen = self.screen_brightness_ratio(now);
        let factor = self.brightness_factor(screen);
        let left = Self::apply_brightness(self.battery_to_rgb(battery_pct), factor);
        let right = Self::apply_brightness(self.power_to_rgb(watts), factor);
        let target = (left, right);

        let elapsed = self
            .last_write
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(f64::INFINITY);
        let repaint = elapsed >= self.config.repaint_interval_secs;
        let changed = self.last_applied != Some(target);

        if !changed && !repaint {
            return None;
        }
        if changed && !repaint && elapsed < self.config.write_min_interval_secs {
            return None;
        }

        Some(target)
    }

    pub fn mark_written(&mut self, now: Instant, colors: (Rgb, Rgb)) {
        self.last_write = Some(now);
        self.last_applied = Some(colors);
    }
}

pub fn read_battery_pct(device: &str) -> f64 {
    for candidate in [device, "BATT", "BAT0", "BAT1"] {
        let path = format!("/sys/class/power_supply/{candidate}/capacity");
        if let Some(pct) = fs::read_to_string(path)
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
        {
            return pct;
        }
    }
    100.0
}

pub fn read_amdgpu_power_watts() -> f64 {
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return 5.0;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if let Ok(name) = fs::read_to_string(dir.join("name")) {
            if name.trim() == "amdgpu" {
                let p = dir.join("power1_average");
                if let Ok(raw) = fs::read_to_string(p) {
                    if let Ok(uw) = raw.trim().parse::<f64>() {
                        let w = uw / 1_000_000.0;
                        if w > 0.0 {
                            return w;
                        }
                    }
                }
            }
        }
    }
    5.0
}

pub fn read_suspend_count() -> i64 {
    fs::read_to_string("/sys/power/suspend_stats/success")
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(-1)
}

fn read_screen_brightness_raw() -> f64 {
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains("-eDP-") {
                if let Ok(dpms) = fs::read_to_string(entry.path().join("dpms")) {
                    if !dpms.trim().eq_ignore_ascii_case("on") {
                        return 0.0;
                    }
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
        for entry in entries.flatten() {
            let dir = entry.path();
            if let Ok(bl_power) = fs::read_to_string(dir.join("bl_power")) {
                if bl_power.trim().parse::<i32>().unwrap_or(0) != 0 {
                    return 0.0;
                }
            }
            let cur = read_f64(&dir.join("actual_brightness"));
            let max = read_f64(&dir.join("max_brightness"));
            if let (Some(c), Some(m)) = (cur, max) {
                if m > 0.0 {
                    return (c / m).clamp(0.0, 1.0);
                }
            }
        }
    }
    1.0
}

fn read_f64(path: &Path) -> Option<f64> {
    fs::read_to_string(path).ok()?.trim().parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_hysteresis_prevents_edge_chatter() {
        let mut p = LedPipeline::new(LedConfig::default());
        assert_eq!(p.battery_to_rgb(80.0), (0, 255, 0));
        // 79% stays in >=80 tier (needs <78 to drop)
        assert_eq!(p.battery_to_rgb(79.0), (0, 255, 0));
        assert_eq!(p.battery_to_rgb(77.5), (140, 255, 0));
    }

    #[test]
    fn amber_does_not_collapse_to_red_at_min_brightness() {
        let scaled = LedPipeline::apply_brightness((255, 34, 0), 0.05);
        assert!(scaled.0 >= 1);
        assert!(scaled.1 >= 1, "green channel must stay >= 1, got {scaled:?}");
        assert_eq!(scaled.2, 0);
    }
}
