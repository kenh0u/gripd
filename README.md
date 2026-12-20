# gripd

Monolithic Rust desktop-input & telemetry-LED daemon for non-gaming handheld Linux workstations.

Replaces the two-layer `handheld-daemon (hhd)` + per-host Python bridge stack with a single binary that owns the physical controller directly, keeps the MCU locked in pure Gamepad mode, and maps sticks/triggers/buttons straight to a `uinput` virtual mouse & keyboard.

## Scope

- **In scope**: Raw hardware discovery & `EVIOCGRAB`, MCU mode locking, 120Hz TrackPoint 2D sigmoid cursor, cursor-locked trigger scroll, WM modifier/short-tap shortcuts, side-button OSK triggers, telemetry LED rings (battery + package power + screen brightness + suspend recovery), TOML config + `SIGHUP` reload.
- **Out of scope**: XInput/DualSense game emulation, Steam overlays, touchscreen swipe grabs, TDP/power-profile writes (left to `power-profiles-daemon` / `sync-power-profile`).

## Backends

- `rog_ally_x` (ASUS ROG Ally X `0b05:1b4c`) — implemented
- `legion_go` (Lenovo Legion Go `17ef:6182..6185` / `61eb..61ee`, XInput + raw HID `0xFFA0` + right touchpad + RGB) — implemented
- `msi_claw` (MSI Claw 8 AI+, `hid-msi`) — planned

## Quick Start

```sh
nix build
./result/bin/gripd --probe
./result/bin/gripd --dry-run
```

## Presets & Declarative Keymaps

`preset` defaults to `"auto"` (selects `"legion"` when `backend = "legion_go"`, otherwise `"ally"`).

- `preset = "ally"`: TrackPoint cursor, cursor-locked trigger scroll, WM hold/tap modifiers (`A`/`B`/`X`/`Y`/`LB`/`RB`), OSK on side buttons.
- `preset = "legion"`: Triggers as `KEY_LEFTCTRL`/`KEY_LEFTMETA`, `A`/`B`/`X`/`Y`/`LB`/`RB`/`L3`/`R3` + back buttons (`extra_l1`/`extra_l2`/`extra_r2`/`extra_r3`) + `mode` (Legion L -> `Meta+L`) + `view` (OSK toggle) + right-controller touchpad relative cursor & tap-to-click.

Any binding can be overridden in `gripd.toml` via `[triggers]`, `[buttons]`, `[ctrl_buttons]`, `[combos]`, and `[actions]` (`view_cmd`, `ac_cmd`, `cc_cmd`).
