use std::io::{self, IsTerminal, Write};
use std::process::exit;

use ryzen_undervolt::config::{self, Config};
use ryzen_undervolt::cpu::{self, CpuInfo};
use ryzen_undervolt::smu::{CoreResult, Smu, MAX_CORES};
use ryzen_undervolt::{autostart, bootguard, update, win};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn fail(message: &str) -> ! {
    eprintln!("Error: {message}");
    exit(1);
}

fn warn(message: &str) {
    eprintln!("Warning: {message}");
}

fn require_admin() {
    if !win::is_elevated() {
        fail("run as administrator");
    }
}

fn check_cpu() -> CpuInfo {
    let info = cpu::detect();
    if !info.is_supported() {
        fail(&format!(
            "Curve Optimizer is not supported on this CPU: {} (requires Zen 3 / Ryzen 5000 or newer, or a supported APU)",
            info.description()
        ));
    }
    info
}

fn print_results(results: &[CoreResult]) {
    for r in results {
        let mark = if r.ok { "OK  " } else { "FAIL" };
        let actual = match r.actual {
            Some(v) => format!("{v} mV"),
            None if r.ok => "applied (no readback on this CPU)".to_string(),
            None => "N/A".to_string(),
        };
        let mut line = format!("  [{mark}] Core {}: {} mV -> {}", r.core, r.requested, actual);
        if let Some(err) = &r.error {
            line.push_str(&format!(" ({err})"));
        } else if !r.ok && r.actual.is_some() {
            line.push_str(" (readback differs from requested)");
        }
        println!("{line}");
    }
    let ok = results.iter().filter(|r| r.ok).count();
    println!("\n[{ok}/{} cores OK]", results.len());
}

fn all_ok(results: &[CoreResult]) -> bool {
    results.iter().all(|r| r.ok)
}

fn parse_set_args(args: &[String]) -> (i32, Option<usize>, bool) {
    let mut offset: Option<i32> = None;
    let mut cores: Option<usize> = None;
    let mut force = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--force" => force = true,
            "-c" | "--cores" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    fail("missing value for --cores");
                };
                cores = Some(match value.parse() {
                    Ok(v) => v,
                    Err(_) => fail(&format!("invalid core count: {value}")),
                });
            }
            other => {
                if offset.is_some() {
                    fail(&format!("unexpected argument: {other}"));
                }
                offset = Some(match other.parse() {
                    Ok(v) => v,
                    Err(_) => fail(&format!("invalid offset: {other}")),
                });
            }
        }
        i += 1;
    }
    let Some(offset) = offset else {
        fail("usage: ryzen-undervolt set <offset> [-c cores] [--force]");
    };
    (offset, cores, force)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApplyMode {
    Normal,
    /// Started by the boot task; guarded by the boot crash loop counter.
    Boot,
    /// Started after sleep/hibernate; refuses when the boot guard is tripped
    /// but does not count attempts or wait for stability.
    Resume,
}

