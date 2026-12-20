#![allow(dead_code)]

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

// ---- Linux input event types & codes ----

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;

pub const SYN_REPORT: u16 = 0;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_Z: u16 = 0x02;
pub const ABS_RX: u16 = 0x03;
pub const ABS_RY: u16 = 0x04;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;

pub const KEY_ESC: u16 = 1;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_TAB: u16 = 15;
pub const KEY_ENTER: u16 = 28;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_L: u16 = 38;
pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_C: u16 = 46;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_SPACE: u16 = 57;
pub const KEY_HOME: u16 = 102;
pub const KEY_UP: u16 = 103;
pub const KEY_PAGEUP: u16 = 104;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_END: u16 = 107;
pub const KEY_DOWN: u16 = 108;
pub const KEY_PAGEDOWN: u16 = 109;
pub const KEY_DELETE: u16 = 111;
pub const KEY_LEFTMETA: u16 = 125;

pub const BTN_0: u16 = 0x100;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
pub const BTN_TOUCH: u16 = 0x14a;

pub const BTN_SOUTH: u16 = 0x130; // 304 (BTN_A)
pub const BTN_EAST: u16 = 0x131;  // 305 (BTN_B)
pub const BTN_C: u16 = 0x132;     // 306
pub const BTN_NORTH: u16 = 0x133; // 307 (BTN_X in XInput, Y in Ally X DInput)
pub const BTN_WEST: u16 = 0x134;  // 308 (BTN_Y in XInput, LB in Ally X DInput)
pub const BTN_Z: u16 = 0x135;     // 309 (RB in Ally X DInput)
pub const BTN_TL: u16 = 0x136;    // 310 (LB in XInput, View in Ally X DInput)
pub const BTN_TR: u16 = 0x137;    // 311 (RB in XInput, Menu in Ally X DInput)
pub const BTN_TL2: u16 = 0x138;   // 312 (L3 in Ally X DInput)
pub const BTN_TR2: u16 = 0x139;   // 313 (R3 in Ally X DInput)
pub const BTN_SELECT: u16 = 0x13a;// 314
pub const BTN_START: u16 = 0x13b; // 315
pub const BTN_MODE: u16 = 0x13c;  // 316
pub const BTN_THUMBL: u16 = 0x13d;// 317
pub const BTN_THUMBR: u16 = 0x13e;// 318

pub const KEY_MAX: usize = 0x2ff;

// ---- Linux ioctl numbers (x86_64 / aarch64 standard asm-generic) ----

const IOC_NRBITS: u32 = 8;
const IOC_TYPEBITS: u32 = 8;
const IOC_SIZEBITS: u32 = 14;

const IOC_NRSHIFT: u32 = 0;
const IOC_TYPESHIFT: u32 = IOC_NRSHIFT + IOC_NRBITS;
const IOC_SIZESHIFT: u32 = IOC_TYPESHIFT + IOC_TYPEBITS;
const IOC_DIRSHIFT: u32 = IOC_SIZESHIFT + IOC_SIZEBITS;

const IOC_NONE: u32 = 0;
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    (((dir) << IOC_DIRSHIFT)
        | ((ty as u32) << IOC_TYPESHIFT)
        | ((nr as u32) << IOC_NRSHIFT)
        | ((size as u32) << IOC_SIZESHIFT)) as libc::c_ulong
}

const fn io_cmd(ty: u8, nr: u8) -> libc::c_ulong {
    ioc(IOC_NONE, ty, nr, 0)
}

const fn iow(ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    ioc(IOC_WRITE, ty, nr, size)
}

const fn ior(ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    ioc(IOC_READ, ty, nr, size)
}

