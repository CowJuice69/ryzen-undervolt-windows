//! Update notice: compares the running version with GitHub Releases.
//!
//! The only network access lives in `winhttp_get()`, called by
//! `check_for_update()`. The CLI uses it only for the explicit `check-update`
//! command; the GUI calls it once on a background thread at startup unless the
//! user turned the check off in `settings.conf`. This module only reports a
//! newer version and its release page link: it never downloads or installs.

use std::cmp::Ordering;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

use crate::config;
use crate::win::{to_wide, windows_directory};

pub const REPOSITORY: &str = "CowJuice69/ryzen-undervolt-windows";
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/CowJuice69/ryzen-undervolt-windows/releases?per_page=20";
pub const RELEASE_PAGE_BASE: &str =
    "https://github.com/CowJuice69/ryzen-undervolt-windows/releases/tag/";
/// Generic client name; no user, machine or install data is sent.
pub const USER_AGENT: &str = "ryzen-undervolt-update-check";
pub const MAX_RESPONSE_BYTES: usize = 512 * 1024;
pub const TIMEOUT_MS: i32 = 5_000;
const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/CowJuice69/ryzen-undervolt-windows/releases?per_page=20";
const SETTINGS_FILE_NAME: &str = "settings.conf";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    InvalidResponse,
    TooLarge,
    Http(u32),
    TimedOut,
    Network(String),
    InvalidCurrentVersion,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::InvalidResponse => write!(f, "GitHub returned an invalid response"),
            UpdateError::TooLarge => {
                write!(f, "response is larger than {MAX_RESPONSE_BYTES} bytes")
            }
            UpdateError::Http(status) => write!(f, "GitHub returned HTTP {status}"),
            UpdateError::TimedOut => write!(f, "the request timed out after 5 seconds"),
            UpdateError::Network(detail) => write!(f, "network error: {detail}"),
            UpdateError::InvalidCurrentVersion => write!(f, "cannot parse the current version"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Strict Semantic Versioning 2.0.0 value (a leading `v` is accepted in tags).
/// Build metadata is validated but ignored for ordering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    major: String,
    minor: String,
    patch: String,
    pre: Vec<PreId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Numeric(String),
    Alpha(String),
}

impl Version {
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            f.write_str("-")?;
            for (index, id) in self.pre.iter().enumerate() {
                if index > 0 {
                    f.write_str(".")?;
                }
                match id {
                    PreId::Numeric(text) | PreId::Alpha(text) => f.write_str(text)?,
                }
            }
        }
        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        cmp_numeric(&self.major, &other.major)
            .then_with(|| cmp_numeric(&self.minor, &other.minor))
            .then_with(|| cmp_numeric(&self.patch, &other.patch))
            .then_with(|| cmp_prerelease(&self.pre, &other.pre))
    }
}

/// Compares canonical decimal strings without converting them to fixed-size ints.
fn cmp_numeric(left: &str, right: &str) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn cmp_prerelease(left: &[PreId], right: &[PreId]) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    for (l, r) in left.iter().zip(right.iter()) {
        let ordering = match (l, r) {
            (PreId::Numeric(a), PreId::Numeric(b)) => cmp_numeric(a, b),
            (PreId::Numeric(_), PreId::Alpha(_)) => Ordering::Less,
            (PreId::Alpha(_), PreId::Numeric(_)) => Ordering::Greater,
            (PreId::Alpha(a), PreId::Alpha(b)) => a.as_bytes().cmp(b.as_bytes()),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

fn valid_identifier(text: &str, allow_leading_zero: bool) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && (allow_leading_zero
            || !text.bytes().all(|b| b.is_ascii_digit())
            || text == "0"
            || !text.starts_with('0'))
}

fn valid_numeric_part(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'))
}

/// Parses a release tag strictly. Returns `None` for anything that is not a
/// clean SemVer tag, so untrusted tag text is never used unchecked.
pub fn parse_version(tag: &str) -> Option<Version> {
    if tag.is_empty() || tag.len() > 128 || !tag.is_ascii() {
        return None;
    }
    let trimmed = tag.strip_prefix('v').unwrap_or(tag);

    let (without_build, build) = match trimmed.split_once('+') {
        Some((core, build)) => (core, Some(build)),
        None => (trimmed, None),
    };
    if let Some(build) = build {
        if build.is_empty()
            || !build
                .split('.')
                .all(|identifier| valid_identifier(identifier, true))
        {
            return None;
        }
    }

    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };

    let mut parts = core.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    let patch = parts.next()?;
    if parts.next().is_some()
        || !valid_numeric_part(major)
        || !valid_numeric_part(minor)
        || !valid_numeric_part(patch)
    {
        return None;
    }

    let pre = match prerelease {
        None => Vec::new(),
        Some(pre) => {
            if pre.is_empty() {
                return None;
            }
            let mut identifiers = Vec::new();
            for identifier in pre.split('.') {
                if !valid_identifier(identifier, false) {
                    return None;
                }
                if identifier.bytes().all(|b| b.is_ascii_digit()) {
                    identifiers.push(PreId::Numeric(identifier.to_string()));
                } else {
                    identifiers.push(PreId::Alpha(identifier.to_string()));
                }
            }
            identifiers
        }
    };

    Some(Version {
        major: major.to_string(),
        minor: minor.to_string(),
        patch: patch.to_string(),
        pre,
    })
}

