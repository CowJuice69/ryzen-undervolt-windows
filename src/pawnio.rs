//! Minimal PawnIO client.
//!
//! Talks directly to the PawnIO device with `DeviceIoControl` (the same
//! interface used by UXTU/ZenStates), loads the signed `RyzenSMU.bin` module
//! and executes exported functions from it.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

use crate::error::{describe_win32, Error};
use crate::win::to_wide;

const DEVICE_TYPE: u32 = 41394;
const fn ctl_code(function: u32) -> u32 {
    // METHOD_BUFFERED (0) | FILE_ANY_ACCESS (0)
    (DEVICE_TYPE << 16) | (function << 2)
}
const IOCTL_LOAD_BINARY: u32 = ctl_code(0x821);
const IOCTL_EXECUTE_FN: u32 = ctl_code(0x841);

const PCI_MUTEX_NAME: &str = "Global\\Access_PCI";
const PCI_MUTEX_TIMEOUT_MS: u32 = 2000;

/// Signed RyzenSMU module from PawnIO.Modules 0.2.12 (LGPL-2.1-or-later).
pub const RYZEN_SMU_MODULE: &[u8] = include_bytes!("../modules/RyzenSMU.bin");

fn open_device() -> Result<HANDLE, Error> {
    let paths = ["\\\\?\\GLOBALROOT\\Device\\PawnIO", "\\\\.\\PawnIO"];
    let mut last_error = 0;
    for path in paths {
        let wide = to_wide(path);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if !handle.is_null() && handle != (-1isize as HANDLE) {
            return Ok(handle);
        }
        last_error = unsafe { GetLastError() };
    }
    Err(Error::DeviceOpen(last_error))
}

pub struct PawnIo {
    device: HANDLE,
    pci_mutex: HANDLE,
}

// The Win32 handles are owned by this struct and can be used from any thread.
unsafe impl Send for PawnIo {}

impl PawnIo {
    pub fn open() -> Result<Self, Error> {
        let device = open_device()?;
        let mut pawn = PawnIo {
            device,
            pci_mutex: null_mut(),
        };
        pawn.load_module(RYZEN_SMU_MODULE)?;

        let name = to_wide(PCI_MUTEX_NAME);
        pawn.pci_mutex = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        Ok(pawn)
    }

    fn load_module(&self, blob: &[u8]) -> Result<(), Error> {
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                self.device,
                IOCTL_LOAD_BINARY,
                blob.as_ptr() as *const c_void,
                blob.len() as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(Error::PawnIo(format!(
                "failed to load RyzenSMU module: {}",
                describe_win32(code)
            )));
        }
        Ok(())
    }

    /// Execute a function exported by the loaded PawnIO module.
    pub fn execute(&self, name: &str, input: &[u64], out_len: usize) -> Result<Vec<u64>, Error> {
        if name.len() >= 32 {
            return Err(Error::PawnIo(format!("function name too long: {name}")));
        }

        let mut request = vec![0u8; 32 + input.len() * 8];
        request[..name.len()].copy_from_slice(name.as_bytes());
        for (index, value) in input.iter().enumerate() {
            let start = 32 + index * 8;
            request[start..start + 8].copy_from_slice(&value.to_le_bytes());
        }

        let mut output = vec![0u64; out_len];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                self.device,
                IOCTL_EXECUTE_FN,
                request.as_ptr() as *const c_void,
                request.len() as u32,
                output.as_mut_ptr() as *mut c_void,
                (output.len() * 8) as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(Error::PawnIo(format!(
                "{name} failed: {}",
                describe_win32(code)
            )));
        }
        output.truncate(returned as usize / 8);
        Ok(output)
    }

    /// Runs `f` while holding the global `Access_PCI` mutex shared with other
    /// hardware tuning tools (UXTU, ZenStates, Ryzen Master helpers, ...).
    pub fn with_pci_lock<T>(&self, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        if self.pci_mutex.is_null() {
            return f();
        }
        let wait = unsafe { WaitForSingleObject(self.pci_mutex, PCI_MUTEX_TIMEOUT_MS) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            return Err(Error::PawnIo(
                "timed out waiting for the global PCI access mutex (another tuning tool is busy)"
                    .to_string(),
            ));
        }
        let result = f();
        unsafe {
            ReleaseMutex(self.pci_mutex);
        }
        result
    }
}

impl Drop for PawnIo {
    fn drop(&mut self) {
        unsafe {
            if !self.device.is_null() {
                CloseHandle(self.device);
            }
            if !self.pci_mutex.is_null() {
                CloseHandle(self.pci_mutex);
            }
        }
    }
}
