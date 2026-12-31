//! Small Win32 helpers: elevation checks, relaunch-as-admin and message boxes.

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};

pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Calls a Win32 directory query (never an environment variable) and returns
/// the resulting absolute directory path.
fn query_system_directory(
    mut query: impl FnMut(*mut u16, u32) -> u32,
) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 260];
    loop {
        let len = query(buffer.as_mut_ptr(), buffer.len() as u32) as usize;
        if len == 0 {
            return None;
        }
        if len < buffer.len() {
            return Some(PathBuf::from(OsString::from_wide(&buffer[..len])));
        }
        buffer.resize(len + 1, 0);
    }
}

/// Absolute Windows directory from `GetWindowsDirectoryW`.
pub fn windows_directory() -> Option<PathBuf> {
    query_system_directory(|buffer, len| unsafe { GetWindowsDirectoryW(buffer, len) })
}

/// Absolute `System32\<name>` path from `GetSystemDirectoryW`, safe to pass to
/// `Command::new` from an elevated process instead of a bare executable name.
pub fn system32_exe(name: &str) -> Option<PathBuf> {
    query_system_directory(|buffer, len| unsafe { GetSystemDirectoryW(buffer, len) })
        .map(|dir| dir.join(name))
}

/// Returns true when the current process runs with an elevated (administrator) token.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Tries to relaunch the current executable with the "runas" verb (UAC prompt).
/// Returns true when the elevated process was started.
pub fn relaunch_elevated() -> bool {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(_) => return false,
    };
    let verb = to_wide("runas");
    let file = to_wide(&exe.to_string_lossy());
    unsafe {
        let result = ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        (result as isize) > 32
    }
}

pub fn message_box(title: &str, text: &str) {
    let title_w = to_wide(title);
    let text_w = to_wide(text);
    unsafe {
        MessageBoxW(
            null_mut(),
            text_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
