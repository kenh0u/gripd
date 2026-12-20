use crate::backend::{DeviceBackend, LedWriteResult};
use crate::input_core::{BackendEvent, GamepadButton};
use crate::led_pipeline::{read_amdgpu_power_watts, Rgb};
use crate::linux_input::{
    list_event_paths, list_hidraw_infos, normalize_stick_axis, normalize_trigger_axis,
    EvdevDevice, HidrawDevice, InputAbsInfo, ABS_HAT0X, ABS_HAT0Y, ABS_RX, ABS_RY, ABS_RZ, ABS_X,
    ABS_Y, ABS_Z, BTN_0, BTN_EAST, BTN_NORTH, BTN_SELECT, BTN_SOUTH, BTN_START, BTN_THUMBL,
    BTN_THUMBR, BTN_TL, BTN_TOUCH, BTN_TR, BTN_WEST, EV_ABS, EV_KEY, EV_SYN, SYN_REPORT,
};
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const LENOVO_VID: u16 = 0x17EF;
pub const LEGION_GO_PIDS: &[u16] = &[
    0x6182, 0x6183, 0x6184, 0x6185, // Legion Go 1 (original FW)
    0x61EB, 0x61EC, 0x61ED, 0x61EE, // Legion Go 1/2 (2025 FW)
];

const TOUCHPAD_SENS: f64 = 0.65;
const TOUCHPAD_TAP_MAX_MS: u64 = 250;
const TOUCHPAD_TAP_MAX_MOVE: f64 = 25.0;
const TOUCHPAD_MAX_JUMP: i32 = 400;

pub fn is_legion_go_present() -> bool {
    for path in list_event_paths() {
        if let Ok(dev) = EvdevDevice::open(&path) {
            if dev.id.vendor == LENOVO_VID && LEGION_GO_PIDS.contains(&dev.id.product) {
                return true;
            }
        }
    }
    find_raw_hidraw().is_some()
}

fn find_raw_hidraw() -> Option<PathBuf> {
    for info in list_hidraw_infos() {
        let u = info.uevent.to_ascii_uppercase();
        if !u.contains("000017EF:") {
            continue;
        }
        let pid_match = LEGION_GO_PIDS
            .iter()
            .any(|pid| u.contains(&format!(":{pid:08X}")));
        if !pid_match {
            continue;
        }
        let rd_path = info.sys_dir.join("device/report_descriptor");
        if let Ok(rd) = fs::read(&rd_path) {
            // Usage Page 0xFFA0 (little-endian: 0x06, 0xA0, 0xFF)
            if rd.windows(3).any(|w| w == [0x06, 0xA0, 0xFF]) {
                return Some(info.dev_path);
            }
        }
    }
    None
}

/// Bitfield state for Legion Go Report `0x74` (exact bit positions from
/// `hhd/device/legion_go/tablet/const.py::LGO_RAW_INTERFACE_BTN_ESSENTIALS`,
/// where `hhd/controller/physical/hidraw.py` checks `rep[2] == 0x74` and
/// `hhd/controller/lib/common.py::get_button` indexes bits MSB-first: `1 << (7 - bit)`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RawExtraButtons {
    pub mode: bool,     // Legion L: byte 18, MSB bit 0 (1 << 7)
    pub share: bool,    // Legion R: byte 18, MSB bit 1 (1 << 6)
    pub extra_l1: bool, // Y1 (left back upper): byte 20, MSB bit 0 (1 << 7)
    pub extra_l2: bool, // Y2 (left back lower): byte 20, MSB bit 1 (1 << 6)
    pub extra_r1: bool, // M2 (right side): byte 20, MSB bit 2 (1 << 5)
    pub extra_r2: bool, // Y3 (right back inner): byte 20, MSB bit 5 (1 << 2)
    pub extra_r3: bool, // M3 (right back outer): byte 20, MSB bit 4 (1 << 3)
}