/// The running version from `Cargo.toml` (always a strict version).
pub fn current_version() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).expect("crate version must be valid SemVer")
}

/// A newer release that passed validation. Its link is built only from
/// `RELEASE_PAGE_BASE` and the validated tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRelease {
    version: Version,
    tag: String,
    prerelease: bool,
}

impl LatestRelease {
    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn is_prerelease(&self) -> bool {
        self.prerelease
    }

    pub fn label(&self) -> String {
        if self.prerelease {
            format!("{} (pre-release)", self.tag)
        } else {
            self.tag.clone()
        }
    }

    pub fn url(&self) -> String {
        format!("{RELEASE_PAGE_BASE}{}", self.tag)
    }
}

// ---------------------------------------------------------------------------
// Minimal strict JSON parser (no new dependencies)
// ---------------------------------------------------------------------------

const MAX_JSON_DEPTH: usize = 32;

enum Json {
    Null,
    Bool(bool),
    Number,
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

fn field<'a>(fields: &'a [(String, Json)], name: &str) -> Option<&'a Json> {
    fields
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

struct JsonParser<'a> {
    text: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, UpdateError> {
        let mut parser = JsonParser {
            text,
            pos: 0,
            depth: 0,
        };
        parser.skip_ws();
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.text.len() {
            return Err(UpdateError::InvalidResponse);
        }
        Ok(value)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), UpdateError> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(UpdateError::InvalidResponse)
        }
    }

    fn value(&mut self) -> Result<Json, UpdateError> {
        match self.peek().ok_or(UpdateError::InvalidResponse)? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::String(self.string()?)),
            b't' => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            b'-' | b'0'..=b'9' => {
                self.number()?;
                Ok(Json::Number)
            }
            _ => Err(UpdateError::InvalidResponse),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), UpdateError> {
        if self.text[self.pos..].starts_with(word) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(UpdateError::InvalidResponse)
        }
    }

    fn enter(&mut self) -> Result<(), UpdateError> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(UpdateError::InvalidResponse);
        }
        Ok(())
    }

    fn object(&mut self) -> Result<Json, UpdateError> {
        self.enter()?;
        self.pos += 1;
        self.skip_ws();
        let mut fields = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(UpdateError::InvalidResponse);
            }
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.skip_ws();
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(UpdateError::InvalidResponse),
            }
        }
    }

    fn array(&mut self) -> Result<Json, UpdateError> {
        self.enter()?;
        self.pos += 1;
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(UpdateError::InvalidResponse),
            }
        }
    }

    fn string(&mut self) -> Result<String, UpdateError> {
        self.expect(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = *self
                .text
                .as_bytes()
                .get(self.pos)
                .ok_or(UpdateError::InvalidResponse)?;
            self.pos += 1;
            match byte {
                b'"' => {
                    return String::from_utf8(out).map_err(|_| UpdateError::InvalidResponse);
                }
                b'\\' => {
                    let escape = *self
                        .text
                        .as_bytes()
                        .get(self.pos)
                        .ok_or(UpdateError::InvalidResponse)?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let character = self.unicode_escape()?;
                            let mut buffer = [0u8; 4];
                            out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                        }
                        _ => return Err(UpdateError::InvalidResponse),
                    }
                }
                0x00..=0x1F => return Err(UpdateError::InvalidResponse),
                other => out.push(other),
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char, UpdateError> {
        let first = self.hex4()?;
        let code = if (0xD800..=0xDBFF).contains(&first) {
            if self.text.as_bytes().get(self.pos..self.pos + 2) != Some(b"\\u") {
                return Err(UpdateError::InvalidResponse);
            }
            self.pos += 2;
            let second = self.hex4()?;
            if !(0xDC00..=0xDFFF).contains(&second) {
                return Err(UpdateError::InvalidResponse);
            }
            0x10000 + ((first - 0xD800) as u32) * 0x400 + (second - 0xDC00) as u32
        } else if (0xDC00..=0xDFFF).contains(&first) {
            return Err(UpdateError::InvalidResponse);
        } else {
            first as u32
        };
        char::from_u32(code).ok_or(UpdateError::InvalidResponse)
    }

    fn hex4(&mut self) -> Result<u16, UpdateError> {
        let end = self.pos + 4;
        let digits = self
            .text
            .as_bytes()
            .get(self.pos..end)
            .ok_or(UpdateError::InvalidResponse)?;
        if !digits.iter().all(|b| b.is_ascii_hexdigit()) {
            return Err(UpdateError::InvalidResponse);
        }
        let value = u16::from_str_radix(&self.text[self.pos..end], 16)
            .map_err(|_| UpdateError::InvalidResponse)?;
        self.pos = end;
        Ok(value)
    }

    fn number(&mut self) -> Result<(), UpdateError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(UpdateError::InvalidResponse),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(UpdateError::InvalidResponse);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(UpdateError::InvalidResponse);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(())
    }
}

