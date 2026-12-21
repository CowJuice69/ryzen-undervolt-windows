use std::fmt;

use crate::smu::status_name;

#[derive(Debug)]
pub enum Error {
    PawnIo(String),
    DeviceOpen(u32),
    Smu(String),
    SmuRejected {
        mailbox: &'static str,
        opcode: u32,
        status: u32,
    },
    Config(String),
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::PawnIo(msg) => write!(f, "PawnIO error: {msg}"),
            Error::DeviceOpen(code) => write!(f, "cannot open PawnIO device: {}", describe_win32(*code)),
            Error::Smu(msg) => write!(f, "SMU error: {msg}"),
            Error::SmuRejected {
                mailbox,
                opcode,
                status,
            } => write!(
                f,
                "SMU command 0x{opcode:02X} on {mailbox} failed: {} (0x{status:02X})",
                status_name(*status)
            ),
            Error::Config(msg) => write!(f, "config error: {msg}"),
            Error::Unsupported(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Config(err.to_string())
    }
}

/// Human readable description for the Win32/NTSTATUS codes PawnIO surfaces.
pub fn describe_win32(code: u32) -> String {
    let text = match code {
        1 => "the driver rejected the request (invalid function or unsupported call)",
        2 | 3 => "PawnIO device not found - is PawnIO installed?",
        5 => "access denied - run as administrator",
        31 => "the driver reported a general failure",
        50 => "operation not supported",
        87 => "invalid argument",
        170 => "device busy - another tuning tool may be running",
        _ => "unexpected error",
    };
    format!("{text} (code {code})")
}
