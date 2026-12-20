use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub backend: String,
    /// Keymap preset: "auto" (follows backend), "ally", or "legion".
    pub preset: String,
    pub pointer: PointerConfig,
    pub scroll: ScrollConfig,
    pub triggers: TriggersConfig,
    pub led: LedConfig,
    pub actions: ActionsConfig,
    /// Optional per-button single-key overrides (e.g. a = "KEY_ENTER", extra_l2 = "KEY_LEFTSHIFT").
    pub buttons: BTreeMap<String, String>,
    /// Optional Ctrl-layer overrides when LT/Ctrl is held (e.g. x = "KEY_C").
    pub ctrl_buttons: BTreeMap<String, String>,
    /// Optional multi-key combo overrides (e.g. mode = ["KEY_LEFTMETA", "KEY_L"]).
    pub combos: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PointerConfig {
    /// Normalized radial deadzone in [0.0, 1.0] (Ally default: 4500/32768 ≈ 0.1373).
    pub deadzone: f64,
    /// Maximum cursor velocity in px/s at full stick deflection.
    pub max_speed: f64,
    /// Frame update rate in Hz.
    pub frame_hz: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ScrollConfig {
    /// Trigger activation threshold in [0.0, 1.0] (default ~0.20, matching >50/255).
    pub trigger_threshold: f64,
    /// Normalized stick vertical deadzone in [0.0, 1.0].
    pub deadzone: f64,
    /// Base scroll speed multiplier (notches/s at full deflection).
    pub speed: f64,
    /// Non-linear response exponent.
    pub exponent: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct TriggersConfig {
    /// "auto" (ally -> scroll, legion -> keys), "scroll", or "keys".
    pub mode: String,
    /// Key emitted when LT is held in "keys" mode (default: KEY_LEFTCTRL).
    pub lt: String,
    /// Key emitted when RT is held in "keys" mode (default: KEY_LEFTMETA).
    pub rt: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LedConfig {
    pub enabled: bool,
    /// Lower brightness bound (when screen is off / 0%).
    pub min_brightness: f64,
    /// Upper brightness bound (when screen is 100%).
    pub max_brightness: f64,
    /// Minimum seconds between consecutive LED writes.
    pub write_min_interval_secs: f64,
    /// Periodic repaint interval to suppress MCU firmware drift.
    pub repaint_interval_secs: f64,
    /// Battery sysfs device name (e.g. "BAT0" on Ally X / Legion Go, "BAT1" on Claw).
    pub battery_device: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ActionsConfig {
    /// Command invoked on X short tap (no chord) in Ally preset.
    pub overview_cmd: Vec<String>,
    /// Command invoked on Menu/Start press (without Mod) in Ally preset.
    pub menu_cmd: Vec<String>,
    /// Command invoked on Mod + Menu/Start press in Ally preset.
    pub menu_mod_cmd: Vec<String>,
    /// Command invoked on View/Select press when configured as OSK toggle (Legion preset).
    pub view_cmd: Vec<String>,
    /// Command invoked on left-bottom (Command Center) tap.
    pub left_side_cmd: Vec<String>,
    /// Command invoked on right-bottom (Armoury Crate / Legion R) tap.
    pub right_side_cmd: Vec<String>,
    /// Max tap duration in milliseconds for X short-tap Overview trigger.
    pub mod_tap_max_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backend: "auto".to_string(),
            preset: "auto".to_string(),
            pointer: PointerConfig::default(),
            scroll: ScrollConfig::default(),
            triggers: TriggersConfig::default(),
            led: LedConfig::default(),
            actions: ActionsConfig::default(),
            buttons: BTreeMap::new(),
            ctrl_buttons: BTreeMap::new(),
            combos: BTreeMap::new(),
        }
    }
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            deadzone: 4500.0 / 32768.0,
            max_speed: 1900.0,
            frame_hz: 120.0,
        }
    }
}

impl Default for ScrollConfig {
    fn default() -> Self {
        Self {
            trigger_threshold: 50.0 / 255.0,
            deadzone: 4500.0 / 32768.0,
            speed: 16.0,
            exponent: 1.5,
        }
    }
}

impl Default for TriggersConfig {
    fn default() -> Self {
        Self {
            mode: "auto".to_string(),
            lt: "KEY_LEFTCTRL".to_string(),
            rt: "KEY_LEFTMETA".to_string(),
        }
    }
}

impl Default for LedConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_brightness: 0.05,
            max_brightness: 0.75,
            write_min_interval_secs: 5.0,
            repaint_interval_secs: 15.0,
            battery_device: "BAT0".to_string(),
        }
    }
}

impl Default for ActionsConfig {
    fn default() -> Self {
        Self {
            overview_cmd: vec!["umbriel".into(), "msg".into(), "overview-toggle".into()],
            menu_cmd: vec![
                "umbriel".into(),
                "msg".into(),
                "window-cycle-primary-extent".into(),
            ],
            menu_mod_cmd: vec![
                "umbriel".into(),
                "msg".into(),
                "window-cycle-primary-extent-back".into(),
            ],
            view_cmd: vec!["toggle-osk".into(), "right".into()],
            left_side_cmd: vec!["toggle-osk".into(), "left".into()],
            right_side_cmd: vec!["toggle-osk".into(), "right".into()],
            mod_tap_max_ms: 250,
        }
    }
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self, String> {
        let Some(p) = path else {
            return Ok(Self::default());
        };
        if !p.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(p)
            .map_err(|e| format!("failed to read config {}: {e}", p.display()))?;
        toml::from_str(&raw).map_err(|e| format!("failed to parse config {}: {e}", p.display()))
    }

    pub fn effective_preset(&self, backend_name: &str) -> &'static str {
        match self.preset.as_str() {
            "legion" | "legion_go" => "legion",
            "ally" | "rog_ally_x" => "ally",
            _ => match backend_name {
                "legion_go" => "legion",
                _ => "ally",
            },
        }
    }

    pub fn triggers_as_keys(&self, backend_name: &str) -> bool {
        match self.triggers.mode.as_str() {
            "keys" => true,
            "scroll" => false,
            _ => self.effective_preset(backend_name) == "legion",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_matches_ally_semantics() {
        let cfg = Config::default();
        assert!((cfg.pointer.max_speed - 1900.0).abs() < 1e-6);
        assert!((cfg.pointer.deadzone - (4500.0 / 32768.0)).abs() < 1e-6);
        assert!((cfg.scroll.speed - 16.0).abs() < 1e-6);
        assert_eq!(cfg.actions.mod_tap_max_ms, 250);
        assert_eq!(cfg.effective_preset("rog_ally_x"), "ally");
        assert_eq!(cfg.effective_preset("legion_go"), "legion");
        assert!(!cfg.triggers_as_keys("rog_ally_x"));
        assert!(cfg.triggers_as_keys("legion_go"));
    }

    #[test]
    fn partial_toml_overrides_cleanly() {
        let parsed: Config = toml::from_str(
            r#"
            backend = "legion_go"
            [pointer]
            max_speed = 2100.0
            [buttons]
            a = "KEY_SPACE"
            [combos]
            mode = ["KEY_LEFTMETA", "KEY_L"]
            "#,
        )
        .unwrap();
        assert_eq!(parsed.backend, "legion_go");
        assert_eq!(parsed.buttons.get("a").map(String::as_str), Some("KEY_SPACE"));
        assert_eq!(
            parsed.combos.get("mode").cloned(),
            Some(vec!["KEY_LEFTMETA".to_string(), "KEY_L".to_string()])
        );
    }
}
