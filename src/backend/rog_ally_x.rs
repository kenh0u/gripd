use crate::backend::{DeviceBackend, LedWriteResult};
use crate::input_core::{BackendEvent, GamepadButton, SideEvent};
use crate::led_pipeline::{read_amdgpu_power_watts, Rgb};
use crate::linux_input::{
    list_event_paths, list_hidraw_infos, normalize_stick_axis, normalize_trigger_axis,
    EvdevDevice, HidrawDevice, InputAbsInfo, ABS_HAT0X, ABS_HAT0Y, ABS_RX, ABS_RY, ABS_RZ, ABS_X,
    ABS_Y, ABS_Z, BTN_C, BTN_EAST, BTN_NORTH, BTN_SELECT, BTN_SOUTH, BTN_TL, BTN_TL2, BTN_TR,
    BTN_TR2, BTN_WEST, BTN_Z, EV_ABS, EV_KEY,
};
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

pub const ASUS_VID: u16 = 0x0B05;
pub const ALLY_X_PID: u16 = 0x1B4C;

const FEATURE_KBD_DRIVER: u8 = 0x5A;
const FEATURE_KBD_AURA: u8 = 0x5D;

fn pad64(prefix: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    let n = prefix.len().min(64);
    out[..n].copy_from_slice(&prefix[..n]);
    out
}

fn mode_game() -> [u8; 64] {
    pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x01, 0x01, 0x01])
}

/// Full Gamepad-mode MCU initialization sequence matching hhd's `COMMANDS_GAME`
/// + `COMMIT_RESET` with `LIMIT_DEFAULTS(allyx=True)`.
fn commands_game() -> Vec<[u8; 64]> {
    vec![
        // MODE_GAME
        mode_game(),
        // REMAP_DPAD_LR
        pad64(&[
            0x5a, 0xd1, 0x02, 0x02, 0x2c, 0x01, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x02, 0x82, 0x23, 0x00, 0x00, 0x00, 0x01,
            0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
            0x00, 0x02, 0x82, 0x0d,
        ]),
        // REMAP_DPAD_UD
        pad64(&[
            0x5a, 0xd1, 0x02, 0x01, 0x2c, 0x01, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x05, 0x00, 0x00, 0x19, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
            0x00, 0x03, 0x8c, 0x88, 0x76,
        ]),
        // REMAP_JOYSTICKS
        pad64(&[
            0x5a, 0xd1, 0x02, 0x03, 0x2c, 0x01, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x08,
        ]),
        // REMAP_SHOULDERS
        pad64(&[
            0x5a, 0xd1, 0x02, 0x04, 0x2c, 0x01, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x06,
        ]),
        // REMAP_AB
        pad64(&[
            0x5a, 0xd1, 0x02, 0x05, 0x2c, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x05, 0x00, 0x00, 0x16, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
            0x00, 0x02, 0x82, 0x31,
        ]),
        // REMAP_XY
        pad64(&[
            0x5a, 0xd1, 0x02, 0x06, 0x2c, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x02, 0x82, 0x4d, 0x00, 0x00, 0x00, 0x01,
            0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x1e,
        ]),
        // REMAP_VIEW_MENU
        pad64(&[
            0x5a, 0xd1, 0x02, 0x07, 0x2c, 0x01, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x12,
        ]),
        // REMAP_M1M2_F17F18
        pad64(&[
            0x5a, 0xd1, 0x02, 0x08, 0x2c, 0x02, 0x00, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02,
            0x00, 0x30,
        ]),
        // REMAP_TRIGGERS
        pad64(&[
            0x5a, 0xd1, 0x02, 0x09, 0x2c, 0x01, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x0e,
        ]),
        // COMMIT_RESET: clear turbo
        pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x0F, 0x20]),
        // COMMIT_RESET: vibration intensity (50% on Ally X)
        pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x06, 0x02, 50, 50]),
        // COMMIT_RESET: stick deadzone (s_min=0, s_max=0x60 for Ally X)
        pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x04, 0x04, 0x00, 0x60, 0x00, 0x60]),
        // COMMIT_RESET: trigger deadzone (t_min=5, t_max=0x60 for Ally X)
        pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x05, 0x04, 0x05, 0x60, 0x05, 0x60]),
    ]
}

