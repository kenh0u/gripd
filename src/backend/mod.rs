pub mod legion_go;
pub mod rog_ally_x;

use crate::config::Config;
use crate::input_core::BackendEvent;
use crate::led_pipeline::Rgb;
use std::os::fd::RawFd;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedWriteResult {
    Ok,
    Busy,
    Disconnected,
}

/// Hardware backend abstraction.
/// Each handheld model implements discovery, raw evdev/hidraw ownership,
/// mode locking, side-button decoding, telemetry reading, and LED output.
pub trait DeviceBackend {
    fn name(&self) -> &'static str;

    /// Ensure physical devices are opened/grabbed and initialized.
    /// Returns true when the primary input device is ready.
    fn ensure_connected(&mut self, now: Instant) -> bool;

    /// File descriptors to include in `poll()`.
    fn poll_fds(&self) -> Vec<RawFd>;

    /// Drain pending events from any readable fds.
    fn read_events(&mut self, now: Instant, out: &mut Vec<BackendEvent>);

    /// Periodic maintenance (e.g. 5s late-init quirk on ROG Ally MCU).
    fn tick(&mut self, now: Instant);

    /// Read instantaneous package power in watts for LED telemetry.
    fn read_power_watts(&mut self) -> f64;

    /// Apply left/right stick LED colors.
    fn apply_leds(&mut self, left: Rgb, right: Rgb) -> LedWriteResult;

    /// Called when a completed suspend/resume cycle is detected.
    fn on_resume(&mut self, now: Instant);

    /// Probe/diagnostic summary printed by `gripd --probe`.
    fn probe_report(&self) -> String;
}

pub fn create_backend(config: &Config) -> Result<Box<dyn DeviceBackend>, String> {
    match config.backend.as_str() {
        "auto" => {
            if legion_go::is_legion_go_present() {
                Ok(Box::new(legion_go::LegionGoBackend::new()))
            } else {
                Ok(Box::new(rog_ally_x::RogAllyXBackend::new(
                    config.led.battery_device.clone(),
                )))
            }
        }
        "rog_ally_x" | "ally" => Ok(Box::new(rog_ally_x::RogAllyXBackend::new(
            config.led.battery_device.clone(),
        ))),
        "legion_go" | "legion" => Ok(Box::new(legion_go::LegionGoBackend::new())),
        other => Err(format!(
            "unsupported backend '{other}' (supported: auto, rog_ally_x, legion_go)"
        )),
    }
}
