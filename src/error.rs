use std::fmt;

#[derive(Debug)]
pub enum Error {
    AdminRequired,
    PawnIo(String),
    DeviceOpen(u32),
    Smu(String),
    Config(String),
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::AdminRequired => f.write_str("administrator privileges are required"),
            Error::PawnIo(msg) => write!(f, "PawnIO error: {msg}"),
            Error::DeviceOpen(code) => write!(f, "cannot open PawnIO device: {}", describe_win32(*code)),
            Error::Smu(msg) => write!(f, "SMU error: {msg}"),
            Error::Config(msg) => write!(f, "config error: {msg}"),
            Error::Unsupported(msg) => write!(f, "{msg}"),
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
        1 => "the SMU rejected the command (invalid function / unknown command)",
        2 | 3 => "PawnIO device not found - is PawnIO installed?",
        5 => "access denied - run as administrator",
        31 => "the SMU rejected the command or it failed",
        50 => "operation not supported",
        87 => "invalid argument",
        170 => "device busy - another tuning tool may be running",
        _ => "unexpected error",
    };
    format!("{text} (code {code})")
}