const fn iowr(ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

const EVIOCGID: libc::c_ulong = ior(b'E', 0x02, std::mem::size_of::<InputId>());
const EVIOCGRAB: libc::c_ulong = iow(b'E', 0x90, std::mem::size_of::<libc::c_int>());

const fn eviocgname(len: usize) -> libc::c_ulong {
    ior(b'E', 0x06, len)
}

const fn eviocgphys(len: usize) -> libc::c_ulong {
    ior(b'E', 0x07, len)
}

const fn eviocgbit(ev: u8, len: usize) -> libc::c_ulong {
    ior(b'E', 0x20 + ev, len)
}

const fn eviocgabs(abs: u8) -> libc::c_ulong {
    ior(b'E', 0x40 + abs, std::mem::size_of::<InputAbsInfo>())
}

const fn hidiocsfeature(len: usize) -> libc::c_ulong {
    iowr(b'H', 0x06, len)
}

const UI_DEV_CREATE: libc::c_ulong = io_cmd(b'U', 1);
const UI_DEV_DESTROY: libc::c_ulong = io_cmd(b'U', 2);
const UI_DEV_SETUP: libc::c_ulong = iow(b'U', 3, std::mem::size_of::<UinputSetup>());
const UI_SET_EVBIT: libc::c_ulong = iow(b'U', 100, std::mem::size_of::<libc::c_int>());
const UI_SET_KEYBIT: libc::c_ulong = iow(b'U', 101, std::mem::size_of::<libc::c_int>());
const UI_SET_RELBIT: libc::c_ulong = iow(b'U', 102, std::mem::size_of::<libc::c_int>());

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InputAbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct InputEvent {
    pub tv_sec: libc::time_t,
    pub tv_usec: libc::suseconds_t,
    pub type_: u16,
    pub code: u16,
    pub value: i32,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [libc::c_char; 80],
    ff_effects_max: u32,
}

// ---- EvdevDevice ----

pub struct EvdevDevice {
    fd: OwnedFd,
    pub path: PathBuf,
    pub id: InputId,
    pub name: String,
    pub phys: String,
    grabbed: bool,
}

impl EvdevDevice {
    pub fn open(path: &Path) -> io::Result<Self> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
        let raw = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        let mut id = InputId::default();
        if unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGID, &mut id) } < 0 {
            return Err(io::Error::last_os_error());
        }

        let name = ioctl_string(fd.as_raw_fd(), eviocgname(256)).unwrap_or_default();
        let phys = ioctl_string(fd.as_raw_fd(), eviocgphys(256)).unwrap_or_default();

        Ok(Self {
            fd,
            path: path.to_path_buf(),
            id,
            name,
            phys,
            grabbed: false,
        })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    pub fn has_key(&self, key: u16) -> bool {
        let mut bits = [0u8; (KEY_MAX / 8) + 1];
        let rc = unsafe {
            libc::ioctl(
                self.fd.as_raw_fd(),
                eviocgbit(EV_KEY as u8, bits.len()),
                bits.as_mut_ptr(),
            )
        };
        if rc < 0 {
            return false;
        }
        let idx = (key as usize) / 8;
        let bit = (key as usize) % 8;
        idx < bits.len() && (bits[idx] & (1 << bit)) != 0
    }

    pub fn abs_info(&self, axis: u16) -> Option<InputAbsInfo> {
        let mut info = InputAbsInfo::default();
        let rc = unsafe { libc::ioctl(self.fd.as_raw_fd(), eviocgabs(axis as u8), &mut info) };
        if rc < 0 {
            None
        } else {
            Some(info)
        }
    }

    pub fn grab(&mut self) -> io::Result<()> {
        let rc = unsafe { libc::ioctl(self.fd.as_raw_fd(), EVIOCGRAB, 1 as libc::c_int) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            self.grabbed = true;
            Ok(())
        }
    }

    pub fn ungrab(&mut self) {
        if self.grabbed {
            unsafe {
                let _ = libc::ioctl(self.fd.as_raw_fd(), EVIOCGRAB, 0 as libc::c_int);
            }
            self.grabbed = false;
        }
    }

    pub fn read_events(&self, out: &mut Vec<InputEvent>) -> io::Result<usize> {
        let mut buf = [InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_: 0,
            code: 0,
            value: 0,
        }; 64];
        let mut total = 0;
        loop {
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    std::mem::size_of_val(&buf),
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    return Ok(total);
                }
                return Err(err);
            }
            if n == 0 {
                return Ok(total);
            }
            let count = (n as usize) / std::mem::size_of::<InputEvent>();
            out.extend_from_slice(&buf[..count]);
            total += count;
            if count < buf.len() {
                return Ok(total);
            }
        }
    }
}

impl Drop for EvdevDevice {
    fn drop(&mut self) {
        self.ungrab();
    }
}

fn ioctl_string(fd: RawFd, req: libc::c_ulong) -> io::Result<String> {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::ioctl(fd, req, buf.as_mut_ptr()) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
}

pub fn list_event_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("event") {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    out
}

// ---- HidrawDevice ----

pub struct HidrawDevice {
    fd: OwnedFd,
    pub path: PathBuf,
}

