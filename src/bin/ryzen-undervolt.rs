use std::io::{self, IsTerminal, Write};
use std::process::exit;

use ryzen_undervolt::config::{self, Config};
use ryzen_undervolt::cpu::{self, Support};
use ryzen_undervolt::smu::{CoreResult, Smu, MAX_CORES, OFFSET_MIN};
use ryzen_undervolt::{autostart, win};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const AGGRESSIVE_THRESHOLD: i32 = -100;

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

fn check_cpu(force: bool) -> cpu::CpuInfo {
    let info = cpu::detect();
    if info.support != Support::Supported {
        let reason = match info.support {
            Support::Untested => "has not been tested with this tool",
            Support::Unsupported => "is not supported by this tool",
            Support::Supported => unreachable!(),
        };
        let message = format!(
            "CPU {} {}; Vermeer (Ryzen 5000 desktop) is the only confirmed family",
            info.description(),
            reason
        );
        if !force {
            fail(&format!(
                "{message}. Re-run with --force to override (at your own risk)"
            ));
        }
        warn(&format!(
            "{message} - continuing because --force was given"
        ));
    }
    info
}

fn print_results(results: &[CoreResult]) {
    for r in results {
        let mark = if r.ok { "OK  " } else { "FAIL" };
        let actual = r
            .actual
            .map(|v| format!("{v} mV"))
            .unwrap_or_else(|| "N/A".to_string());
        let mut line = format!(
            "  [{mark}] Core {}: {} mV -> {}",
            r.core, r.requested, actual
        );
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
    if !(OFFSET_MIN..=-1).contains(&offset) {
        fail(&format!(
            "offset must be between {OFFSET_MIN} and -1 mV (e.g. -30)"
        ));
    }

    require_admin();
    let info = check_cpu(force);
    let available = info.cores.min(MAX_CORES);
    let cores = requested_cores.unwrap_or(available);
    if !(1..=available).contains(&cores) {
        fail(&format!(
            "cores must be between 1 and {available} (detected {} physical cores)",
            info.cores
        ));
    }

    if offset < AGGRESSIVE_THRESHOLD {
        warn(&format!(
            "{offset} mV is aggressive, typical range is -10 to -50 mV"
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

    let smu = match Smu::open() {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

    println!("Applying {offset} mV to {cores} cores...");
    let results = match smu.apply_offset(offset, cores) {
        Ok(results) => results,
        Err(err) => fail(&err.to_string()),
    };
    print_results(&results);

    let path = config::config_path();
    let config = Config { offset, cores };
    match config::save(&path, &config) {
        Ok(()) => println!("Saved to {}", path.display()),
        Err(err) => fail(&format!("failed to save config: {err}")),
    }

    if !all_ok(&results) {
        exit(1);
    }
}

fn cmd_apply(args: &[String]) {
    let force = parse_force_flag(args);
    require_admin();
    check_cpu(force);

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

    let smu = match Smu::open() {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

    println!(
        "Applying saved config: {} mV to {} cores...",
        config.offset, config.cores
    );
    let results = match smu.apply_offset(config.offset, config.cores) {
        Ok(results) => results,
        Err(err) => fail(&err.to_string()),
    };
    print_results(&results);
    if !all_ok(&results) {
        exit(1);
    }
}

fn cmd_list(args: &[String]) {
    let force = parse_force_flag(args);
    require_admin();
    let info = check_cpu(force);
    let cores = info.cores.min(MAX_CORES);
    let smu = match Smu::open() {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };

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
    let force = parse_force_flag(args);
    require_admin();
    check_cpu(force);
    let smu = match Smu::open() {
        Ok(smu) => smu,
        Err(err) => fail(&err.to_string()),
    };
    if let Err(err) = smu.reset_all_offsets() {
        fail(&err.to_string());
    }
    println!("All offsets reset to 0");

    let path = config::config_path();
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
    println!("CPU:        {} [{}]", info.description(), info.support.as_str());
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
    let startup = match autostart::query_state() {
        autostart::TaskState::Installed => format!("task '{}' installed", autostart::TASK_NAME),
        autostart::TaskState::Missing => "no startup task".to_string(),
        autostart::TaskState::Unknown(err) => {
            format!("unknown ({err}) - run elevated to query the task")
        }
    };
    println!("Startup:    {startup}");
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

fn cmd_autostart(args: &[String]) {
    let action = args.first().map(String::as_str).unwrap_or("");
    match action {
        "status" => {
            if autostart::is_installed() {
                println!("Startup task '{}' is installed", autostart::TASK_NAME);
            } else {
                println!("Startup task '{}' is not installed", autostart::TASK_NAME);
            }
        }
        "install" => {
            require_admin();
            let exe = match std::env::current_exe() {
                Ok(exe) => exe,
                Err(err) => fail(&format!("cannot locate own executable: {err}")),
            };
            match autostart::install(&exe) {
                Ok(()) => println!(
                    "Startup task '{}' installed (runs '{}' apply as SYSTEM at boot)",
                    autostart::TASK_NAME,
                    exe.display()
                ),
                Err(err) => fail(&err),
            }
        }
        "remove" => {
            require_admin();
            match autostart::remove() {
                Ok(()) => println!("Startup task '{}' removed", autostart::TASK_NAME),
                Err(err) => fail(&err),
            }
        }
        _ => fail("usage: ryzen-undervolt autostart <install|remove|status>"),
    }
}

fn print_help() {
    println!(
        "ryzen-undervolt {VERSION}
Minimal Ryzen Curve Optimizer undervolting tool for Windows (PawnIO + SMU)

USAGE:
  ryzen-undervolt set <offset> [-c <cores>] [--force]   Apply and save an offset
  ryzen-undervolt apply [--force]                       Apply the saved config
  ryzen-undervolt list [--force]                        Read current offsets from the SMU
  ryzen-undervolt reset [--force]                       Reset offsets to 0 and remove saved config
  ryzen-undervolt show                                  Show the saved config
  ryzen-undervolt info                                  Show CPU, config and startup-task status
  ryzen-undervolt autostart <install|remove|status>     Manage the boot task (runs 'apply' as SYSTEM)
  ryzen-undervolt --version

Options:
  -c, --cores <n>   Number of physical cores to apply the offset to (default: all detected)
  --force           Skip the CPU support check and the aggressive value warning
  -h, --help        Show this help

The offset is in Curve Optimizer steps (labelled mV): negative values undervolt, e.g. -30.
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
        other => fail(&format!("unknown command: {other} (try --help)")),
    }
}
