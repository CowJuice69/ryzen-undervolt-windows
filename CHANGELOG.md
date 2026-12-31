# Changelog

All notable changes to ryzen-undervolt for Windows are documented here.

## [0.4.0] - 2026-12-31

### Added

- **Optional update notice (never a download or install).** The GUI checks once at startup on a background thread and shows a small "Update available" line with a copyable link and an **Open release page** button; the CLI adds an explicit `check-update` command that needs no administrator rights. The GUI can switch the check off in `settings.conf` (on by default).
- **Safe request and selection.** One bounded HTTPS GitHub request (5 second timeout, 512 KiB cap, no redirects, generic User-Agent, no user or machine data). The highest strict semantic version wins; pre-releases are labelled "pre-release", drafts and unparsable tags are ignored, and only the validated tag is shown and linked. GUI failures are silent; CLI failures are explained.

### Changed

- **Hardened elevated launches.** `explorer.exe` and `schtasks.exe` are started by absolute paths from `GetWindowsDirectoryW`/`GetSystemDirectoryW`, and both MSVC executables link with `/DEPENDENTLOADFLAG:0x800` so imported DLLs load only from System32.

### Notes

- Existing versions up to 0.3.0 have no update check and must be updated by hand once by replacing both executables from the releases page.