impl HidrawDevice {
    pub fn open_rw(path: &Path) -> io::Result<Self> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
        let raw = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd: unsafe { OwnedFd::from_raw_fd(raw) },
            path: path.to_path_buf(),
        })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    pub fn write_report(&self, data: &[u8]) -> io::Result<usize> {
        let n = unsafe {
            libc::write(
                self.fd.as_raw_fd(),
                data.as_ptr() as *const libc::c_void,
                data.len(),
            )
        };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    pub fn read_report(&self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe {
            libc::read(
                self.fd.as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    pub fn send_feature_report(&self, data: &[u8]) -> io::Result<()> {
        let mut copy = data.to_vec();
        let rc = unsafe {
            libc::ioctl(
                self.fd.as_raw_fd(),
                hidiocsfeature(copy.len()),
                copy.as_mut_ptr(),
            )
        };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone)]
pub struct HidrawInfo {
    pub dev_path: PathBuf,
    pub sys_dir: PathBuf,
    pub uevent: String,
}

pub fn list_hidraw_infos() -> Vec<HidrawInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return out;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let sys_dir = PathBuf::from("/sys/class/hidraw").join(&name);
        let uevent_path = sys_dir.join("device/uevent");
        if let Ok(uevent) = fs::read_to_string(&uevent_path) {
            out.push(HidrawInfo {
                dev_path: PathBuf::from("/dev").join(&name),
                sys_dir,
                uevent,
            });
        }
    }
    out
}

// ---- VirtualUInput (keyboard + pointer) ----

pub struct VirtualUInput {
    fd: OwnedFd,
}

impl VirtualUInput {
    pub fn create(name: &str) -> io::Result<Self> {
        let path = CString::new("/dev/uinput").unwrap();
        let raw = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let rfd = fd.as_raw_fd();

        unsafe {
            ioctl_check(libc::ioctl(rfd, UI_SET_EVBIT, EV_KEY as libc::c_int))?;
            ioctl_check(libc::ioctl(rfd, UI_SET_EVBIT, EV_REL as libc::c_int))?;

            for rel in [
                REL_X,
                REL_Y,
                REL_WHEEL,
                REL_HWHEEL,
                REL_WHEEL_HI_RES,
                REL_HWHEEL_HI_RES,
            ] {
                ioctl_check(libc::ioctl(rfd, UI_SET_RELBIT, rel as libc::c_int))?;
            }

            // Standard keyboard keys (1..=127) + mouse buttons
            for key in 1u16..=127u16 {
                ioctl_check(libc::ioctl(rfd, UI_SET_KEYBIT, key as libc::c_int))?;
            }
            for btn in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
                ioctl_check(libc::ioctl(rfd, UI_SET_KEYBIT, btn as libc::c_int))?;
            }

            let mut setup = UinputSetup {
                id: InputId {
                    bustype: 0x03, // BUS_USB
                    vendor: 0x1d6b,
                    product: 0x0104,
                    version: 1,
                },
                name: [0; 80],
                ff_effects_max: 0,
            };
            for (i, b) in name.bytes().take(79).enumerate() {
                setup.name[i] = b as libc::c_char;
            }
            ioctl_check(libc::ioctl(rfd, UI_DEV_SETUP, &setup))?;
            ioctl_check(libc::ioctl(rfd, UI_DEV_CREATE))?;
        }

        Ok(Self { fd })
    }

    pub fn emit(&self, type_: u16, code: u16, value: i32) {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        unsafe {
            let _ = libc::write(
                self.fd.as_raw_fd(),
                &ev as *const InputEvent as *const libc::c_void,
                std::mem::size_of::<InputEvent>(),
            );
        }
    }

    pub fn syn(&self) {
        self.emit(EV_SYN, SYN_REPORT, 0);
    }

    pub fn key(&self, code: u16, pressed: bool) {
        self.emit(EV_KEY, code, if pressed { 1 } else { 0 });
        self.syn();
    }

    pub fn rel_move(&self, dx: i32, dy: i32) {
        if dx != 0 {
            self.emit(EV_REL, REL_X, dx);
        }
        if dy != 0 {
            self.emit(EV_REL, REL_Y, dy);
        }
        if dx != 0 || dy != 0 {
            self.syn();
        }
    }

    pub fn rel_wheel(&self, steps: i32) {
        if steps != 0 {
            self.emit(EV_REL, REL_WHEEL, steps);
            self.emit(EV_REL, REL_WHEEL_HI_RES, steps * 120);
            self.syn();
        }
    }
}

