mod backend;
mod config;
mod input_core;
mod led_pipeline;
mod linux_input;

use backend::{create_backend, LedWriteResult};
use config::Config;
use input_core::{InputCore, OutputAction};
use led_pipeline::{read_battery_pct, read_suspend_count, LedPipeline};
use linux_input::VirtualUInput;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

extern "C" fn handle_reload(_sig: libc::c_int) {
    RELOAD_REQUESTED.store(true, Ordering::SeqCst);
}

fn install_signal_handlers() {
    unsafe {
        libc::signal(libc::SIGINT, handle_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handle_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, handle_reload as *const () as libc::sighandler_t);
    }
}

struct CliArgs {
    config_path: Option<PathBuf>,
    backend_override: Option<String>,
    probe: bool,
    dry_run: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut args = std::env::args().skip(1);
    let mut cli = CliArgs {
        config_path: None,
        backend_override: None,
        probe: false,
        dry_run: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--config" => {
                let p = args
                    .next()
                    .ok_or_else(|| "--config requires a path".to_string())?;
                cli.config_path = Some(PathBuf::from(p));
            }
            "-b" | "--backend" => {
                let b = args
                    .next()
                    .ok_or_else(|| "--backend requires a name".to_string())?;
                cli.backend_override = Some(b);
            }
            "--probe" => cli.probe = true,
            "--dry-run" => cli.dry_run = true,
            "-V" | "--version" => {
                println!("gripd {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "gripd {} — handheld desktop input & telemetry LED daemon\n\n\
                     Usage: gripd [OPTIONS]\n\
                       -c, --config <PATH>    TOML configuration file\n\
                      -b, --backend <NAME>   Hardware backend (auto, rog_ally_x, legion_go)\n\
                           --probe            Inspect matching devices and exit\n\
                           --dry-run          Log output actions instead of creating uinput\n\
                       -V, --version          Print version\n\
                       -h, --help             Print help",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(cli)
}

fn spawn_command(cmd: &[String]) {
    let Some((prog, args)) = cmd.split_first() else {
        return;
    };
    let prog = prog.clone();
    let args = args.to_vec();
    // Spawn on a short-lived thread so child wait never stalls the 120Hz cursor loop.
    let _ = thread::Builder::new()
        .name("gripd-cmd".into())
        .spawn(move || match Command::new(&prog).args(&args).status() {
            Ok(st) if !st.success() => {
                eprintln!("[gripd] command `{prog}` exited with {st}");
            }
            Err(e) => {
                eprintln!("[gripd] failed to run `{prog}`: {e}");
            }
            _ => {}
        });
}

fn dispatch_actions(actions: &[OutputAction], ui: Option<&VirtualUInput>, dry_run: bool) {
    for action in actions {
        if dry_run {
            eprintln!("[gripd:dry-run] {action:?}");
            continue;
        }
        match action {
            OutputAction::Key(code, pressed) => {
                if let Some(u) = ui {
                    u.key(*code, *pressed);
                }
            }
            OutputAction::TapKey(code) => {
                if let Some(u) = ui {
                    u.key(*code, true);
                    u.key(*code, false);
                }
            }
            OutputAction::Combo(codes) => {
                if let Some(u) = ui {
                    for &code in codes {
                        u.key(code, true);
                    }
                    thread::sleep(Duration::from_millis(15));
                    for &code in codes.iter().rev() {
                        u.key(code, false);
                    }
                }
            }
            OutputAction::RelMove(dx, dy) => {
                if let Some(u) = ui {
                    u.rel_move(*dx, *dy);
                }
            }
            OutputAction::RelWheel(steps) => {
                if let Some(u) = ui {
                    u.rel_wheel(*steps);
                }
            }
            OutputAction::RunCommand(cmd) => spawn_command(cmd),
        }
    }
}

fn main() {
    let cli = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let mut config = match Config::load(cli.config_path.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    if let Some(ref b) = cli.backend_override {
        config.backend = b.clone();
    }

    let mut backend = match create_backend(&config) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };

    if cli.probe {
        println!("{}", backend.probe_report());
        return;
    }

    install_signal_handlers();

    let ui = if cli.dry_run {
        None
    } else {
        match VirtualUInput::create("gripd Virtual Input") {
            Ok(u) => Some(u),
            Err(e) => {
                eprintln!("[gripd] failed to create /dev/uinput device: {e}");
                std::process::exit(1);
            }
        }
    };

    let mut core = InputCore::new(config.clone(), backend.name());
    let mut led = LedPipeline::new(config.led.clone());
    let mut last_cursor = Instant::now();
    let mut last_led_tick = Instant::now() - Duration::from_secs(10);
    let mut last_suspend = read_suspend_count();

    let mut backend_events = Vec::with_capacity(64);
    let mut out_actions = Vec::with_capacity(64);

    eprintln!(
        "[gripd] starting v{} (backend={}, dry_run={})",
        env!("CARGO_PKG_VERSION"),
        backend.name(),
        cli.dry_run
    );

    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        let now = Instant::now();

        if RELOAD_REQUESTED.swap(false, Ordering::SeqCst) {
            match Config::load(cli.config_path.as_deref()) {
                Ok(mut reloaded) => {
                    if let Some(ref b) = cli.backend_override {
                        reloaded.backend = b.clone();
                    }
                    eprintln!("[gripd] reloaded configuration via SIGHUP");
                    core.update_config(reloaded.clone());
                    led.update_config(reloaded.led.clone());
                    config = reloaded;
                }
                Err(e) => eprintln!("[gripd] SIGHUP config reload failed: {e}"),
            }
        }

        let connected = backend.ensure_connected(now);
        let fds = backend.poll_fds();

        if fds.is_empty() {
            thread::sleep(Duration::from_millis(500));
            last_cursor = Instant::now();
            continue;
        }

        let frame_interval = Duration::from_secs_f64((1.0 / config.pointer.frame_hz).max(0.002));
        let elapsed_since_frame = now.saturating_duration_since(last_cursor);
        let wait_ms = frame_interval
            .saturating_sub(elapsed_since_frame)
            .as_millis()
            .clamp(1, 50) as libc::c_int;

        let mut pollfds: Vec<libc::pollfd> = fds
            .iter()
            .map(|&fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, wait_ms) };
        let now = Instant::now();

        if rc > 0 {
            backend_events.clear();
            backend.read_events(now, &mut backend_events);
            out_actions.clear();
            for ev in backend_events.drain(..) {
                core.handle_event(ev, now, &mut out_actions);
            }
            dispatch_actions(&out_actions, ui.as_ref(), cli.dry_run);
        }

        backend.tick(now);

        // 120Hz frame tick (cursor & cursor-locked trigger scroll)
        let dt = now.saturating_duration_since(last_cursor).as_secs_f64();
        if dt >= 0.007 {
            last_cursor = now;
            if connected {
                out_actions.clear();
                core.tick_frame(dt, now, &mut out_actions);
                dispatch_actions(&out_actions, ui.as_ref(), cli.dry_run);
            }
        }

        // 1Hz LED telemetry & suspend-resume recovery loop
        if config.led.enabled && now.saturating_duration_since(last_led_tick).as_secs_f64() >= 1.0 {
            last_led_tick = now;
            let sc = read_suspend_count();
            if sc != last_suspend {
                if last_suspend >= 0 && sc > last_suspend {
                    eprintln!("[gripd] suspend cycle {last_suspend}->{sc}: running resume hook");
                    backend.on_resume(now);
                    led.force_repaint();
                }
                last_suspend = sc;
            }

            let pct = read_battery_pct(&config.led.battery_device);
            let watts = backend.read_power_watts();
            if let Some((left, right)) = led.next_paint(now, pct, watts) {
                match backend.apply_leds(left, right) {
                    LedWriteResult::Ok => led.mark_written(now, (left, right)),
                    LedWriteResult::Busy => {}
                    LedWriteResult::Disconnected => led.force_repaint(),
                }
            }
        }
    }

    // Clean shutdown: release any held modifiers before dropping uinput/grab.
    out_actions.clear();
    core.release_all_modifiers(&mut out_actions);
    dispatch_actions(&out_actions, ui.as_ref(), cli.dry_run);
    eprintln!("[gripd] stopped cleanly");
}