pub fn decode_report_0x74_extras(rep: &[u8]) -> Option<RawExtraButtons> {
    if rep.len() < 21 || rep[2] != 0x74 {
        return None;
    }
    Some(RawExtraButtons {
        mode: (rep[18] & (1 << 7)) != 0,
        share: (rep[18] & (1 << 6)) != 0,
        extra_l1: (rep[20] & (1 << 7)) != 0,
        extra_l2: (rep[20] & (1 << 6)) != 0,
        extra_r1: (rep[20] & (1 << 5)) != 0,
        extra_r2: (rep[20] & (1 << 2)) != 0,
        extra_r3: (rep[20] & (1 << 3)) != 0,
    })
}

fn rgb_set_profile(ctrl: u8, profile: u8, rgb: Rgb) -> [u8; 13] {
    // 0x05 0x0C 0x72 0x01 <ctrl: 0x03=left, 0x04=right> <mode: 1=solid> R G B <bright: 63> <period: 0> <profile: 3> 0x01
    [
        0x05, 0x0C, 0x72, 0x01, ctrl, 0x01, rgb.0, rgb.1, rgb.2, 63, 0x00, profile, 0x01,
    ]
}

fn rgb_load_profile(ctrl: u8, profile: u8) -> [u8; 7] {
    [0x05, 0x06, 0x73, 0x02, ctrl, profile, 0x01]
}

fn rgb_enable(ctrl: u8, enable: bool) -> [u8; 7] {
    [0x05, 0x06, 0x70, 0x02, ctrl, u8::from(enable), 0x01]
}