/// Parses a bounded releases JSON array, ignores drafts and unparsable tags,
/// picks the highest SemVer release (pre-releases included), and returns it
/// only when it is newer than `current`.
pub fn latest_from_json(
    body: &[u8],
    current: &Version,
) -> Result<Option<LatestRelease>, UpdateError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(UpdateError::TooLarge);
    }
    let text = std::str::from_utf8(body).map_err(|_| UpdateError::InvalidResponse)?;
    let root = JsonParser::parse(text)?;
    let Json::Array(items) = root else {
        return Err(UpdateError::InvalidResponse);
    };

    let mut best: Option<LatestRelease> = None;
    for item in &items {
        let Json::Object(fields) = item else {
            continue;
        };
        if matches!(field(fields, "draft"), Some(Json::Bool(true))) {
            continue;
        }
        let Some(Json::String(tag)) = field(fields, "tag_name") else {
            continue;
        };
        let Some(version) = parse_version(tag) else {
            continue;
        };
        let flagged_prerelease = matches!(field(fields, "prerelease"), Some(Json::Bool(true)));
        let candidate = LatestRelease {
            prerelease: version.is_prerelease() || flagged_prerelease,
            version,
            tag: tag.clone(),
        };
        let better = match &best {
            None => true,
            Some(current_best) => {
                candidate.version > current_best.version
                    || (candidate.version == current_best.version
                        && current_best.prerelease
                        && !candidate.prerelease)
            }
        };
        if better {
            best = Some(candidate);
        }
    }

    Ok(best.filter(|release| release.version > *current))
}

// ---------------------------------------------------------------------------
// WinHTTP GET (HTTPS only, bounded time, bounded size, no redirects)
// ---------------------------------------------------------------------------

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn winhttp_error(context: &str) -> UpdateError {
    let code = unsafe { GetLastError() };
    let detail = match code {
        12002 => return UpdateError::TimedOut,
        12007 => "could not resolve api.github.com".to_string(),
        12029 => "could not connect to api.github.com".to_string(),
        12030 => "connection failed".to_string(),
        12175 => "TLS certificate validation failed".to_string(),
        other => format!("{context} (WinHTTP error {other})"),
    };
    UpdateError::Network(detail)
}

