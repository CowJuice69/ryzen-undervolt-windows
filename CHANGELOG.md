# Changelog

All notable changes to ryzen-undervolt for Windows are documented here.

## [Unreleased]

### Added

- **Update notice (never a download or install).** The GUI checks GitHub Releases once at startup on a background thread and shows a small "Update available" line with an **Open release page** button when a newer version exists. The button opens the link through the absolute `%Windows%\explorer.exe` path from `GetWindowsDirectoryW` (never a bare name or an environment variable), so no planted `explorer.exe` can run as administrator and no elevated browser is started; the link is also shown as copyable text. Pre-releases are included and labelled "pre-release"; drafts and unparsable tags are ignored; the highest semantic version is chosen by numeric comparison, not API order. Automatic failures are silent.
- **GUI option to turn the check off.** A "Check for newer versions on startup" checkbox in the GUI saves `update-check=false` to `%ProgramData%\ryzen-undervolt\settings.conf` (next to `config.conf`); existing config files need no change and the check is on by default.
- **CLI `check-update` command.** The only CLI command that uses the network. It needs no administrator rights, patches no hardware and is never called by `apply`, the startup tasks or any other command. It prints the newer version and release link, or explains why the check failed and exits non-zero.
- **Safe, minimal request.** One HTTPS GET to the fixed GitHub releases endpoint with a 5 second timeout, a 512 KiB response cap, no redirects, a generic `ryzen-undervolt-update-check` User-Agent and no user or machine data. Only a strictly parsed version tag is displayed; the link is built from the fixed release-page URL plus that tag, never from response URLs or text. No new crates were added (`windows-sys` gained the `Win32_Networking_WinHttp` feature).
- **Hardened elevated executable loading.** MSVC builds pass `/DEPENDENTLOADFLAG:0x800` to the linker for both executables (`build.rs`), so imported DLLs such as the non-KnownDLL WinHTTP load only from System32. `schtasks.exe` is now also started from its absolute System32 path (`GetSystemDirectoryW`) instead of an environment-variable lookup with a bare-name fallback.
- **Tests.** 12 new offline unit tests (39 total) cover strict tag parsing, numeric/pre-release ordering, highest-version selection from local fixtures, drafts/invalid tags, size limits, error messages, the settings file and the explorer path builder. They do not use the network or touch the CPU.

### Notes

- Existing versions (0.3.0 and older) do not contain the update check and must be updated by hand once by replacing both executables from the GitHub releases page. After that, notices are informational only; updating still means replacing the files yourself.