impl Drop for VirtualUInput {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::ioctl(self.fd.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

fn ioctl_check(rc: libc::c_int) -> io::Result<()> {
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Normalize a raw evdev stick axis value in [min, max] to [-1.0, 1.0].
pub fn normalize_stick_axis(val: i32, info: Option<InputAbsInfo>) -> f64 {
    let (min, max) = match info {
        Some(i) if i.maximum > i.minimum => (i.minimum as f64, i.maximum as f64),
        _ => (-32768.0, 32767.0),
    };
    let mid = 0.5 * (min + max);
    let half = 0.5 * (max - min);
    ((val as f64 - mid) / half).clamp(-1.0, 1.0)
}

/// Normalize a raw evdev trigger axis value in [min, max] to [0.0, 1.0].
pub fn normalize_trigger_axis(val: i32, info: Option<InputAbsInfo>) -> f64 {
    let (min, max) = match info {
        Some(i) if i.maximum > i.minimum => (i.minimum as f64, i.maximum as f64),
        _ => (0.0, 255.0),
    };
    ((val as f64 - min) / (max - min)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_dinput_and_xinput_sticks() {
        let dinput = InputAbsInfo {
            minimum: 0,
            maximum: 65535,
            ..Default::default()
        };
        assert!(normalize_stick_axis(32768, Some(dinput)).abs() < 1e-4);
        assert!((normalize_stick_axis(65535, Some(dinput)) - 1.0).abs() < 1e-6);
        assert!((normalize_stick_axis(0, Some(dinput)) + 1.0).abs() < 1e-6);

        let xinput = InputAbsInfo {
            minimum: -32768,
            maximum: 32767,
            ..Default::default()
        };
        assert!(normalize_stick_axis(0, Some(xinput)).abs() < 1e-4);
        assert!((normalize_stick_axis(32767, Some(xinput)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn normalize_triggers() {
        let trig = InputAbsInfo {
            minimum: 0,
            maximum: 1023,
            ..Default::default()
        };
        assert_eq!(normalize_trigger_axis(0, Some(trig)), 0.0);
        assert!((normalize_trigger_axis(512, Some(trig)) - 0.5).abs() < 0.01);
        assert_eq!(normalize_trigger_axis(1023, Some(trig)), 1.0);
    }
}

pub fn parse_keycode(name: &str) -> Option<u16> {
    match name.trim().to_ascii_uppercase().as_str() {
        "KEY_ESC" | "ESC" => Some(KEY_ESC),
        "KEY_BACKSPACE" | "BACKSPACE" => Some(KEY_BACKSPACE),
        "KEY_TAB" | "TAB" => Some(KEY_TAB),
        "KEY_ENTER" | "ENTER" => Some(KEY_ENTER),
        "KEY_LEFTCTRL" | "CTRL" | "LEFTCTRL" => Some(KEY_LEFTCTRL),
        "KEY_L" | "L" => Some(KEY_L),
        "KEY_LEFTSHIFT" | "SHIFT" | "LEFTSHIFT" => Some(KEY_LEFTSHIFT),
        "KEY_C" | "C" => Some(KEY_C),
        "KEY_LEFTALT" | "ALT" | "LEFTALT" => Some(KEY_LEFTALT),
        "KEY_SPACE" | "SPACE" => Some(KEY_SPACE),
        "KEY_HOME" | "HOME" => Some(KEY_HOME),
        "KEY_UP" | "UP" => Some(KEY_UP),
        "KEY_PAGEUP" | "PAGEUP" => Some(KEY_PAGEUP),
        "KEY_LEFT" | "LEFT" => Some(KEY_LEFT),
        "KEY_RIGHT" | "RIGHT" => Some(KEY_RIGHT),
        "KEY_END" | "END" => Some(KEY_END),
        "KEY_DOWN" | "DOWN" => Some(KEY_DOWN),
        "KEY_PAGEDOWN" | "PAGEDOWN" => Some(KEY_PAGEDOWN),
        "KEY_DELETE" | "DELETE" => Some(KEY_DELETE),
        "KEY_LEFTMETA" | "META" | "SUPER" | "LEFTMETA" => Some(KEY_LEFTMETA),
        "BTN_LEFT" => Some(BTN_LEFT),
        "BTN_RIGHT" => Some(BTN_RIGHT),
        "BTN_MIDDLE" => Some(BTN_MIDDLE),
        _ => None,
    }
}
