# gripd

Monolithic Rust desktop-input & telemetry-LED daemon for non-gaming handheld Linux workstations.

Replaces the two-layer `handheld-daemon (hhd)` + per-host Python bridge stack with a single binary that owns the physical controller directly, keeps the MCU locked in pure Gamepad mode, and maps sticks/triggers/buttons straight to a `uinput` virtual mouse & keyboard.

## Scope

- **In scope**: Raw hardware discovery & `EVIOCGRAB`, MCU mode locking, 120Hz TrackPoint 2D sigmoid cursor, cursor-locked trigger scroll, WM modifier/short-tap shortcuts, side-button OSK triggers, telemetry LED rings (battery + package power + screen brightness + suspend recovery), TOML config + `SIGHUP` reload.
- **Out of scope**: XInput/DualSense game emulation, Steam overlays, touchscreen swipe grabs, TDP/power-profile writes (left to `power-profiles-daemon` / `sync-power-profile`).

## Backends

- `rog_ally_x` (ASUS ROG Ally X `0b05:1b4c`) — implemented
- `msi_claw` (MSI Claw 8 AI+, `hid-msi`) — planned
- `legion_go` (Lenovo Legion Go 8APU1) — planned

## Quick Start

```sh
nix build
./result/bin/gripd --probe
./result/bin/gripd --dry-run
```