fn winhttp_get() -> Result<Vec<u8>, UpdateError> {
    let agent = to_wide(USER_AGENT);
    let session = Handle(unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    });
    if session.0.is_null() {
        return Err(winhttp_error("could not start WinHTTP"));
    }
    // Resolve, connect, send and receive each get a 5 s slice; automatic
    // checks run on a background thread and manual checks report a timeout.
    if unsafe { WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS) } == 0
    {
        return Err(winhttp_error("could not set the WinHTTP timeout"));
    }

    let host = to_wide(API_HOST);
    let connect =
        Handle(unsafe { WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if connect.0.is_null() {
        return Err(winhttp_error("could not prepare the connection"));
    }

    let verb = to_wide("GET");
    let path = to_wide(API_PATH);
    let request = Handle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if request.0.is_null() {
        return Err(winhttp_error("could not create the request"));
    }

    // Never follow redirects: the request must stay on the constant API URL.
    let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    if unsafe {
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &policy as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
    } == 0
    {
        return Err(winhttp_error("could not disable redirects"));
    }
    let features: u32 = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
    if unsafe {
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            &features as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
    } == 0
    {
        return Err(winhttp_error("could not disable redirects and cookies"));
    }

    if unsafe { WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) } == 0 {
        return Err(winhttp_error("request failed"));
    }
    if unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0 {
        return Err(winhttp_error("could not read the response"));
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            null_mut(),
        )
    } == 0
    {
        return Err(winhttp_error("could not read the HTTP status"));
    }
    if status != 200 {
        return Err(UpdateError::Http(status));
    }

    let mut content_length: u32 = 0;
    let mut length_size = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut content_length as *mut u32 as *mut c_void,
            &mut length_size,
            null_mut(),
        )
    } != 0
        && content_length as usize > MAX_RESPONSE_BYTES
    {
        return Err(UpdateError::TooLarge);
    }

    let mut body = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let remaining = MAX_RESPONSE_BYTES - body.len();
        let want = buffer.len().min(remaining + 1);
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr() as *mut c_void,
                want as u32,
                &mut read,
            )
        } == 0
        {
            return Err(winhttp_error("could not read the response body"));
        }
        if read == 0 {
            break;
        }
        if body.len() + read as usize > MAX_RESPONSE_BYTES {
            return Err(UpdateError::TooLarge);
        }
        body.extend_from_slice(&buffer[..read as usize]);
    }
    Ok(body)
}

/// Performs the single HTTPS GET and returns the newer release, if any.
/// No redirects, 5 s timeouts, a 512 KiB response cap and a generic User-Agent.
pub fn check_for_update(current: &Version) -> Result<Option<LatestRelease>, UpdateError> {
    let body = winhttp_get()?;
    latest_from_json(&body, current)
}

// ---------------------------------------------------------------------------
// GUI setting (`settings.conf` next to `config.conf`)
// ---------------------------------------------------------------------------

pub fn settings_path() -> PathBuf {
    config::config_path().with_file_name(SETTINGS_FILE_NAME)
}

/// Defaults to `true` when the file or key is missing, so update checks work
/// out of the box and can be switched off from the GUI.
pub fn load_update_check_setting(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "update-check" {
            return !matches!(value.trim(), "false" | "0" | "off" | "no");
        }
    }
    true
}

pub fn save_update_check_setting(path: &Path, enabled: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    let tmp = path.with_extension("conf.tmp");
    fs::write(&tmp, format!("update-check={enabled}\n"))
        .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("cannot replace {}: {err}", path.display())
    })
}

fn explorer_path_for(windows_dir: &Path) -> PathBuf {
    windows_dir.join("explorer.exe")
}

