//! Windows startup task (Task Scheduler) that runs `ryzen-undervolt apply` as
//! SYSTEM at boot.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "ryzen-undervolt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskState {
    Installed,
    Missing,
    /// The task cannot be queried from the current process (for example
    /// "Access is denied" for a non-elevated process).
    Unknown(String),
}

fn schtasks_exe() -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(root).join("System32").join("schtasks.exe");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("schtasks.exe")
}

fn schtasks(args: &[&str]) -> Result<Output, String> {
    Command::new(schtasks_exe())
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("failed to run schtasks: {err}"))
}

/// Query the startup task state. An elevated process can always query it;
/// non-elevated processes may get "Access is denied" for a task that exists.
pub fn query_state() -> TaskState {
    match schtasks(&["/Query", "/TN", TASK_NAME]) {
        Ok(out) if out.status.success() => TaskState::Installed,
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let lower = err.to_lowercase();
            if lower.contains("cannot find") || lower.contains("does not exist") {
                TaskState::Missing
            } else {
                TaskState::Unknown(err)
            }
        }
        Err(err) => TaskState::Unknown(err),
    }
}

pub fn is_installed() -> bool {
    matches!(query_state(), TaskState::Installed)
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
