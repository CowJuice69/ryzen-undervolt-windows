//! Windows startup task (Task Scheduler) that runs `ryzen-undervolt apply` as
//! SYSTEM at boot.
//!
//! The task runs a copy in Program Files: a task running as SYSTEM must not start
//! an executable from a folder (such as Downloads) that any program can write to.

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

/// Admin-only location of the executable started by the task.
pub fn installed_cli_path() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("ryzen-undervolt")
        .join("ryzen-undervolt.exe")
}

fn same_contents(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

fn copy_cli(source: &Path, target: &Path) -> Result<(), String> {
    if same_contents(source, target) {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    std::fs::copy(source, target)
        .map(|_| ())
        .map_err(|err| format!("cannot copy to {}: {err}", target.display()))
}

/// Move tasks created by older versions to Program Files and keep the copy in
/// step with `cli_exe`. Does nothing when the task is not installed.
pub fn refresh(cli_exe: &Path) -> Result<(), String> {
    if !cli_exe.exists() || same_contents(cli_exe, &installed_cli_path()) || !is_installed() {
        return Ok(());
    }
    install(cli_exe)
}

pub fn install(cli_exe: &Path) -> Result<(), String> {
    let target = installed_cli_path();
    copy_cli(cli_exe, &target)?;
    let task_run = format!("\"{}\" apply --boot", target.display());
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
    // Best effort: the copy cannot be deleted while it is running.
    let target = installed_cli_path();
    let _ = std::fs::remove_file(&target);
    if let Some(parent) = target.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_creates_and_updates_the_target() {
        let dir = std::env::temp_dir().join(format!("ryzen-undervolt-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.exe");
        let target = dir.join("installed").join("cli.exe");

        std::fs::write(&source, b"one").unwrap();
        copy_cli(&source, &target).unwrap();
        assert!(same_contents(&source, &target));

        std::fs::write(&source, b"two").unwrap();
        assert!(!same_contents(&source, &target));
        copy_cli(&source, &target).unwrap();
        assert!(same_contents(&source, &target));

        // Installing from the installed copy itself must not truncate it.
        copy_cli(&target, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"two");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