#[derive(Default)]
struct AxisCalibration {
    x: Option<InputAbsInfo>,
    y: Option<InputAbsInfo>,
    rx: Option<InputAbsInfo>,
    ry: Option<InputAbsInfo>,
    z: Option<InputAbsInfo>,
    rz: Option<InputAbsInfo>,
}

pub struct RogAllyXBackend {
    _battery_device: String,
    gamepad: Option<EvdevDevice>,
    axes: AxisCalibration,
    mcu: Option<HidrawDevice>,
    dynled: Option<HidrawDevice>,
    late_init_at: Option<Instant>,
    raw_buf: Vec<crate::linux_input::InputEvent>,
}

impl RogAllyXBackend {
    pub fn new(battery_device: String) -> Self {
        Self {
            _battery_device: battery_device,
            gamepad: None,
            axes: AxisCalibration::default(),
            mcu: None,
            dynled: None,
            late_init_at: None,
            raw_buf: Vec::with_capacity(64),
        }
    }

    fn find_gamepad() -> Option<EvdevDevice> {
        for path in list_event_paths() {
            let Ok(dev) = EvdevDevice::open(&path) else {
                continue;
            };
            if dev.id.vendor == ASUS_VID && dev.id.product == ALLY_X_PID && dev.has_key(BTN_SOUTH) {
                return Some(dev);
            }
        }
        None
    }

    fn find_mcu_hidraw() -> Option<PathBuf> {
        for info in list_hidraw_infos() {
            let u = info.uevent.to_ascii_uppercase();
            if u.contains("00000B05:00001B4C") && info.uevent.contains("input2") {
                return Some(info.dev_path);
            }
        }
        None
    }

    fn find_dynled_hidraw() -> Option<(PathBuf, PathBuf)> {
        for info in list_hidraw_infos() {
            let rd_path = info.sys_dir.join("device/report_descriptor");
            if let Ok(rd) = fs::read(&rd_path) {
                // Windows Dynamic Lighting Usage Page 0x0059 (0x06, 0x59, 0x00)
                if rd.windows(3).any(|w| w == [0x06, 0x59, 0x00]) {
                    return Some((info.dev_path, info.sys_dir));
                }
            }
        }
        None
    }

    fn init_mcu(&self) {
        let Some(mcu) = &self.mcu else { return };
        // Wake / Aura enable
        let _ = mcu.write_report(&pad64(&[FEATURE_KBD_DRIVER, 0xD1, 0x09, 0x01, 0x0F]));
        let mut init_magic = vec![FEATURE_KBD_DRIVER];
        init_magic.extend_from_slice(b"ASUS Tech.Inc.");
        let _ = mcu.write_report(&pad64(&init_magic));
        let _ = mcu.write_report(&pad64(&[FEATURE_KBD_DRIVER, 0xBA, 0xC5, 0xC4, 0x02]));

        // Force pure Gamepad mode + button maps + deadzone limits
        for cmd in commands_game() {
            if let Err(e) = mcu.write_report(&cmd) {
                eprintln!("[gripd:ally_x] MCU init write failed: {e}");
                break;
            }
        }
        eprintln!("[gripd:ally_x] MCU initialized in pure Gamepad mode");
    }

    fn disable_lamparray_autonomous(&self) {
        if let Some(dynled) = &self.dynled {
            match dynled.send_feature_report(&[0x06, 0x00]) {
                Ok(()) => eprintln!("[gripd:ally_x] LampArray AutonomousMode = 0"),
                Err(e) => eprintln!("[gripd:ally_x] LampArray feature report failed: {e}"),
            }
        }
    }

    fn assert_game_mode(&self) {
        if let Some(mcu) = &self.mcu {
            let _ = mcu.write_report(&mode_game());
        }
    }
}

