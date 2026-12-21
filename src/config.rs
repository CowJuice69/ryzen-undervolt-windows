//! Config persistence - `%ProgramData%\ryzen-undervolt\config.conf`
//!
//! Same simple `key=value` format as the Linux tool so the config can be
//! shared between both operating systems.

use std::fs;
use std::path::{Path, PathBuf};

use crate::smu::MAX_CORES;

/// Lowest offset supported by any Curve Optimizer capable Ryzen generation (Zen 5: -60).
pub const OFFSET_MIN: i32 = -60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub offset: i32,
    pub cores: usize,
}

pub fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RYZEN_UNDERVOLT_CONFIG") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("ryzen-undervolt").join("config.conf")
}

pub fn validate(offset: i32, cores: usize) -> Result<(), String> {
    if !(OFFSET_MIN..=-1).contains(&offset) {
        return Err(format!(
            "offset must be between {OFFSET_MIN} and -1 mV (got {offset})"
        ));
    }
    if !(1..=MAX_CORES).contains(&cores) {
        return Err(format!("cores must be between 1 and {MAX_CORES} (got {cores})"));
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Config, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("no saved config at {}", path.display()));
        }
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };

    let mut offset: Option<i32> = None;
    let mut cores: Option<usize> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("invalid line in {}: {line:?}", path.display()));
        };
        match key.trim() {
            "offset" => {
                offset = Some(
                    value
                        .trim()
                        .parse()
                        .map_err(|_| format!("invalid offset in {}", path.display()))?,
                )
            }
            "cores" => {
                cores = Some(
                    value
                        .trim()
                        .parse()
                        .map_err(|_| format!("invalid cores in {}", path.display()))?,
                )
            }
            _ => {}
        }
    }

    let offset = offset.ok_or_else(|| format!("missing offset in {}", path.display()))?;
    let cores = cores.ok_or_else(|| format!("missing cores in {}", path.display()))?;
    validate(offset, cores).map_err(|err| format!("invalid config in {}: {err}", path.display()))?;
    Ok(Config { offset, cores })
}

pub fn save(path: &Path, config: &Config) -> Result<(), String> {
    validate(config.offset, config.cores)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    let tmp = path.with_extension("conf.tmp");
    fs::write(&tmp, format!("offset={}\ncores={}\n", config.offset, config.cores))
        .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("cannot replace {}: {err}", path.display())
    })
}

pub fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("cannot remove {}: {err}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("ryzen-undervolt-test-{}-{}", std::process::id(), name));
        path.push("config.conf");
        path
    }

    #[test]
    fn save_load_round_trip() {
        let path = temp_path("roundtrip");
        let config = Config { offset: -30, cores: 8 };
        save(&path, &config).unwrap();
        assert_eq!(load(&path).unwrap(), config);
        remove(&path).unwrap();
        let _ = fs::remove_dir(path.parent().unwrap());
    }

    #[test]
    fn rejects_invalid_config() {
        assert!(validate(5, 8).is_err());
        assert!(validate(-30, 0).is_err());
        assert!(validate(-61, 8).is_err());
        assert!(validate(-30, 129).is_err());
        assert!(validate(-30, 8).is_ok());
        assert!(validate(-60, 96).is_ok());
    }

    #[test]
    fn missing_file_is_error() {
        let path = temp_path("missing");
        assert!(load(&path).is_err());
    }

    #[test]
    fn parses_comments() {
        let path = temp_path("comments");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "# hi\noffset=-40\ncores=6\n").unwrap();
        assert_eq!(load(&path).unwrap(), Config { offset: -40, cores: 6 });
        let _ = fs::remove_dir(path.parent().unwrap());
    }
}
