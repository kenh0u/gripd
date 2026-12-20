use crate::config::Config;
use crate::linux_input::{
    parse_keycode, BTN_LEFT, BTN_RIGHT, KEY_BACKSPACE, KEY_C, KEY_DELETE, KEY_DOWN, KEY_END,
    KEY_ENTER, KEY_ESC, KEY_HOME, KEY_L, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_PAGEDOWN, KEY_PAGEUP, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadButton {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    L3,
    R3,
    View,    // Top-left (Select)
    Menu,    // Top-right (Start)
    Mode,    // Legion L / Guide
    Share,   // Legion R / Share
    ExtraL1, // Legion Go Y1 (left back upper)
    ExtraL2, // Legion Go Y2 (left back lower)
    ExtraR1, // Legion Go M2 (right side)
    ExtraR2, // Legion Go Y3 (right back inner)
    ExtraR3, // Legion Go M3 (right back outer)
}

impl GamepadButton {
    pub fn config_name(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
            Self::X => "x",
            Self::Y => "y",
            Self::Lb => "lb",
            Self::Rb => "rb",
            Self::L3 => "l3",
            Self::R3 => "r3",
            Self::View => "view",
            Self::Menu => "menu",
            Self::Mode => "mode",
            Self::Share => "share",
            Self::ExtraL1 => "extra_l1",
            Self::ExtraL2 => "extra_l2",
            Self::ExtraR1 => "extra_r1",
            Self::ExtraR2 => "extra_r2",
            Self::ExtraR3 => "extra_r3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideEvent {
    LeftTap,        // Command Center (左下)
    RightTap,       // Armoury Crate (右下)
    RightHoldStart, // Armoury Crate hold -> Shift ON
    RightHoldEnd,   // Armoury Crate hold release -> Shift OFF
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackendEvent {
    Button(GamepadButton, bool),
    LeftStickX(f64),
    LeftStickY(f64),
    RightStickX(f64),
    RightStickY(f64),
    LeftTrigger(f64),
    RightTrigger(f64),
    DpadX(i32),
    DpadY(i32),
    Side(SideEvent),
    TouchpadMove(i32, i32),
    TouchpadClick(bool),
    TouchpadTap,
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputAction {
    Key(u16, bool),
    TapKey(u16),
    Combo(Vec<u16>),
    RelMove(i32, i32),
    RelWheel(i32),
    RunCommand(Vec<String>),
}

/// Official libinput TrackPoint 4-parameter logistic (Hill equation) transfer function.
/// Inputs `x`, `y` are normalized stick coordinates in `[-1.0, 1.0]`.
/// Returns `(vx, vy)` in px/s.
pub fn process_stick_2d(x: f64, y: f64, deadzone: f64, max_speed: f64) -> (f64, f64) {
    let mag = x.hypot(y);
    if mag < deadzone || deadzone >= 1.0 {
        return (0.0, 0.0);
    }
    let ratio = ((mag - deadzone) / (1.0 - deadzone)).min(1.0);
    let factor = 10.06254 + (0.3 - 10.06254) / (1.0 + (ratio / 0.9205459_f64).powf(1.15363));
    let norm = 5.4121217;
    let speed = (ratio * factor / norm) * max_speed;
    ((x / mag) * speed, (y / mag) * speed)
}

pub struct InputCore {
    pub config: Config,
    backend_name: String,
    lx: f64,
    ly: f64,
    rx: f64,
    ry: f64,
    lt_held: bool,
    rt_held: bool,
    hat_x: i32,
    hat_y: i32,
    mod_held: bool,
    mod_used_as_modifier: bool,
    mod_pressed_at: Option<Instant>,
    shift_held: bool,
    ctrl_held: bool,
    mod_suppressed_by_mcu: bool,
    mod_suppressed_deadline: Option<Instant>,
    cursor_accum_x: f64,
    cursor_accum_y: f64,
    scroll_accum_y: f64,
}

impl InputCore {
    pub fn new(config: Config, backend_name: &str) -> Self {
        Self {
            config,
            backend_name: backend_name.to_string(),
            lx: 0.0,
            ly: 0.0,
            rx: 0.0,
            ry: 0.0,
            lt_held: false,
            rt_held: false,
            hat_x: 0,
            hat_y: 0,
            mod_held: false,
            mod_used_as_modifier: false,
            mod_pressed_at: None,
            shift_held: false,
            ctrl_held: false,
            mod_suppressed_by_mcu: false,
            mod_suppressed_deadline: None,
            cursor_accum_x: 0.0,
            cursor_accum_y: 0.0,
            scroll_accum_y: 0.0,
        }
    }

    pub fn update_config(&mut self, config: Config) {
        self.config = config;
    }

    fn is_legion_preset(&self) -> bool {
        self.config.effective_preset(&self.backend_name) == "legion"
    }

    fn triggers_as_keys(&self) -> bool {
        self.config.triggers_as_keys(&self.backend_name)
    }

    pub fn handle_event(&mut self, ev: BackendEvent, now: Instant, out: &mut Vec<OutputAction>) {
        match ev {
            BackendEvent::LeftStickX(v) => self.lx = v,
            BackendEvent::LeftStickY(v) => self.ly = v,
            BackendEvent::RightStickX(v) => self.rx = v,
            BackendEvent::RightStickY(v) => self.ry = v,
            BackendEvent::LeftTrigger(v) => {
                let held = v > self.config.scroll.trigger_threshold;
                if held != self.lt_held {
                    self.lt_held = held;
                    if self.triggers_as_keys() {
                        if let Some(code) = parse_keycode(&self.config.triggers.lt) {
                            if code == KEY_LEFTCTRL {
                                self.ctrl_held = held;
                            } else if code == KEY_LEFTMETA {
                                self.mod_held = held;
                            }
                            out.push(OutputAction::Key(code, held));
                        }
                    }
                }
            }
            BackendEvent::RightTrigger(v) => {
                let held = v > self.config.scroll.trigger_threshold;
                if held != self.rt_held {
                    self.rt_held = held;
                    if self.triggers_as_keys() {
                        if let Some(code) = parse_keycode(&self.config.triggers.rt) {
                            if code == KEY_LEFTMETA {
                                self.mod_held = held;
                            } else if code == KEY_LEFTCTRL {
                                self.ctrl_held = held;
                            }
                            out.push(OutputAction::Key(code, held));
                        }
                    }
                }
            }
            BackendEvent::TouchpadMove(dx, dy) => {
                if dx != 0 || dy != 0 {
                    out.push(OutputAction::RelMove(dx, dy));
                }
            }
            BackendEvent::TouchpadClick(pressed) => {
                out.push(OutputAction::Key(BTN_LEFT, pressed));
            }
            BackendEvent::TouchpadTap => {
                out.push(OutputAction::TapKey(BTN_LEFT));
            }
            BackendEvent::DpadX(new_x) => {
                if self.mod_held && new_x != 0 {
                    self.mod_used_as_modifier = true;
                }
                if new_x < 0 {
                    out.push(OutputAction::Key(KEY_LEFT, true));
                } else if new_x > 0 {
                    out.push(OutputAction::Key(KEY_RIGHT, true));
                } else {
                    if self.hat_x < 0 {
                        out.push(OutputAction::Key(KEY_LEFT, false));
                    } else if self.hat_x > 0 {
                        out.push(OutputAction::Key(KEY_RIGHT, false));
                    }
                }
                self.hat_x = new_x;
            }
            BackendEvent::DpadY(new_y) => {
                if self.mod_held && new_y != 0 {
                    self.mod_used_as_modifier = true;
                }
                if new_y < 0 {
                    out.push(OutputAction::Key(KEY_UP, true));
                } else if new_y > 0 {
                    out.push(OutputAction::Key(KEY_DOWN, true));
                } else {
                    if self.hat_y < 0 {
                        out.push(OutputAction::Key(KEY_UP, false));
                    } else if self.hat_y > 0 {
                        out.push(OutputAction::Key(KEY_DOWN, false));
                    }
                }
                self.hat_y = new_y;
            }
            BackendEvent::Button(btn, pressed) => {
                self.handle_button(btn, pressed, now, out);
            }
            BackendEvent::Side(side) => match side {
                SideEvent::LeftTap => {
                    if !self.config.actions.left_side_cmd.is_empty() {
                        out.push(OutputAction::RunCommand(
                            self.config.actions.left_side_cmd.clone(),
                        ));
                    }
                }
                SideEvent::RightTap => {
                    if !self.config.actions.right_side_cmd.is_empty() {
                        out.push(OutputAction::RunCommand(
                            self.config.actions.right_side_cmd.clone(),
                        ));
                    }
                }
                SideEvent::RightHoldStart => {
                    self.shift_held = true;
                    if self.mod_held {
                        self.mod_suppressed_by_mcu = true;
                    }
                    out.push(OutputAction::Key(KEY_LEFTSHIFT, true));
                }
                SideEvent::RightHoldEnd => {
                    self.shift_held = false;
                    out.push(OutputAction::Key(KEY_LEFTSHIFT, false));
                    if self.mod_suppressed_by_mcu {
                        self.mod_suppressed_deadline = Some(now + Duration::from_millis(100));
                    }
                }
            },
            BackendEvent::Disconnected => {
                self.release_all_modifiers(out);
            }
        }
    }

    fn handle_button(
        &mut self,
        btn: GamepadButton,
        pressed: bool,
        now: Instant,
        out: &mut Vec<OutputAction>,
    ) {
        let bname = btn.config_name();

        // 1. User TOML overrides: ctrl_buttons -> combos -> buttons
        if self.ctrl_held {
            if let Some(kname) = self.config.ctrl_buttons.get(bname) {
                if let Some(code) = parse_keycode(kname) {
                    out.push(OutputAction::Key(code, pressed));
                    return;
                }
            }
        }
        if let Some(combo_names) = self.config.combos.get(bname) {
            if pressed {
                let codes: Vec<u16> = combo_names
                    .iter()
                    .filter_map(|s| parse_keycode(s))
                    .collect();
                if !codes.is_empty() {
                    out.push(OutputAction::Combo(codes));
                }
            }
            return;
        }
        if let Some(kname) = self.config.buttons.get(bname) {
            if let Some(code) = parse_keycode(kname) {
                if code == KEY_LEFTSHIFT {
                    self.shift_held = pressed;
                }
                out.push(OutputAction::Key(code, pressed));
                return;
            }
        }

        // 2. Built-in presets ("legion" vs "ally")
        if self.is_legion_preset() {
            self.handle_button_legion(btn, pressed, out);
        } else {
            self.handle_button_ally(btn, pressed, now, out);
        }
    }

    fn handle_button_legion(
        &mut self,
        btn: GamepadButton,
        pressed: bool,
        out: &mut Vec<OutputAction>,
    ) {
        // Matches parallel-networks/nixos-legion/modules/gamepad-desktop.nix + wayflick View toggle
        match btn {
            GamepadButton::A => out.push(OutputAction::Key(KEY_ENTER, pressed)),
            GamepadButton::B => out.push(OutputAction::Key(KEY_BACKSPACE, pressed)),
            GamepadButton::X => {
                let code = if self.ctrl_held { KEY_C } else { KEY_ESC };
                out.push(OutputAction::Key(code, pressed));
            }
            GamepadButton::Y => out.push(OutputAction::Key(KEY_SPACE, pressed)),
            GamepadButton::Lb => out.push(OutputAction::Key(KEY_TAB, pressed)),
            GamepadButton::Rb => out.push(OutputAction::Key(KEY_DELETE, pressed)),
            GamepadButton::L3 => out.push(OutputAction::Key(KEY_HOME, pressed)),
            GamepadButton::R3 => out.push(OutputAction::Key(KEY_END, pressed)),
            GamepadButton::ExtraL2 => {
                // Y2 (left back lower) = Shift
                self.shift_held = pressed;
                out.push(OutputAction::Key(KEY_LEFTSHIFT, pressed));
            }
            GamepadButton::ExtraR3 => out.push(OutputAction::Key(KEY_PAGEUP, pressed)), // M3
            GamepadButton::ExtraR2 => out.push(OutputAction::Key(KEY_PAGEDOWN, pressed)), // Y3
            GamepadButton::ExtraL1 => {
                // Y1 (left back upper) = Alt+Tab
                if pressed {
                    out.push(OutputAction::Combo(vec![KEY_LEFTALT, KEY_TAB]));
                }
            }
            GamepadButton::Mode => {
                // Legion L = Mod+L (Lock screen)
                if pressed {
                    out.push(OutputAction::Combo(vec![KEY_LEFTMETA, KEY_L]));
                }
            }
            GamepadButton::View => {
                // View = toggle OSK
                if pressed && !self.config.actions.view_cmd.is_empty() {
                    out.push(OutputAction::RunCommand(self.config.actions.view_cmd.clone()));
                }
            }
            GamepadButton::Menu => {
                if pressed && !self.config.actions.menu_cmd.is_empty() {
                    let cmd = if self.mod_held {
                        self.config.actions.menu_mod_cmd.clone()
                    } else {
                        self.config.actions.menu_cmd.clone()
                    };
                    if !cmd.is_empty() {
                        out.push(OutputAction::RunCommand(cmd));
                    }
                }
            }
            GamepadButton::Share => {
                if pressed && !self.config.actions.right_side_cmd.is_empty() {
                    out.push(OutputAction::RunCommand(
                        self.config.actions.right_side_cmd.clone(),
                    ));
                }
            }
            GamepadButton::ExtraR1 => {
                // M2 (right side) = Right click
                out.push(OutputAction::Key(BTN_RIGHT, pressed));
            }
        }
    }

    fn handle_button_ally(
        &mut self,
        btn: GamepadButton,
        pressed: bool,
        now: Instant,
        out: &mut Vec<OutputAction>,
    ) {
        if pressed && self.mod_held && !matches!(btn, GamepadButton::X | GamepadButton::B) {
            self.mod_used_as_modifier = true;
        }
        match btn {
            GamepadButton::Lb | GamepadButton::Rb => {
                out.push(OutputAction::Key(BTN_LEFT, pressed));
            }
            GamepadButton::L3 | GamepadButton::R3 => {
                out.push(OutputAction::Key(BTN_RIGHT, pressed));
            }
            GamepadButton::A => out.push(OutputAction::Key(KEY_ENTER, pressed)),
            GamepadButton::B => out.push(OutputAction::Key(KEY_ESC, pressed)),
            GamepadButton::View => out.push(OutputAction::Key(KEY_TAB, pressed)),
            GamepadButton::Menu => {
                if pressed {
                    let cmd = if self.mod_held {
                        self.config.actions.menu_mod_cmd.clone()
                    } else {
                        self.config.actions.menu_cmd.clone()
                    };
                    if !cmd.is_empty() {
                        out.push(OutputAction::RunCommand(cmd));
                    }
                }
            }
            GamepadButton::X => {
                if pressed {
                    self.mod_pressed_at = Some(now);
                    self.mod_used_as_modifier = false;
                    self.mod_held = true;
                    self.mod_suppressed_by_mcu = false;
                    self.mod_suppressed_deadline = None;
                    out.push(OutputAction::Key(KEY_LEFTMETA, true));
                } else if self.shift_held && self.mod_suppressed_by_mcu {
                    // Ignore spurious MCU release while Armoury Crate hold Shift is active.
                } else {
                    self.mod_held = false;
                    self.mod_suppressed_by_mcu = false;
                    self.mod_suppressed_deadline = None;
                    out.push(OutputAction::Key(KEY_LEFTMETA, false));
                    if let Some(t0) = self.mod_pressed_at.take() {
                        let max_dur = Duration::from_millis(self.config.actions.mod_tap_max_ms);
                        if !self.mod_used_as_modifier
                            && now.saturating_duration_since(t0) < max_dur
                            && !self.config.actions.overview_cmd.is_empty()
                        {
                            out.push(OutputAction::RunCommand(
                                self.config.actions.overview_cmd.clone(),
                            ));
                        }
                    }
                }
            }
            GamepadButton::Y => {
                self.shift_held = pressed;
                out.push(OutputAction::Key(KEY_LEFTSHIFT, pressed));
            }
            GamepadButton::Share | GamepadButton::Mode => {
                if pressed && !self.config.actions.right_side_cmd.is_empty() {
                    out.push(OutputAction::RunCommand(
                        self.config.actions.right_side_cmd.clone(),
                    ));
                }
            }
            GamepadButton::ExtraL1
            | GamepadButton::ExtraL2
            | GamepadButton::ExtraR1
            | GamepadButton::ExtraR2
            | GamepadButton::ExtraR3 => {}
        }
    }

    /// Advance 120Hz frame: checks MCU suppression deadline and emits pointer or scroll events.
    pub fn tick_frame(&mut self, dt_secs: f64, now: Instant, out: &mut Vec<OutputAction>) {
        if self.mod_suppressed_by_mcu {
            if let Some(deadline) = self.mod_suppressed_deadline {
                if now >= deadline {
                    self.mod_held = false;
                    self.mod_suppressed_by_mcu = false;
                    self.mod_suppressed_deadline = None;
                    out.push(OutputAction::Key(KEY_LEFTMETA, false));
                }
            }
        }

        let dt = dt_secs.clamp(0.0, 0.05);
        let scroll_mode = !self.triggers_as_keys() && (self.lt_held || self.rt_held);
        if scroll_mode {
            // Cursor-locked scroll mode: pointer movement is 100% frozen.
            self.cursor_accum_x = 0.0;
            self.cursor_accum_y = 0.0;
            let val_y = if self.ry.abs() > self.ly.abs() {
                self.ry
            } else {
                self.ly
            };
            let dz = self.config.scroll.deadzone;
            if val_y.abs() < dz || dz >= 1.0 {
                self.scroll_accum_y = 0.0;
            } else {
                // Push stick up (negative Y) -> positive wheel (scroll up)
                let sign = if val_y > 0.0 { -1.0 } else { 1.0 };
                let ratio = ((val_y.abs() - dz) / (1.0 - dz)).min(1.0);
                self.scroll_accum_y +=
                    sign * ratio.powf(self.config.scroll.exponent) * self.config.scroll.speed * dt;
                let steps = self.scroll_accum_y as i32;
                if steps != 0 {
                    self.scroll_accum_y -= steps as f64;
                    out.push(OutputAction::RelWheel(steps));
                }
            }
        } else {
            self.scroll_accum_y = 0.0;
            let dz = self.config.pointer.deadzone;
            let mag_r = self.rx.hypot(self.ry);
            let mag_l = self.lx.hypot(self.ly);
            let (vx, vy) = if mag_r >= dz && mag_r >= mag_l {
                process_stick_2d(self.rx, self.ry, dz, self.config.pointer.max_speed)
            } else if mag_l >= dz {
                process_stick_2d(self.lx, self.ly, dz, self.config.pointer.max_speed)
            } else {
                (0.0, 0.0)
            };

            if vx == 0.0 && vy == 0.0 {
                self.cursor_accum_x = 0.0;
                self.cursor_accum_y = 0.0;
            } else {
                self.cursor_accum_x += vx * dt;
                self.cursor_accum_y += vy * dt;
                let dx = self.cursor_accum_x as i32;
                let dy = self.cursor_accum_y as i32;
                self.cursor_accum_x -= dx as f64;
                self.cursor_accum_y -= dy as f64;
                if dx != 0 || dy != 0 {
                    out.push(OutputAction::RelMove(dx, dy));
                }
            }
        }
    }

    pub fn release_all_modifiers(&mut self, out: &mut Vec<OutputAction>) {
        self.lx = 0.0;
        self.ly = 0.0;
        self.rx = 0.0;
        self.ry = 0.0;
        self.lt_held = false;
        self.rt_held = false;
        self.cursor_accum_x = 0.0;
        self.cursor_accum_y = 0.0;
        self.scroll_accum_y = 0.0;
        if self.mod_held {
            self.mod_held = false;
            self.mod_suppressed_by_mcu = false;
            self.mod_suppressed_deadline = None;
            out.push(OutputAction::Key(KEY_LEFTMETA, false));
        }
        if self.shift_held {
            self.shift_held = false;
            out.push(OutputAction::Key(KEY_LEFTSHIFT, false));
        }
        if self.ctrl_held {
            self.ctrl_held = false;
            out.push(OutputAction::Key(KEY_LEFTCTRL, false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackpoint_transfer_function_bounds() {
        let dz = 4500.0 / 32768.0;
        assert_eq!(process_stick_2d(0.05, 0.05, dz, 1900.0), (0.0, 0.0));
        let (vx_full, vy_full) = process_stick_2d(1.0, 0.0, dz, 1900.0);
        assert!((vx_full - 1900.0).abs() < 15.0, "full speed={vx_full}");
        assert!(vy_full.abs() < 1e-6);
    }

    #[test]
    fn trigger_freezes_cursor_and_scrolls_on_ally() {
        let mut core = InputCore::new(Config::default(), "rog_ally_x");
        let now = Instant::now();
        let mut out = Vec::new();
        core.handle_event(BackendEvent::LeftTrigger(0.8), now, &mut out);
        core.handle_event(BackendEvent::RightStickX(0.9), now, &mut out);
        core.handle_event(BackendEvent::RightStickY(-1.0), now, &mut out);
        for _ in 0..15 {
            core.tick_frame(0.00833, now, &mut out);
        }
        assert!(out.iter().all(|a| !matches!(a, OutputAction::RelMove(_, _))));
        assert!(out.iter().any(|a| matches!(a, OutputAction::RelWheel(s) if *s > 0)));
    }

    #[test]
    fn x_short_tap_triggers_overview_but_chord_does_not() {
        let mut core = InputCore::new(Config::default(), "rog_ally_x");
        let t0 = Instant::now();
        let mut out = Vec::new();
        core.handle_event(BackendEvent::Button(GamepadButton::X, true), t0, &mut out);
        core.handle_event(
            BackendEvent::Button(GamepadButton::X, false),
            t0 + Duration::from_millis(80),
            &mut out,
        );
        assert!(out.iter().any(|a| matches!(a, OutputAction::RunCommand(_))));

        out.clear();
        core.handle_event(BackendEvent::Button(GamepadButton::X, true), t0, &mut out);
        core.handle_event(BackendEvent::DpadX(1), t0 + Duration::from_millis(20), &mut out);
        core.handle_event(BackendEvent::DpadX(0), t0 + Duration::from_millis(40), &mut out);
        core.handle_event(
            BackendEvent::Button(GamepadButton::X, false),
            t0 + Duration::from_millis(60),
            &mut out,
        );
        assert!(!out.iter().any(|a| matches!(a, OutputAction::RunCommand(_))));
    }

    #[test]
    fn legion_preset_lt_ctrl_c_and_back_buttons() {
        let mut core = InputCore::new(Config::default(), "legion_go");
        let now = Instant::now();
        let mut out = Vec::new();
        core.handle_event(BackendEvent::LeftTrigger(0.9), now, &mut out);
        assert_eq!(out, vec![OutputAction::Key(KEY_LEFTCTRL, true)]);
        out.clear();
        core.handle_event(BackendEvent::Button(GamepadButton::X, true), now, &mut out);
        assert_eq!(out, vec![OutputAction::Key(KEY_C, true)]);
        out.clear();
        core.handle_event(BackendEvent::Button(GamepadButton::ExtraL1, true), now, &mut out);
        assert_eq!(out, vec![OutputAction::Combo(vec![KEY_LEFTALT, KEY_TAB])]);
        out.clear();
        core.handle_event(BackendEvent::Button(GamepadButton::Mode, true), now, &mut out);
        assert_eq!(out, vec![OutputAction::Combo(vec![KEY_LEFTMETA, KEY_L])]);
    }
}
