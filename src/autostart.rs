//! Windows startup task (Task Scheduler) that runs `ryzen-undervolt apply` as
//! SYSTEM at boot.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Output};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "ryzen-undervolt";

fn schtasks_exe() -> std::path::PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = std::path::PathBuf::from(root).join("System32").join("schtasks.exe");
        if candidate.exists() {
            return candidate;
        }
    }
    std::path::PathBuf::from("schtasks.exe")
}

fn schtasks(args: &[&str]) -> Result<Output, String> {
    Command::new(schtasks_exe())
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("failed to run schtasks: {err}"))
}

pub fn is_installed() -> bool {
    schtasks(&["/Query", "/TN", TASK_NAME])
        .map(|out| out.status.success())
        .unwrap_or(false)
}

pub fn install(cli_exe: &Path) -> Result<(), String> {
    let task_run = format!("\"{}\" apply", cli_exe.display());
    let out = schtasks(&[
        "/Create",
        "/F",
        "/TN",
        TASK_NAME,
        "/TR",
        &task_run,
        "/SC",
        "ONSTART",
        "/RU",
        "SYSTEM",
        "/RL",
        "HIGHEST",
    ])?;
    if !out.status.success() {
        return Err(format!(
            "schtasks failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

pub fn remove() -> Result<(), String> {
    if !is_installed() {
        return Ok(());
    }
    let out = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"])?;
    if !out.status.success() {
        return Err(format!(
            "schtasks failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}