/// Opens the release page through the absolute `%Windows%\explorer.exe` path
/// (from `GetWindowsDirectoryW`, never from an environment variable or a bare
/// name) so this elevated GUI cannot start a planted executable and does not
/// launch a browser with administrator rights. Only pass URLs built by
/// `LatestRelease::url()` (constant base plus a strictly validated tag).
pub fn open_release_page(url: &str) -> bool {
    if !url.starts_with(RELEASE_PAGE_BASE) {
        return false;
    }
    let Some(windows_dir) = windows_directory() else {
        return false;
    };
    std::process::Command::new(explorer_path_for(&windows_dir))
        .arg(url)
        .spawn()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(tag: &str) -> Version {
        parse_version(tag).unwrap_or_else(|| panic!("valid tag: {tag}"))
    }

    #[test]
    fn parses_strict_tags() {
        assert_eq!(version("v1.2.3").to_string(), "1.2.3");
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        assert_eq!(version("v1.2.3-beta.1").to_string(), "1.2.3-beta.1");
        assert_eq!(version("v1.2.3-beta.1+build.5").to_string(), "1.2.3-beta.1");
        assert!(!version("v1.2.3").is_prerelease());
        assert!(version("v1.2.3-rc.1").is_prerelease());
    }

    #[test]
    fn rejects_non_semver_tags() {
        for tag in [
            "",
            "1.2",
            "v1",
            "v1.2.3.4",
            "v01.2.3",
            "v1.02.3",
            "v1.2.03",
            "V1.2.3",
            "v1.2.3-",
            "v1.2.3-beta..1",
            "v1.2.3-beta.01",
            "v1.2.3+",
            "v1.2.3+bad!",
            "v1.2.3 ",
            " v1.2.3",
            "v1.2.3\n",
            "v1.2.3/../../x",
            "v1.2.3?x=1",
            "release-1.2.3",
            "v1.2.3-01",
            "vv1.2.3",
            "v1.2.3+build..1",
            "v1.2.3-é",
        ] {
            assert!(
                parse_version(tag).is_none(),
                "tag should be rejected: {tag:?}"
            );
        }
        assert!(parse_version(&format!("v{}.0.0", "9".repeat(200))).is_none());
    }

    #[test]
    fn compares_numerically_and_handles_prereleases() {
        assert!(version("v1.10.0") > version("v1.9.0"));
        assert!(version("v1.2.10") > version("v1.2.9"));
        assert!(version("v1.2.0") > version("v1.2.0-beta.1"));
        assert!(version("v1.2.0-rc.1") > version("v1.2.0-beta.11"));
        assert!(version("v1.2.0-beta.11") > version("v1.2.0-beta.2"));
        assert!(version("v1.2.0-beta.2") > version("v1.2.0-beta"));
        assert!(version("v1.2.0-beta") > version("v1.2.0-alpha.1"));
        assert!(version("v1.2.0-alpha.1") > version("v1.2.0-alpha"));
        assert!(version("v1.2.0-alpha") > version("v1.2.0-1"));
        assert_eq!(version("v1.2.3+build.5"), version("v1.2.3"));
        assert!(!version("v1.2.3+build.5").is_prerelease());
    }

    const FIXTURE: &str = r#"[
      {"tag_name":"v1.1.0","name":"old release listed first","draft":false,"prerelease":false,
       "html_url":"http://127.0.0.1/should-never-be-used"},
      {"tag_name":"v1.10.0","name":"1.10.0 is higher than 1.9.0","draft":false,"prerelease":false,
       "html_url":"javascript:alert(1)"},
      {"tag_name":"v1.9.0","draft":false,"prerelease":false},
      {"tag_name":"v9.0.0","draft":true,"prerelease":false},
      {"tag_name":"v99.0.0; rm -rf /","draft":false,"prerelease":false},
      {"tag_name":"v1.10.0-beta.2","draft":false,"prerelease":true}
    ]"#;

    #[test]
    fn picks_highest_version_not_first_item_from_fixture() {
        let latest = latest_from_json(FIXTURE.as_bytes(), &version("1.1.0"))
            .unwrap()
            .expect("newer release");
        assert_eq!(latest.version(), &version("1.10.0"));
        assert_eq!(latest.tag(), "v1.10.0");
        assert!(!latest.is_prerelease());
        assert_eq!(latest.label(), "v1.10.0");
        assert_eq!(
            latest.url(),
            "https://github.com/CowJuice69/ryzen-undervolt-windows/releases/tag/v1.10.0"
        );
        assert!(!latest.url().contains("127.0.0.1"));
        assert!(!latest.url().contains("javascript"));
    }

    #[test]
    fn includes_and_labels_prereleases() {
        let data = r#"[
          {"tag_name":"v1.3.0","draft":false,"prerelease":false},
          {"tag_name":"v1.4.0-beta.1","draft":false,"prerelease":true},
          {"tag_name":"v1.3.9","draft":true,"prerelease":false}
        ]"#;
        let latest = latest_from_json(data.as_bytes(), &version("1.2.0"))
            .unwrap()
            .unwrap();
        assert_eq!(latest.label(), "v1.4.0-beta.1 (pre-release)");
        assert!(latest.is_prerelease());
        assert!(latest.url().ends_with("/releases/tag/v1.4.0-beta.1"));

        let flagged = br#"[{"tag_name":"v2.0.0","draft":false,"prerelease":true}]"#;
        let latest = latest_from_json(flagged, &version("1.1.0"))
            .unwrap()
            .unwrap();
        assert_eq!(latest.label(), "v2.0.0 (pre-release)");
    }

    #[test]
    fn ignores_non_object_items_and_handles_unicode_escapes_in_other_fields() {
        let data = r#"[
          null,
          {"name":"caf\u00e9 \ud83d\ude80","tag_name":"v1.2.0","draft":false,"prerelease":true}
        ]"#;
        let latest = latest_from_json(data.as_bytes(), &version("1.1.0"))
            .unwrap()
            .unwrap();
        assert_eq!(latest.label(), "v1.2.0 (pre-release)");
    }

    #[test]
    fn same_version_prerelease_and_up_to_date_return_none() {
        let data = br#"[{"tag_name":"v1.2.0-beta.1","draft":false,"prerelease":true}]"#;
        assert!(latest_from_json(data, &version("1.2.0")).unwrap().is_none());
        let data = br#"[{"tag_name":"v1.2.0","draft":false,"prerelease":false}]"#;
        assert!(latest_from_json(data, &version("1.2.0")).unwrap().is_none());
        assert!(latest_from_json(b"[]", &version("1.0.0"))
            .unwrap()
            .is_none());
        let data = br#"[{"tag_name":"nope","draft":false},{"tag_name":"v9.0.0","draft":true}]"#;
        assert!(latest_from_json(data, &version("1.0.0")).unwrap().is_none());
    }

    #[test]
    fn rejects_invalid_responses_and_oversized_bodies() {
        assert_eq!(
            latest_from_json(b"not json", &version("1.0.0")).unwrap_err(),
            UpdateError::InvalidResponse
        );
        assert_eq!(
            latest_from_json(b"{}", &version("1.0.0")).unwrap_err(),
            UpdateError::InvalidResponse
        );
        assert_eq!(
            latest_from_json(b"\"text\"", &version("1.0.0")).unwrap_err(),
            UpdateError::InvalidResponse
        );
        assert_eq!(
            latest_from_json(&[0xff, 0xfe], &version("1.0.0")).unwrap_err(),
            UpdateError::InvalidResponse
        );
        let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
        assert_eq!(
            latest_from_json(deep.as_bytes(), &version("1.0.0")).unwrap_err(),
            UpdateError::InvalidResponse
        );
        let mut oversized = vec![b' '; MAX_RESPONSE_BYTES + 1];
        oversized[0] = b'[';
        oversized[MAX_RESPONSE_BYTES] = b']';
        assert_eq!(
            latest_from_json(&oversized, &version("1.0.0")).unwrap_err(),
            UpdateError::TooLarge
        );
    }

    #[test]
    fn errors_have_explanations() {
        assert_eq!(
            UpdateError::Http(403).to_string(),
            "GitHub returned HTTP 403"
        );
        assert_eq!(
            UpdateError::TimedOut.to_string(),
            "the request timed out after 5 seconds"
        );
        assert_eq!(
            UpdateError::TooLarge.to_string(),
            "response is larger than 524288 bytes"
        );
        assert_eq!(
            UpdateError::Network("connection failed".to_string()).to_string(),
            "network error: connection failed"
        );
    }

    #[test]
    fn update_check_setting_defaults_on_and_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "ryzen-undervolt-settings-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.conf");

        assert!(load_update_check_setting(&path));

        save_update_check_setting(&path, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "update-check=false\n");
        assert!(!load_update_check_setting(&path));

        save_update_check_setting(&path, true).unwrap();
        assert!(load_update_check_setting(&path));

        fs::write(&path, "other=1\n").unwrap();
        assert!(load_update_check_setting(&path));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_release_page_only_accepts_the_constant_release_base() {
        assert!(!open_release_page("https://example.invalid/"));
        assert!(!open_release_page("http://127.0.0.1/"));
        assert!(!open_release_page("file:///C:/Windows/System32/cmd.exe"));
    }

    #[test]
    fn explorer_path_is_built_from_the_windows_directory() {
        assert_eq!(
            explorer_path_for(Path::new(r"C:\Windows")),
            PathBuf::from(r"C:\Windows\explorer.exe")
        );
        assert_eq!(
            explorer_path_for(Path::new(r"D:\Other Windows")),
            PathBuf::from(r"D:\Other Windows\explorer.exe")
        );
        let actual = windows_directory().expect("GetWindowsDirectoryW must succeed");
        assert!(actual.is_absolute());
        assert!(explorer_path_for(&actual).ends_with("explorer.exe"));
    }
}