/// Returns (force, mode).
fn parse_apply_args(args: &[String]) -> Result<(bool, ApplyMode), String> {
    let mut force = false;
    let mut boot = false;
    let mut resume = false;
    for arg in args {
        match arg.as_str() {
            "--force" => force = true,
            "--boot" => boot = true,
            "--resume" => resume = true,
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    if boot && resume {
        return Err("--boot and --resume cannot be used together".to_string());
    }
    let mode = if boot {
        ApplyMode::Boot
    } else if resume {
        ApplyMode::Resume
    } else {
        ApplyMode::Normal
    };
    Ok((force, mode))
}

fn parse_force_flag(args: &[String]) -> bool {
    let mut force = false;
    for arg in args {
        match arg.as_str() {
            "--force" => force = true,
            other => fail(&format!("unexpected argument: {other}")),
        }
    }
    force
}

fn cmd_set(args: &[String]) {
    let (offset, requested_cores, force) = parse_set_args(args);
    let info = check_cpu();
    let Some(caps) = info.caps else {
        fail("Curve Optimizer is not supported on this CPU");
    };

    if !(caps.min..=-1).contains(&offset) {
        fail(&format!(
            "offset must be between {} and -1 mV for {} (e.g. {})",
            caps.min,
            info.codename,
            caps.soft_min
        ));
    }

    let available = info.cores.min(MAX_CORES);
    let cores = requested_cores.unwrap_or(available);
    if !(1..=available).contains(&cores) {
        fail(&format!(
            "cores must be between 1 and {available} (detected {} physical cores)",
            info.cores
        ));
    }

    require_admin();

    if offset < caps.soft_min {
        warn(&format!(
            "{offset} mV is below the conservative limit of {} mV for {}; test stability carefully",
            caps.soft_min, info.codename
        ));
        if !force {
            if !io::stdin().is_terminal() {
                fail("refusing to continue without --force in non-interactive mode");
            }
            print!("Continue? [y/N]: ");
            let _ = io::stdout().flush();
            let mut answer = String::new();
            if io::stdin().read_line(&mut answer).is_err() {
                answer.clear();
            }
            let answer = answer.trim().to_lowercase();
            if answer != "y" && answer != "yes" {
                exit(0);
            }
        }
    }

    let smu = match Smu::open(caps, info.cores) {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

    println!("Applying {offset} mV to {cores} cores ({})...", info.codename);
    let results = match smu.apply_offset(offset, cores) {
        Ok(results) => results,
        Err(err) => fail(&err.to_string()),
    };
    print_results(&results);
    if !results.iter().any(|r| r.ok) {
        fail("no core accepted the offset; config was not saved");
    }

    let path = config::config_path();
    let config = Config { offset, cores };
    match config::save(&path, &config) {
        Ok(()) => {
            bootguard::clear(&path);
            println!("Saved to {}", path.display());
        }
        Err(err) => fail(&format!("failed to save config: {err}")),
    }

    if !all_ok(&results) {
        exit(1);
    }
}

fn cmd_apply(args: &[String]) {
    let (force, mode) = match parse_apply_args(args) {
        Ok(parsed) => parsed,
        Err(err) => fail(&err),
    };
    let boot = mode == ApplyMode::Boot;
    let info = check_cpu();
    let Some(caps) = info.caps else {
        fail("Curve Optimizer is not supported on this CPU");
    };
    require_admin();

    let path = config::config_path();
    if !path.exists() {
        fail(&format!(
            "no saved config at {} - run 'ryzen-undervolt set -30' first",
            path.display()
        ));
    }
    let config = match config::load(&path) {
        Ok(config) => config,
        Err(err) => fail(&err),
    };

    if mode != ApplyMode::Normal && bootguard::is_blocked(&path) {
        fail(&format!(
            "Windows did not stay up after the last {} boots with this offset; not applying it. Run 'ryzen-undervolt set' with a smaller offset",
            bootguard::MAX_ATTEMPTS
        ));
    }

    if config.offset < caps.soft_min && !force {
        warn(&format!(
            "saved offset {} mV is below the conservative limit of {} mV for {} (continuing; the config was saved explicitly)",
            config.offset, caps.soft_min, info.codename
        ));
    }

    let smu = match Smu::open(caps, info.cores) {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

    if boot {
        if let Err(err) = bootguard::begin(&path) {
            fail(&format!("cannot record the boot attempt, not applying: {err}"));
        }
    }

    println!(
        "Applying saved config: {} mV to {} cores ({})...",
        config.offset, config.cores, info.codename
    );
    let results = smu.apply_offset(config.offset, config.cores);
    drop(smu);
    if boot {
        std::thread::sleep(bootguard::STABLE_AFTER);
        bootguard::clear(&path);
    }
    let results = match results {
        Ok(results) => results,
        Err(err) => fail(&err.to_string()),
    };
    print_results(&results);
    if !all_ok(&results) {
        exit(1);
    }
}

fn cmd_list(args: &[String]) {
    let _force = parse_force_flag(args);
    let info = check_cpu();
    let Some(caps) = info.caps else {
        fail("Curve Optimizer is not supported on this CPU");
    };
    require_admin();
    let smu = match Smu::open(caps, info.cores) {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

    if caps.get.is_none() {
        println!(
            "{} does not provide Curve Optimizer readback; offsets cannot be listed.",
            info.codename
        );
        return;
    }

    let cores = smu.target_count().min(info.cores);
    println!("Core  Offset");
    println!("------------");
    for core in 0..cores {
        match smu.get_core_offset(core) {
            Ok(value) => println!("  #{core:<3} {value} mV"),
            Err(err) => println!("  #{core:<3} error: {err}"),
        }
    }
}

fn cmd_reset(args: &[String]) {
    let _force = parse_force_flag(args);
    let info = check_cpu();
    let Some(caps) = info.caps else {
        fail("Curve Optimizer is not supported on this CPU");
    };
    require_admin();
    let smu = match Smu::open(caps, info.cores) {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };
    if let Err(err) = smu.reset_all_offsets() {
        fail(&err.to_string());
    }
    println!("All offsets reset to 0");

    let path = config::config_path();
    bootguard::clear(&path);
    if path.exists() {
        if let Err(err) = config::remove(&path) {
            fail(&format!(
                "offsets were reset, but the saved config could not be removed: {err}"
            ));
        }
        println!(
            "Removed saved config {} (it will not be re-applied on boot)",
            path.display()
        );
    }
}

fn cmd_info() {
    let info = cpu::detect();
    println!(
        "CPU:        {} [{}]",
        info.description(),
        info.support.as_str()
    );
    match info.caps {
        Some(caps) => {
            println!(
                "Curve Optimizer: supported ({}..{:+} mV, conservative limit {} mV, readback: {})",
                caps.min,
                caps.max,
                caps.soft_min,
                if caps.get.is_some() { "yes" } else { "no" }
            );
        }
        None => println!("Curve Optimizer: not supported on this CPU"),
    }
    println!("Elevated:   {}", if win::is_elevated() { "yes" } else { "no" });
    let path = config::config_path();
    match config::load(&path) {
        Ok(config) => println!(
            "Config:     {} (offset={} mV, cores={})",
            path.display(),
            config.offset,
            config.cores
        ),
        Err(_) => println!("Config:     {} (not saved)", path.display()),
    }
    let boot_state = autostart::query_state();
    let resume_state = autostart::query_resume_state();
    let startup = match (&boot_state, &resume_state) {
        (autostart::TaskState::Installed, autostart::TaskState::Installed) => format!(
            "tasks '{}' and '{}' installed",
            autostart::TASK_NAME,
            autostart::RESUME_TASK_NAME
        ),
        (autostart::TaskState::Missing, autostart::TaskState::Missing) => {
            "no startup task".to_string()
        }
        (autostart::TaskState::Unknown(err), autostart::TaskState::Unknown(_)) => {
            format!("unknown ({err}) - run elevated to query the tasks")
        }
        _ => format!(
            "boot task '{}': {}; resume task '{}': {} (run 'ryzen-undervolt autostart install' to update)",
            autostart::TASK_NAME,
            task_state_text(&boot_state),
            autostart::RESUME_TASK_NAME,
            task_state_text(&resume_state)
        ),
    };
    println!("Startup:    {startup}");
    if bootguard::is_blocked(&path) {
        println!("            paused: the saved offset kept crashing at boot; run 'set' again to resume");
    }
}

fn cmd_show() {
    let path = config::config_path();
    println!("Config: {}", path.display());
    if !path.exists() {
        println!("  (no config saved yet - use 'ryzen-undervolt set -30' to create one)");
        return;
    }
    match config::load(&path) {
        Ok(config) => {
            println!("  offset = {} mV", config.offset);
            println!("  cores  = {}", config.cores);
        }
        Err(err) => fail(&err),
    }
}

fn task_state_text(state: &autostart::TaskState) -> String {
    match state {
        autostart::TaskState::Installed => "installed".to_string(),
        autostart::TaskState::Missing => "missing".to_string(),
        autostart::TaskState::Unknown(err) => format!("unknown ({err})"),
    }
}

fn print_task_status(label: &str, name: &str, state: &autostart::TaskState) {
    match state {
        autostart::TaskState::Installed => println!("{label} task '{name}' is installed"),
        autostart::TaskState::Missing => println!("{label} task '{name}' is not installed"),
        autostart::TaskState::Unknown(err) => {
            println!("Cannot query {label} task '{name}': {err} (run elevated)")
        }
    }
}

fn cmd_autostart(args: &[String]) {
    let action = args.first().map(String::as_str).unwrap_or("");
    match action {
        "status" => {
            print_task_status("Boot", autostart::TASK_NAME, &autostart::query_state());
            print_task_status(
                "Resume (after sleep/hibernate)",
                autostart::RESUME_TASK_NAME,
                &autostart::query_resume_state(),
            );
        }
        "install" => {
            require_admin();
            let exe = match std::env::current_exe() {
                Ok(exe) => exe,
                Err(err) => fail(&format!("cannot locate own executable: {err}")),
            };
            match autostart::install(&exe) {
                Ok(()) => println!(
                    "Startup tasks '{}' (boot, 'apply --boot') and '{}' (resume, 'apply --resume') installed (run '{}' as SYSTEM)",
                    autostart::TASK_NAME,
                    autostart::RESUME_TASK_NAME,
                    autostart::installed_cli_path().display()
                ),
                Err(err) => fail(&err),
            }
        }
        "remove" => {
            require_admin();
            match autostart::remove() {
                Ok(()) => println!(
                    "Startup tasks '{}' and '{}' removed",
                    autostart::TASK_NAME,
                    autostart::RESUME_TASK_NAME
                ),
                Err(err) => fail(&err),
            }
        }
        _ => fail("usage: ryzen-undervolt autostart <install|remove|status>"),
    }
}

fn cmd_check_update(args: &[String]) {
    if !args.is_empty() {
        fail("usage: ryzen-undervolt check-update");
    }
    match update::check_for_update(&update::current_version()) {
        Ok(Some(release)) => {
            println!("New version available: {}", release.label());
            println!("Release page: {}", release.url());
            println!("Nothing was downloaded or installed; update by hand when convenient.");
        }
        Ok(None) => println!(
            "ryzen-undervolt {VERSION} is up to date (no newer release found)."
        ),
        Err(err) => fail(&format!("could not check for updates: {err}")),
    }
}

fn print_help() {
    println!(
        "ryzen-undervolt {VERSION}
Minimal Ryzen Curve Optimizer undervolting tool for Windows (PawnIO + SMU)

USAGE:
  ryzen-undervolt set <offset> [-c <cores>] [--force]   Apply and save an offset
  ryzen-undervolt apply [--force]                       Apply the saved config
  ryzen-undervolt list                                  Read current offsets from the SMU
  ryzen-undervolt reset                                 Reset offsets to 0 and remove saved config
  ryzen-undervolt show                                  Show the saved config
  ryzen-undervolt info                                  Show CPU, config and startup-task status
  ryzen-undervolt autostart <install|remove|status>     Manage the boot/resume tasks (run 'apply' as SYSTEM)
  ryzen-undervolt check-update                          Check GitHub Releases for a newer version (no admin needed)
  ryzen-undervolt --version

Supported CPUs:
  Zen 3: Vermeer (verified), Chagall, Cezanne
  Zen 3+/4 APUs: Rembrandt, Phoenix, Phoenix 2, Hawk Point
  Zen 4: Raphael / Dragon Range, Storm Peak
  Zen 5: Granite Ridge / Fire Range, Shimada Peak, Strix Point, Strix Halo, Krackan Point
  Handhelds/consoles: Van Gogh, Cyan Skillfish (no readback on some of these)
  Not supported: Zen 1, Zen 2 (Matisse/Renoir/...) and EPYC/server parts

Options:
  -c, --cores <n>   Number of physical cores to apply the offset to (default: all detected)
  --force           Skip the conservative-limit confirmation (set) / warning (apply)
  -h, --help        Show this help

The offset is in Curve Optimizer steps (labelled mV): negative values undervolt, e.g. -30.
Limits depend on the CPU (Zen 3: -30, Zen 4: -50, Zen 5: -60).
Requires PawnIO (https://pawnio.eu) and administrator privileges for SMU commands."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return;
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("ryzen-undervolt {VERSION}");
        return;
    }
    match args[0].as_str() {
        "set" => cmd_set(&args[1..]),
        "apply" => cmd_apply(&args[1..]),
        "list" => cmd_list(&args[1..]),
        "reset" => cmd_reset(&args[1..]),
        "show" => cmd_show(),
        "info" => cmd_info(),
        "autostart" => cmd_autostart(&args[1..]),
        "check-update" => cmd_check_update(&args[1..]),
        other => fail(&format!("unknown command: {other} (try --help)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_apply_args_handles_modes_and_rejects_conflicts() {
        assert_eq!(parse_apply_args(&args(&[])), Ok((false, ApplyMode::Normal)));
        assert_eq!(
            parse_apply_args(&args(&["--force"])),
            Ok((true, ApplyMode::Normal))
        );
        assert_eq!(parse_apply_args(&args(&["--boot"])), Ok((false, ApplyMode::Boot)));
        assert_eq!(
            parse_apply_args(&args(&["--boot", "--force"])),
            Ok((true, ApplyMode::Boot))
        );
        assert_eq!(
            parse_apply_args(&args(&["--resume"])),
            Ok((false, ApplyMode::Resume))
        );
        assert_eq!(
            parse_apply_args(&args(&["--force", "--resume"])),
            Ok((true, ApplyMode::Resume))
        );
        let conflict = parse_apply_args(&args(&["--boot", "--resume"])).unwrap_err();
        assert!(conflict.contains("--boot") && conflict.contains("--resume"));
        let conflict_force = parse_apply_args(&args(&["--resume", "--force", "--boot"])).unwrap_err();
        assert!(conflict_force.contains("--boot") && conflict_force.contains("--resume"));
        let unknown = parse_apply_args(&args(&["--bogus"])).unwrap_err();
        assert!(unknown.contains("--bogus"));
    }
}
