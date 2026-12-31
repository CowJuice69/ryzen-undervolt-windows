//! Windows startup tasks (Task Scheduler) that run `ryzen-undervolt apply` as
//! SYSTEM after a boot and after sleep/hibernation.
//!
//! The tasks run a copy in Program Files: a task running as SYSTEM must not
//! start an executable from a folder (such as Downloads) that any program can
//! write to. The task definitions are written as XML next to that copy (never
//! in TEMP) and removed again right after `schtasks` has read them.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "ryzen-undervolt";
pub const RESUME_TASK_NAME: &str = "ryzen-undervolt-resume";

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

fn is_missing_text(err: &str) -> bool {
    let lower = err.to_lowercase();
    lower.contains("cannot find") || lower.contains("does not exist")
}

/// Task definitions live in `%SystemRoot%\System32\Tasks\<name>`. `Ok(())` means
/// the file exists; `Err(kind)` carries the metadata error kind.
fn probe_task_file(name: &str) -> Result<(), std::io::ErrorKind> {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let path = root.join("System32").join("Tasks").join(name);
    match std::fs::metadata(path) {
        Ok(_) => Ok(()),
        Err(err) => Err(err.kind()),
    }
}

/// Decide whether a failed `schtasks` call means the task does not exist.
/// The English text is a positive signal, but `schtasks` is localized, so the
/// task definition file is the language-independent check: only `NotFound`
/// counts as missing; an existing file, `PermissionDenied` or any other error
/// does not.
fn task_is_missing(stderr: &str, task_file: Result<(), std::io::ErrorKind>) -> bool {
    is_missing_text(stderr) || matches!(task_file, Err(std::io::ErrorKind::NotFound))
}

fn query_named(name: &str) -> TaskState {
    match schtasks(&["/Query", "/TN", name]) {
        Ok(out) if out.status.success() => TaskState::Installed,
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if task_is_missing(&err, probe_task_file(name)) {
                TaskState::Missing
            } else {
                TaskState::Unknown(err)
            }
        }
        Err(err) => TaskState::Unknown(err),
    }
}

/// Query the boot task state. An elevated process can always query it;
/// non-elevated processes may get "Access is denied" for a task that exists.
pub fn query_state() -> TaskState {
    query_named(TASK_NAME)
}

/// Query the resume (sleep/hibernation) task state.
pub fn query_resume_state() -> TaskState {
    query_named(RESUME_TASK_NAME)
}

pub fn is_installed() -> bool {
    matches!(query_state(), TaskState::Installed)
}

fn is_resume_installed() -> bool {
    matches!(query_resume_state(), TaskState::Installed)
}

/// Admin-only location of the executable started by the tasks.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskKind {
    Boot,
    Resume,
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Event subscription for a System-channel event from `provider` with `event_id`.
fn event_subscription(provider: &str, event_id: u32) -> String {
    format!(
        "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">*[System[Provider[@Name='{provider}'] and EventID={event_id}]]</Select></Query></QueryList>"
    )
}

/// Pure task-definition generator. The command path is XML-escaped.
fn task_xml(kind: TaskKind, command: &Path) -> String {
    let (description, arguments, event) = match kind {
        TaskKind::Boot => (
            "Re-apply the saved Ryzen Curve Optimizer offset as SYSTEM at Windows startup, including Fast Startup.",
            "apply --boot",
            Some(("Microsoft-Windows-Kernel-Boot", 27)),
        ),
        TaskKind::Resume => (
            "Re-apply the saved Ryzen Curve Optimizer offset as SYSTEM after sleep or hibernation.",
            "apply --resume",
            Some(("Microsoft-Windows-Power-Troubleshooter", 1)),
        ),
    };
    let mut triggers = String::new();
    if kind == TaskKind::Boot {
        triggers.push_str("    <BootTrigger>\n      <Enabled>true</Enabled>\n    </BootTrigger>\n");
    }
    if let Some((provider, event_id)) = event {
        let subscription = xml_escape(&event_subscription(provider, event_id));
        triggers.push_str(&format!(
            "    <EventTrigger>\n      <Enabled>true</Enabled>\n      <Subscription>{subscription}</Subscription>\n    </EventTrigger>\n"
        ));
    }
    let command = xml_escape(&command.display().to_string());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
  <RegistrationInfo>\n\
    <Description>{description}</Description>\n\
  </RegistrationInfo>\n\
  <Triggers>\n\
{triggers}\
  </Triggers>\n\
  <Principals>\n\
    <Principal id=\"Author\">\n\
      <UserId>S-1-5-18</UserId>\n\
      <RunLevel>HighestAvailable</RunLevel>\n\
    </Principal>\n\
  </Principals>\n\
  <Settings>\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
    <ExecutionTimeLimit>PT10M</ExecutionTimeLimit>\n\
    <Enabled>true</Enabled>\n\
  </Settings>\n\
  <Actions Context=\"Author\">\n\
    <Exec>\n\
      <Command>{command}</Command>\n\
      <Arguments>{arguments}</Arguments>\n\
    </Exec>\n\
  </Actions>\n\
</Task>\n"
    )
}