fn cmd_disable_legion_swap() -> [u8; 7] {
    [0x05, 0x06, 0x69, 0x04, 0x01, 0x01, 0x01]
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

#[derive(Default)]
struct TouchpadState {
    touching: bool,
    cur_x: Option<i32>,
    cur_y: Option<i32>,
    last_x: Option<i32>,
    last_y: Option<i32>,
    rem_x: f64,
    rem_y: f64,
    down_at: Option<Instant>,
    moved: f64,
}

pub struct LegionGoBackend {
    gamepad: Option<EvdevDevice>,
    axes: AxisCalibration,
    touchpad: Option<EvdevDevice>,
    tp_state: TouchpadState,
    raw_hid: Option<HidrawDevice>,
    prev_extras: RawExtraButtons,
    ev_buf: Vec<crate::linux_input::InputEvent>,
}

impl LegionGoBackend {
    pub fn new() -> Self {
        Self {
            gamepad: None,
            axes: AxisCalibration::default(),
            touchpad: None,
            tp_state: TouchpadState::default(),
            raw_hid: None,
            prev_extras: RawExtraButtons::default(),
            ev_buf: Vec::with_capacity(64),
        }
    }

    fn find_gamepad() -> Option<EvdevDevice> {
        for path in list_event_paths() {
            let Ok(dev) = EvdevDevice::open(&path) else {
                continue;
            };
            if dev.id.vendor == LENOVO_VID
                && LEGION_GO_PIDS.contains(&dev.id.product)
                && dev.has_key(BTN_SOUTH)
            {
                return Some(dev);
            }
        }
        None
    }

    fn find_touchpad() -> Option<EvdevDevice> {
        for path in list_event_paths() {
            let Ok(dev) = EvdevDevice::open(&path) else {
                continue;
            };
            if dev.id.vendor == LENOVO_VID
                && LEGION_GO_PIDS.contains(&dev.id.product)
                && (dev.name.contains("Touchpad") || dev.has_key(BTN_TOUCH))
                && !dev.has_key(BTN_SOUTH)
            {
                return Some(dev);
            }
        }
        None
    }

    fn map_xinput_button(code: u16) -> Option<GamepadButton> {
        match code {
            BTN_SOUTH => Some(GamepadButton::A),
            BTN_EAST => Some(GamepadButton::B),
            BTN_NORTH => Some(GamepadButton::X),
            BTN_WEST => Some(GamepadButton::Y),
            BTN_TL => Some(GamepadButton::Lb),
            BTN_TR => Some(GamepadButton::Rb),
            BTN_SELECT => Some(GamepadButton::View),
            BTN_START => Some(GamepadButton::Menu),
            BTN_THUMBL => Some(GamepadButton::L3),
            BTN_THUMBR => Some(GamepadButton::R3),
            _ => None,
        }
    }
}

impl DeviceBackend for LegionGoBackend {
    fn name(&self) -> &'static str {
        "legion_go"
    }

    fn ensure_connected(&mut self, _now: Instant) -> bool {
        if self.raw_hid.is_none() {
            if let Some(path) = find_raw_hidraw() {
                match HidrawDevice::open_rw(&path) {
                    Ok(dev) => {
                        eprintln!("[gripd:legion_go] opened raw HID (0xFFA0): {}", path.display());
                        let _ = dev.write_report(&cmd_disable_legion_swap());
                        self.raw_hid = Some(dev);
                        self.prev_extras = RawExtraButtons::default();
                    }
                    Err(e) => {
                        eprintln!("[gripd:legion_go] failed to open raw HID {}: {e}", path.display());
                    }
                }
            }
        }

        if self.gamepad.is_none() {
            if let Some(mut dev) = Self::find_gamepad() {
                let path = dev.path.clone();
                let name = dev.name.clone();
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
                        eprintln!("[gripd:legion_go] grabbed gamepad {} ({name})", path.display());
                        self.gamepad = Some(dev);
                    }
                    Err(e) => {
                        eprintln!("[gripd:legion_go] failed to grab {}: {e}", path.display());
                    }
                }
            }
        }

        if self.touchpad.is_none() {
            if let Some(mut dev) = Self::find_touchpad() {
                let path = dev.path.clone();
                let name = dev.name.clone();
                match dev.grab() {
                    Ok(()) => {
                        eprintln!("[gripd:legion_go] grabbed touchpad {} ({name})", path.display());
                        self.tp_state = TouchpadState::default();
                        self.touchpad = Some(dev);
                    }
                    Err(e) => {
                        eprintln!("[gripd:legion_go] failed to grab touchpad {}: {e}", path.display());
                    }
                }
            }
        }

        self.gamepad.is_some() || self.touchpad.is_some()
    }

    fn poll_fds(&self) -> Vec<RawFd> {
        let mut fds = Vec::with_capacity(3);
        if let Some(g) = &self.gamepad {
            fds.push(g.raw_fd());
        }
        if let Some(t) = &self.touchpad {
            fds.push(t.raw_fd());
        }
        if let Some(h) = &self.raw_hid {
            fds.push(h.raw_fd());
        }
        fds
    }

    fn read_events(&mut self, now: Instant, out: &mut Vec<BackendEvent>) {
        // 1. Raw HID 0xFFA0 Report 0x74 -> Legion L/R + 5 back buttons
        let mut raw_dead = false;
        if let Some(raw) = &self.raw_hid {
            let mut buf = [0u8; 64];
            loop {
                match raw.read_report(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(cur) = decode_report_0x74_extras(&buf[..n]) {
                            let prev = self.prev_extras;
                            let pairs = [
                                (prev.mode, cur.mode, GamepadButton::Mode),
                                (prev.share, cur.share, GamepadButton::Share),
                                (prev.extra_l1, cur.extra_l1, GamepadButton::ExtraL1),
                                (prev.extra_l2, cur.extra_l2, GamepadButton::ExtraL2),
                                (prev.extra_r1, cur.extra_r1, GamepadButton::ExtraR1),
                                (prev.extra_r2, cur.extra_r2, GamepadButton::ExtraR2),
                                (prev.extra_r3, cur.extra_r3, GamepadButton::ExtraR3),
                            ];
                            for (p, c, btn) in pairs {
                                if p != c {
                                    out.push(BackendEvent::Button(btn, c));
                                }
                            }
                            self.prev_extras = cur;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        eprintln!("[gripd:legion_go] raw HID read error: {e}; reconnecting");
                        raw_dead = true;
                        break;
                    }
                }
            }
        }
        if raw_dead {
            self.raw_hid = None;
        }

        // 2. XInput gamepad evdev
        let mut pad_dead = false;
        if let Some(pad) = &self.gamepad {
            self.ev_buf.clear();
            match pad.read_events(&mut self.ev_buf) {
                Ok(_) => {
                    for ev in &self.ev_buf {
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
                                // Standard XInput: ABS_Z = LT, ABS_RZ = RT
                                ABS_Z => out.push(BackendEvent::LeftTrigger(
                                    normalize_trigger_axis(ev.value, self.axes.z),
                                )),
                                ABS_RZ => out.push(BackendEvent::RightTrigger(
                                    normalize_trigger_axis(ev.value, self.axes.rz),
                                )),
                                ABS_HAT0X => out.push(BackendEvent::DpadX(ev.value)),
                                ABS_HAT0Y => out.push(BackendEvent::DpadY(ev.value)),
                                _ => {}
                            },
                            EV_KEY => {
                                if let Some(btn) = Self::map_xinput_button(ev.code) {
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
                    eprintln!("[gripd:legion_go] gamepad read error: {e}; reconnecting");
                    pad_dead = true;
                }
            }
        }
        if pad_dead {
            self.gamepad = None;
            out.push(BackendEvent::Disconnected);
        }

        // 3. Right controller touchpad evdev -> smooth relative pointer + tap-to-click
        let mut tp_dead = false;
        if let Some(tp) = &self.touchpad {
            self.ev_buf.clear();
            match tp.read_events(&mut self.ev_buf) {
                Ok(_) => {
                    for ev in &self.ev_buf {
                        match (ev.type_, ev.code) {
                            (EV_KEY, BTN_TOUCH) => {
                                if ev.value == 1 {
                                    self.tp_state.touching = true;
                                    self.tp_state.last_x = None;
                                    self.tp_state.last_y = None;
                                    self.tp_state.rem_x = 0.0;
                                    self.tp_state.rem_y = 0.0;
                                    self.tp_state.down_at = Some(now);
                                    self.tp_state.moved = 0.0;
                                } else if ev.value == 0 {
                                    if self.tp_state.touching {
                                        if let Some(t0) = self.tp_state.down_at {
                                            if now.saturating_duration_since(t0)
                                                < Duration::from_millis(TOUCHPAD_TAP_MAX_MS)
                                                && self.tp_state.moved < TOUCHPAD_TAP_MAX_MOVE
                                            {
                                                out.push(BackendEvent::TouchpadTap);
                                            }
                                        }
                                    }
                                    self.tp_state.touching = false;
                                    self.tp_state.last_x = None;
                                    self.tp_state.last_y = None;
                                }
                            }
                            (EV_KEY, BTN_0) => {
                                if ev.value == 0 || ev.value == 1 {
                                    out.push(BackendEvent::TouchpadClick(ev.value == 1));
                                }
                            }
                            (EV_ABS, ABS_X) => self.tp_state.cur_x = Some(ev.value),
                            (EV_ABS, ABS_Y) => self.tp_state.cur_y = Some(ev.value),
                            (EV_SYN, SYN_REPORT) => {
                                if !self.tp_state.touching {
                                    continue;
                                }
                                let (Some(cx), Some(cy)) = (self.tp_state.cur_x, self.tp_state.cur_y)
                                else {
                                    continue;
                                };
                                let (Some(lx), Some(ly)) =
                                    (self.tp_state.last_x, self.tp_state.last_y)
                                else {
                                    self.tp_state.last_x = Some(cx);
                                    self.tp_state.last_y = Some(cy);
                                    continue;
                                };
                                let dx = cx - lx;
                                let dy = cy - ly;
                                self.tp_state.last_x = Some(cx);
                                self.tp_state.last_y = Some(cy);
                                if dx.abs() > TOUCHPAD_MAX_JUMP || dy.abs() > TOUCHPAD_MAX_JUMP {
                                    continue;
                                }
                                self.tp_state.moved += (dx.abs() + dy.abs()) as f64;
                                let fx = dx as f64 * TOUCHPAD_SENS + self.tp_state.rem_x;
                                let fy = dy as f64 * TOUCHPAD_SENS + self.tp_state.rem_y;
                                let ix = fx as i32;
                                let iy = fy as i32;
                                self.tp_state.rem_x = fx - ix as f64;
                                self.tp_state.rem_y = fy - iy as f64;
                                if ix != 0 || iy != 0 {
                                    out.push(BackendEvent::TouchpadMove(ix, iy));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[gripd:legion_go] touchpad read error: {e}; reconnecting");
                    tp_dead = true;
                }
            }
        }
        if tp_dead {
            self.touchpad = None;
        }
    }

    fn tick(&mut self, _now: Instant) {}

    fn read_power_watts(&mut self) -> f64 {
        read_amdgpu_power_watts()
    }

    fn apply_leds(&mut self, left: Rgb, right: Rgb) -> LedWriteResult {
        let Some(raw) = &self.raw_hid else {
            return LedWriteResult::Disconnected;
        };
        const PROFILE: u8 = 0x03;
        let packets: [&[u8]; 6] = [
            &rgb_set_profile(0x03, PROFILE, left),
            &rgb_set_profile(0x04, PROFILE, right),
            &rgb_load_profile(0x03, PROFILE),
            &rgb_load_profile(0x04, PROFILE),
            &rgb_enable(0x03, true),
            &rgb_enable(0x04, true),
        ];
        for pkt in packets {
            match raw.write_report(pkt) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return LedWriteResult::Busy,
                Err(e) => {
                    eprintln!("[gripd:legion_go] LED write failed ({e}); dropping raw HID");
                    self.raw_hid = None;
                    return LedWriteResult::Disconnected;
                }
            }
        }
        LedWriteResult::Ok
    }

    fn on_resume(&mut self, _now: Instant) {
        eprintln!("[gripd:legion_go] resume detected: dropping raw HID to re-init");
        self.raw_hid = None;
    }

    fn probe_report(&self) -> String {
        let mut lines = Vec::new();
        lines.push("Backend: legion_go (Lenovo Legion Go 17ef:6182..6185 / 61eb..61ee)".into());
        for path in list_event_paths() {
            match EvdevDevice::open(&path) {
                Ok(dev) if dev.id.vendor == LENOVO_VID && LEGION_GO_PIDS.contains(&dev.id.product) => {
                    lines.push(format!(
                        "  evdev {}: pid=0x{:04x} name={:?} phys={:?} pad={} tp={}",
                        path.display(),
                        dev.id.product,
                        dev.name,
                        dev.phys,
                        dev.has_key(BTN_SOUTH),
                        dev.has_key(BTN_TOUCH) || dev.name.contains("Touchpad")
                    ));
                }
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    lines.push(format!("  evdev {}: permission denied", path.display()));
                }
                _ => {}
            }
        }
        lines.push(format!("  Raw HID (0xFFA0): {:?}", find_raw_hidraw()));
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_legion_go_report_0x74_bitfields() {
        let mut rep = [0u8; 64];
        rep[0] = 0x04;
        rep[1] = 0x3c;
        rep[2] = 0x74;
        rep[18] = (1 << 7) | (1 << 6); // mode (Legion L) + share (Legion R)
        rep[20] = (1 << 7) | (1 << 3) | (1 << 2); // Y1 + M3 + Y3
        let extras = decode_report_0x74_extras(&rep).unwrap();
        assert!(extras.mode);
        assert!(extras.share);
        assert!(extras.extra_l1);
        assert!(!extras.extra_l2);
        assert!(!extras.extra_r1);
        assert!(extras.extra_r2);
        assert!(extras.extra_r3);
    }

    #[test]
    fn non_0x74_report_ignored() {
        let rep = [0x01u8; 64];
        assert!(decode_report_0x74_extras(&rep).is_none());
    }
}