/// Map Ally X raw DInput evdev button code (per hhd's `ALLY_X_BUTTON_MAP`) to `GamepadButton`.
fn map_ally_x_button(code: u16) -> Option<GamepadButton> {
    match code {
        BTN_SOUTH => Some(GamepadButton::A),
        BTN_EAST => Some(GamepadButton::B),
        BTN_C => Some(GamepadButton::X),
        BTN_NORTH => Some(GamepadButton::Y),
        BTN_WEST => Some(GamepadButton::Lb),
        BTN_Z => Some(GamepadButton::Rb),
        BTN_TL => Some(GamepadButton::View),
        BTN_TR => Some(GamepadButton::Menu),
        BTN_TL2 => Some(GamepadButton::L3),
        BTN_TR2 => Some(GamepadButton::R3),
        BTN_SELECT => Some(GamepadButton::Share),
        _ => None,
    }
}

impl DeviceBackend for RogAllyXBackend {
    fn name(&self) -> &'static str {
        "rog_ally_x"
    }

    fn ensure_connected(&mut self, now: Instant) -> bool {
        if self.mcu.is_none() {
            if let Some(path) = Self::find_mcu_hidraw() {
                match HidrawDevice::open_rw(&path) {
                    Ok(dev) => {
                        eprintln!("[gripd:ally_x] opened MCU hidraw: {}", path.display());
                        self.mcu = Some(dev);
                        self.init_mcu();
                        self.late_init_at = Some(now + Duration::from_secs(5));
                    }
                    Err(e) => {
                        eprintln!("[gripd:ally_x] failed to open MCU {}: {e}", path.display());
                    }
                }
            }
        }

        if self.dynled.is_none() {
            if let Some((path, sys_dir)) = Self::find_dynled_hidraw() {
                if sys_dir.join("device").is_dir() {
                    if let Ok(dev) = HidrawDevice::open_rw(&path) {
                        eprintln!("[gripd:ally_x] opened LampArray hidraw: {}", path.display());
                        self.dynled = Some(dev);
                        self.disable_lamparray_autonomous();
                    }
                }
            }
        }

        if self.gamepad.is_none() {
            if let Some(mut dev) = Self::find_gamepad() {
                let path = dev.path.clone();
                let name = dev.name.clone();
                let phys = dev.phys.clone();
                match dev.grab() {
                    Ok(()) => {
                        self.axes = AxisCalibration {
                            x: dev.abs_info(ABS_X),
                            y: dev.abs_info(ABS_Y),
                            rx: dev.abs_info(ABS_RX),
                            ry: dev.abs_info(ABS_RY),
                            z: dev.abs_info(ABS_Z),
                            rz: dev.abs_info(ABS_RZ),
                        };
                        eprintln!(
                            "[gripd:ally_x] grabbed gamepad {} ({}, phys={})",
                            path.display(),
                            name,
                            phys
                        );
                        self.gamepad = Some(dev);
                    }
                    Err(e) => {
                        eprintln!("[gripd:ally_x] failed to grab {}: {e}", path.display());
                    }
                }
            }
        }

        self.gamepad.is_some()
    }

    fn poll_fds(&self) -> Vec<RawFd> {
        let mut fds = Vec::with_capacity(2);
        if let Some(g) = &self.gamepad {
            fds.push(g.raw_fd());
        }
        if let Some(m) = &self.mcu {
            fds.push(m.raw_fd());
        }
        fds
    }

    fn read_events(&mut self, _now: Instant, out: &mut Vec<BackendEvent>) {
        // 1. Drain MCU hidraw side buttons
        let mut mcu_dead = false;
        if let Some(mcu) = &self.mcu {
            let mut buf = [0u8; 64];
            loop {
                match mcu.read_report(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if n >= 2 && buf[0] == FEATURE_KBD_DRIVER {
                            match buf[1] {
                                0xA6 => {
                                    eprintln!("[gripd:ally_x] MCU tap 0xA6 -> LeftTap");
                                    out.push(BackendEvent::Side(SideEvent::LeftTap));
                                }
                                0x38 | 0x93 => {
                                    eprintln!(
                                        "[gripd:ally_x] MCU tap 0x{:02x} -> RightTap",
                                        buf[1]
                                    );
                                    out.push(BackendEvent::Side(SideEvent::RightTap));
                                    self.assert_game_mode();
                                }
                                0xA7 => {
                                    eprintln!("[gripd:ally_x] MCU hold 0xA7 -> RightHoldStart");
                                    out.push(BackendEvent::Side(SideEvent::RightHoldStart));
                                    self.assert_game_mode();
                                }
                                0xA8 => {
                                    eprintln!("[gripd:ally_x] MCU release 0xA8 -> RightHoldEnd");
                                    out.push(BackendEvent::Side(SideEvent::RightHoldEnd));
                                    self.assert_game_mode();
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        eprintln!("[gripd:ally_x] MCU read error: {e}; dropping fd");
                        mcu_dead = true;
                        break;
                    }
                }
            }
        }
        if mcu_dead {
            self.mcu = None;
        }

        // 2. Drain physical gamepad evdev
        let mut pad_dead = false;
        if let Some(pad) = &self.gamepad {
            self.raw_buf.clear();
            match pad.read_events(&mut self.raw_buf) {
                Ok(_) => {
                    for ev in &self.raw_buf {
                        match ev.type_ {
                            EV_ABS => match ev.code {
                                ABS_X => out.push(BackendEvent::LeftStickX(
                                    normalize_stick_axis(ev.value, self.axes.x),
                                )),
                                ABS_Y => out.push(BackendEvent::LeftStickY(
                                    normalize_stick_axis(ev.value, self.axes.y),
                                )),
                                ABS_RX => out.push(BackendEvent::RightStickX(
                                    normalize_stick_axis(ev.value, self.axes.rx),
                                )),
                                ABS_RY => out.push(BackendEvent::RightStickY(
                                    normalize_stick_axis(ev.value, self.axes.ry),
                                )),
                                // Ally X swaps Z (RT) and RZ (LT) per hhd ALLY_X_AXIS_MAP
                                ABS_Z => out.push(BackendEvent::RightTrigger(
                                    normalize_trigger_axis(ev.value, self.axes.z),
                                )),
                                ABS_RZ => out.push(BackendEvent::LeftTrigger(
                                    normalize_trigger_axis(ev.value, self.axes.rz),
                                )),
                                ABS_HAT0X => out.push(BackendEvent::DpadX(ev.value)),
                                ABS_HAT0Y => out.push(BackendEvent::DpadY(ev.value)),
                                _ => {}
                            },
                            EV_KEY => {
                                if let Some(btn) = map_ally_x_button(ev.code) {
                                    // Ignore key-repeat (value == 2)
                                    if ev.value == 0 || ev.value == 1 {
                                        out.push(BackendEvent::Button(btn, ev.value == 1));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[gripd:ally_x] gamepad read error: {e}; reconnecting");
                    pad_dead = true;
                }
            }
        }
        if pad_dead {
            self.gamepad = None;
            out.push(BackendEvent::Disconnected);
        }
    }

    fn tick(&mut self, now: Instant) {
        // 5-second late re-init quirk from hhd in case MCU missed initial boot command.
        if let Some(deadline) = self.late_init_at {
            if now >= deadline {
                self.late_init_at = None;
                if self.mcu.is_some() {
                    eprintln!("[gripd:ally_x] 5s late re-init of MCU Gamepad mode");
                    self.init_mcu();
                }
            }
        }
    }

    fn read_power_watts(&mut self) -> f64 {
        read_amdgpu_power_watts()
    }

    fn apply_leds(&mut self, left: Rgb, right: Rgb) -> LedWriteResult {
        let Some(mcu) = &self.mcu else {
            return LedWriteResult::Disconnected;
        };
        // Verified Aura protocol (0x5D prefix, per-zone B3 solid + B5 save, NO B4 apply).
        let zones = [(0x01u8, left), (0x02, left), (0x03, right), (0x04, right)];
        for (z, c) in zones {
            let b3 = pad64(&[
                FEATURE_KBD_AURA,
                0xB3,
                z,
                0x00,
                c.0,
                c.1,
                c.2,
                0x00,
                0x00,
                0x00,
            ]);
            let b5 = pad64(&[FEATURE_KBD_AURA, 0xB5, 0x00, 0x00, 0x00]);
            for pkt in [&b3, &b5] {
                match mcu.write_report(pkt) {
                    Ok(_) => thread::sleep(Duration::from_millis(5)),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        return LedWriteResult::Busy;
                    }
                    Err(e) => {
                        eprintln!("[gripd:ally_x] LED write failed ({e}); dropping hidraw fds");
                        self.mcu = None;
                        self.dynled = None;
                        return LedWriteResult::Disconnected;
                    }
                }
            }
        }
        LedWriteResult::Ok
    }

    fn on_resume(&mut self, now: Instant) {
        eprintln!("[gripd:ally_x] resume detected: re-initializing MCU & LampArray");
        self.dynled = None;
        self.init_mcu();
        self.late_init_at = Some(now + Duration::from_secs(5));
        if let Some((path, sys_dir)) = Self::find_dynled_hidraw() {
            if sys_dir.join("device").is_dir() {
                if let Ok(dev) = HidrawDevice::open_rw(&path) {
                    self.dynled = Some(dev);
                    self.disable_lamparray_autonomous();
                }
            }
        }
    }

    fn probe_report(&self) -> String {
        let mut lines = Vec::new();
        lines.push("Backend: rog_ally_x (ASUS ROG Ally X 0b05:1b4c)".to_string());
        let mut found_pad = false;
        for path in list_event_paths() {
            match EvdevDevice::open(&path) {
                Ok(dev) if dev.id.vendor == ASUS_VID && dev.id.product == ALLY_X_PID => {
                    let is_pad = dev.has_key(BTN_SOUTH);
                    if is_pad {
                        found_pad = true;
                    }
                    lines.push(format!(
                        "  evdev {}: name={:?} phys={:?} has_BTN_SOUTH={}",
                        path.display(),
                        dev.name,
                        dev.phys,
                        is_pad
                    ));
                    if is_pad {
                        for (label, axis) in [
                            ("ABS_X", ABS_X),
                            ("ABS_Y", ABS_Y),
                            ("ABS_RX", ABS_RX),
                            ("ABS_RY", ABS_RY),
                            ("ABS_Z(RT)", ABS_Z),
                            ("ABS_RZ(LT)", ABS_RZ),
                        ] {
                            if let Some(info) = dev.abs_info(axis) {
                                lines.push(format!(
                                    "    {label}: min={} max={} val={}",
                                    info.minimum, info.maximum, info.value
                                ));
                            }
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    lines.push(format!(
                        "  evdev {}: permission denied (hhd hide/chmod 000 or udev group?)",
                        path.display()
                    ));
                }
                _ => {}
            }
        }
        if !found_pad {
            lines.push("  NOTE: Ally X gamepad evdev not accessible (stop hhd or check udev rules)".into());
        }
        lines.push(format!("  MCU hidraw (input2): {:?}", Self::find_mcu_hidraw()));
        lines.push(format!(
            "  LampArray hidraw (0x0059): {:?}",
            Self::find_dynled_hidraw().map(|(p, _)| p)
        ));
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ally_x_dinput_button_map_matches_hhd() {
        assert_eq!(map_ally_x_button(BTN_SOUTH), Some(GamepadButton::A));
        assert_eq!(map_ally_x_button(BTN_EAST), Some(GamepadButton::B));
        assert_eq!(map_ally_x_button(BTN_C), Some(GamepadButton::X));
        assert_eq!(map_ally_x_button(BTN_NORTH), Some(GamepadButton::Y));
        assert_eq!(map_ally_x_button(BTN_WEST), Some(GamepadButton::Lb));
        assert_eq!(map_ally_x_button(BTN_Z), Some(GamepadButton::Rb));
        assert_eq!(map_ally_x_button(BTN_TL), Some(GamepadButton::View));
        assert_eq!(map_ally_x_button(BTN_TR), Some(GamepadButton::Menu));
        assert_eq!(map_ally_x_button(BTN_TL2), Some(GamepadButton::L3));
        assert_eq!(map_ally_x_button(BTN_TR2), Some(GamepadButton::R3));
    }

    #[test]
    fn commands_game_packets_are_64_bytes() {
        let cmds = commands_game();
        assert_eq!(cmds.len(), 14);
        assert_eq!(&cmds[0][..5], &[0x5a, 0xd1, 0x01, 0x01, 0x01]);
    }
}