/// Encode task XML as UTF-16LE with a byte-order mark, as Task Scheduler expects.
fn encode_utf16le_xml(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn task_xml_path(name: &str) -> PathBuf {
    installed_cli_path().with_file_name(format!("{name}.xml"))
}

/// Write the task XML next to the installed CLI (an admin-only folder), import
/// it with `schtasks`, and remove the file again even when import fails.
fn create_task(name: &str, xml: &[u8]) -> Result<(), String> {
    let path = task_xml_path(name);
    let result = (|| -> Result<(), String> {
        std::fs::write(&path, xml)
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
        let path_str = path
            .to_str()
            .ok_or_else(|| format!("task XML path is not valid UTF-8: {}", path.display()))?;
        let out = schtasks(&["/Create", "/F", "/TN", name, "/XML", path_str])?;
        if out.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("schtasks exited with {}", out.status)
        } else {
            format!("schtasks failed: {err}")
        })
    })();
    let _ = std::fs::remove_file(&path);
    result
}

fn refresh_needed(boot_installed: bool, resume_installed: bool, copy_matches: bool) -> bool {
    if !boot_installed && !resume_installed {
        return false;
    }
    !boot_installed || !resume_installed || !copy_matches
}

/// Move tasks created by older versions to Program Files, update the copy in
/// step with `cli_exe`, and upgrade installations that lack the resume task or
/// still use the old task definition. Does nothing when no task is installed.
pub fn refresh(cli_exe: &Path) -> Result<(), String> {
    if !cli_exe.exists() {
        return Ok(());
    }
    let boot_installed = matches!(query_state(), TaskState::Installed);
    let resume_installed = is_resume_installed();
    let copy_matches = same_contents(cli_exe, &installed_cli_path());
    if refresh_needed(boot_installed, resume_installed, copy_matches) {
        install(cli_exe)
    } else {
        Ok(())
    }
}

pub fn install(cli_exe: &Path) -> Result<(), String> {
    let target = installed_cli_path();
    copy_cli(cli_exe, &target)?;
    let boot_xml = encode_utf16le_xml(&task_xml(TaskKind::Boot, &target));
    create_task(TASK_NAME, &boot_xml)
        .map_err(|err| format!("failed to create task '{TASK_NAME}': {err}"))?;
    let resume_xml = encode_utf16le_xml(&task_xml(TaskKind::Resume, &target));
    create_task(RESUME_TASK_NAME, &resume_xml).map_err(|err| {
        format!(
            "startup task '{TASK_NAME}' was created, but creating task '{RESUME_TASK_NAME}' failed: {err}"
        )
    })?;
    Ok(())
}

fn delete_task(name: &str) -> Result<(), String> {
    let out = schtasks(&["/Delete", "/TN", name, "/F"])?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if task_is_missing(&err, probe_task_file(name)) {
        Ok(())
    } else {
        Err(format!("failed to delete task '{name}': {err}"))
    }
}

