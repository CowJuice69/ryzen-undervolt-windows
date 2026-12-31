//! Stops the startup task from re-applying an offset that keeps crashing Windows.
//!
//! The task counts an attempt before applying and clears the count once the
//! system has stayed up for [`STABLE_AFTER`]. After [`MAX_ATTEMPTS`] boots in a
//! row that did not get that far, the saved offset is no longer applied at boot
//! until the user applies one again.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MAX_ATTEMPTS: u32 = 2;
pub const STABLE_AFTER: Duration = Duration::from_secs(120);

fn marker_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("boot-attempts")
}

fn attempts(config_path: &Path) -> u32 {
    match fs::read_to_string(marker_path(config_path)) {
        // An unreadable count was cut short by a crash: treat it as the limit.
        Ok(text) => text.trim().parse().unwrap_or(MAX_ATTEMPTS),
        Err(_) => 0,
    }
}

pub fn is_blocked(config_path: &Path) -> bool {
    attempts(config_path) >= MAX_ATTEMPTS
}

/// Record a boot attempt; must reach the disk before the offset is applied.
pub fn begin(config_path: &Path) -> std::io::Result<()> {
    let count = attempts(config_path) + 1;
    let mut file = fs::File::create(marker_path(config_path))?;
    file.write_all(count.to_string().as_bytes())?;
    file.sync_all()
}

pub fn clear(config_path: &Path) {
    let _ = fs::remove_file(marker_path(config_path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_repeated_unfinished_boots() {
        let dir = std::env::temp_dir().join(format!("ryzen-undervolt-guard-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.conf");

        assert!(!is_blocked(&config));
        begin(&config).unwrap();
        assert!(!is_blocked(&config));
        begin(&config).unwrap();
        assert!(is_blocked(&config));

        clear(&config);
        assert!(!is_blocked(&config));

        fs::write(marker_path(&config), "").unwrap();
        assert!(is_blocked(&config));

        fs::remove_dir_all(&dir).unwrap();
    }
}