pub fn remove() -> Result<(), String> {
    let mut errors = Vec::new();
    for name in [TASK_NAME, RESUME_TASK_NAME] {
        if let Err(err) = delete_task(name) {
            errors.push(err);
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    for name in [TASK_NAME, RESUME_TASK_NAME] {
        let _ = std::fs::remove_file(task_xml_path(name));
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

    const CLI: &str = r"C:\Program Files\ryzen-undervolt\ryzen-undervolt.exe";

    fn decoded_utf16le(bytes: &[u8]) -> String {
        assert_eq!(&bytes[..2], &[0xFF, 0xFE], "missing UTF-16LE BOM");
        assert_eq!((bytes.len() - 2) % 2, 0, "odd UTF-16 byte count");
        let (pairs, remainder) = bytes[2..].as_chunks::<2>();
        assert!(remainder.is_empty());
        let units: Vec<u16> = pairs
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn boot_task_xml_has_boot_and_fast_startup_triggers() {
        let xml = task_xml(TaskKind::Boot, Path::new(CLI));
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-16\"?>"));
        assert!(xml.contains("<BootTrigger>"));
        assert!(xml.contains("Microsoft-Windows-Kernel-Boot"));
        assert!(xml.contains("EventID=27"));
        // The subscription is escaped inside the XML element text.
        assert!(xml.contains("&lt;Select Path=&quot;System&quot;&gt;"));
        assert!(xml.contains("&lt;Query Id=&quot;0&quot; Path=&quot;System&quot;&gt;"));
        assert_eq!(xml.matches("<EventTrigger>").count(), 1);
        assert_eq!(xml.matches("<BootTrigger>").count(), 1);
        assert!(!xml.contains("Power-Troubleshooter"));
        assert!(xml.contains("<Command>C:\\Program Files\\ryzen-undervolt\\ryzen-undervolt.exe</Command>"));
        assert!(xml.contains("<Arguments>apply --boot</Arguments>"));
        assert!(!xml.contains("apply --resume"));
    }

    #[test]
    fn resume_task_xml_has_power_troubleshooter_trigger() {
        let xml = task_xml(TaskKind::Resume, Path::new(CLI));
        assert!(xml.contains("Microsoft-Windows-Power-Troubleshooter"));
        assert!(xml.contains("EventID=1"));
        assert!(xml.contains("&lt;Select Path=&quot;System&quot;&gt;"));
        assert!(xml.contains("&lt;Query Id=&quot;0&quot; Path=&quot;System&quot;&gt;"));
        assert_eq!(xml.matches("<EventTrigger>").count(), 1);
        assert!(!xml.contains("<BootTrigger>"));
        assert!(!xml.contains("Kernel-Boot"));
        assert!(xml.contains("<Command>C:\\Program Files\\ryzen-undervolt\\ryzen-undervolt.exe</Command>"));
        assert!(xml.contains("<Arguments>apply --resume</Arguments>"));
        assert!(!xml.contains("apply --boot"));
    }

    #[test]
    fn task_xml_sets_system_principal_and_task_settings() {
        for kind in [TaskKind::Boot, TaskKind::Resume] {
            let xml = task_xml(kind, Path::new(CLI));
            assert!(xml.contains("<UserId>S-1-5-18</UserId>"));
            assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
            assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
            assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
            assert!(xml.contains("<ExecutionTimeLimit>PT10M</ExecutionTimeLimit>"));
            assert!(xml.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
            assert!(xml.contains("<Actions Context=\"Author\">"));
        }
    }

    #[test]
    fn task_xml_escapes_the_command_path() {
        let awkward = Path::new("C:\\Program Files\\A & B <x> \"q\" 's'\\ryzen-undervolt.exe");
        let xml = task_xml(TaskKind::Boot, awkward);
        let command = xml
            .split("<Command>")
            .nth(1)
            .and_then(|rest| rest.split("</Command>").next())
            .unwrap();
        assert_eq!(
            command,
            "C:\\Program Files\\A &amp; B &lt;x&gt; &quot;q&quot; &apos;s&apos;\\ryzen-undervolt.exe"
        );
        assert!(!command.contains('<'));
        assert!(!command.contains('>'));
        assert!(!command.contains('"'));
    }

    #[test]
    fn task_xml_encodes_as_utf16le_with_bom() {
        for kind in [TaskKind::Boot, TaskKind::Resume] {
            let xml = task_xml(kind, Path::new(CLI));
            let bytes = encode_utf16le_xml(&xml);
            assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
            assert_eq!(bytes.len(), 2 + xml.encode_utf16().count() * 2);
            assert_eq!(decoded_utf16le(&bytes), xml);
            // Every ASCII character is stored low byte first.
            assert_eq!(&bytes[2..6], &[b'<', 0, b'?', 0]);
        }
    }

    #[test]
    fn task_is_missing_uses_text_and_task_file_probe() {
        use std::io::ErrorKind;
        // English schtasks messages are a positive signal.
        assert!(task_is_missing(
            "ERROR: The system cannot find the file specified.",
            Err(ErrorKind::PermissionDenied)
        ));
        assert!(task_is_missing(
            "ERROR: The specified task does not exist.",
            Ok(())
        ));
        // Foreign text with no task file: missing regardless of language.
        assert!(task_is_missing(
            "FEHLER: Die Datei wurde nicht gefunden.",
            Err(ErrorKind::NotFound)
        ));
        // Foreign text but the task file exists, or cannot be inspected:
        // not missing, so the caller reports/keeps the error.
        assert!(!task_is_missing(
            "FEHLER: Zugriff verweigert.",
            Ok(())
        ));
        assert!(!task_is_missing(
            "FEHLER: Zugriff verweigert.",
            Err(ErrorKind::PermissionDenied)
        ));
        assert!(!task_is_missing(
            "FEHLER: Zugriff verweigert.",
            Err(ErrorKind::Other)
        ));
    }

    #[test]
    fn refresh_needed_upgrades_incomplete_or_outdated_installations() {
        // Nothing installed: leave it alone.
        assert!(!refresh_needed(false, false, false));
        assert!(!refresh_needed(false, false, true));
        // Completely installed and up to date: nothing to do.
        assert!(!refresh_needed(true, true, true));
        // Main task only (old installation without the resume task).
        assert!(refresh_needed(true, false, true));
        // Resume task only.
        assert!(refresh_needed(false, true, true));
        // Installed CLI differs from the running CLI.
        assert!(refresh_needed(true, true, false));
        assert!(refresh_needed(true, false, false));
        assert!(refresh_needed(false, true, false));
    }
}
