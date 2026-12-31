# AGENTS.md — ryzen-undervolt (Windows)

Guidance for AI coding agents working in this repository.

## Project

**ryzen-undervolt** is a tiny Windows CLI + GUI that applies AMD Ryzen PBO Curve Optimizer offsets directly through the SMU, using the **PawnIO** driver and the official signed **`RyzenSMU.bin`** module. No custom kernel driver, no WinRing0, no installer, no background service. Repository: `https://github.com/CowJuice69/ryzen-undervolt-windows` (owner `CowJuice69`, default branch `main`). License: MIT. Version: `0.2.0` (`Cargo.toml`). Companion Linux tool: `https://github.com/CowJuice69/Linux-ryzen-undervolt-utility` (same config format and SMU commands).

Verified hardware: AMD Ryzen 7 5700X3D (Vermeer, 8 cores, SMU 56.78.0 / `0x00384e00`). Other families use hardware-verified tables from ZenStates-Core/zensmu and are community-tested at best — see README "Compatibility". Undervolting can crash/corrupt data; keep safety guards and clear warnings.

## Stack and layout

Rust edition 2021, Windows x64. Dependencies: `windows-sys 0.101` (Win32 Foundation/Security/FileSystem/IO/SystemInformation/Threading/Shell/WindowsAndMessaging) and `eframe 0.38` (GUI, `default-features = false`, glow/wayland/x11). Release profile: `opt-level = "s"`, LTO, `codegen-units = 1`, strip, `panic = "abort"`.

| Path | Role |
| --- | --- |
| `src/lib.rs` | Module exports, `Error` re-export. |
| `src/pawnio.rs` | Opens `\\?\GLOBALROOT\Device\PawnIO`, loads the bundled signed `RyzenSMU.bin` module, executes its IOCTLs, holds the global `Access_PCI` mutex while talking to the SMU. |
| `src/caps.rs` | Per-generation capability tables: RSMU/MP1 mailbox addresses, Curve Optimizer opcodes (`get`, `set per-core`, `set all`) with primary/fallback mailboxes, offset bounds, APU vs desktop core-mask layout. |
| `src/smu.rs` | Sends RSMU/MP1 mailbox commands with the `ryzen_smu`/ZenStates handshake (wait for RSP != 0, clear RSP, write args, write command, poll RSP, read args); falls back to the alternate mailbox/opcode if rejected; core-mask discovery via probing, sequential masks when readback is absent. |
| `src/cpu.rs` | CPUID vendor/family/model + `GetLogicalProcessorInformationEx` physical core count → family/capability selection. |
| `src/config.rs` | Config file `%ProgramData%\ryzen-undervolt\config.conf` in the same format as the Linux tool (`offset=-30`, `cores=8`). |
| `src/autostart.rs` | Optional Task Scheduler tasks: `ryzen-undervolt` (boot + Fast Startup, `apply --boot`) and `ryzen-undervolt-resume` (sleep/hibernate, `apply --resume`), defined as XML imported with `schtasks` and running as SYSTEM from an admin-only copy in Program Files. |
| `src/bootguard.rs` | Counts unfinished boots and pauses the startup apply after two in a row. |
| `src/bin/ryzen-undervolt.rs` | CLI: `set`, `apply` (`--boot`/`--resume` are internal task flags), `list` (read-only), `show`, `reset`, `autostart install|status|remove`. |
| `src/bin/ryzen-undervolt-gui.rs` | eframe GUI: slider, Apply & Save, startup toggle, status/readback, footer. |
| `modules/RyzenSMU.bin` | Signed PawnIO module (LGPL-2.1-or-later; see `licenses/PawnIO-Modules-COPYING.txt`). Must stay byte-identical to upstream. |
| `.github/workflows/build.yml` | windows-latest: `cargo test --locked`, `cargo build --release --locked`, uploads both exes as artifacts. |

## Commands

```powershell
cargo test --locked          # 26 unit tests: CPU classification, capability tables, CPUID decoding, core masks, offset decoding, config parsing/validation, task XML generation/encoding, apply argument parsing (no hardware/PawnIO needed)
cargo build --release --locked   # target\release\ryzen-undervolt.exe + target\release\ryzen-undervolt-gui.exe (keep both in the same folder)
```

- Unit tests must not require PawnIO, admin rights, or a real Ryzen CPU; hardware paths are exercised via pure functions/pure tables. Keep logic separable so it stays testable on CI.
- Do not run the CLI hardware commands, the GUI, or modify `schtasks` unless the user explicitly asks and a real Ryzen machine with PawnIO is available. For automated checks use `cargo test --locked` and `cargo build --release --locked` only.
- `target/` is build output and ignored; remove it when done if the folder should stay lean.

## Safety and behaviour contracts

- Never bypass PawnIO / the signed module, never introduce WinRing0 or a custom driver path, and never hardcode a single mailbox: use `caps.rs` tables and primary/fallback opcode logic as implemented.
- Offset bounds, per-generation opcodes and APU/desktop core masks come from the tables in `caps.rs`; when adding a family, document its source/licence in README and third-party notices if code came from elsewhere.
- `set` applies + saves + optionally readback-verifies; `list`/`show` must stay read-only; `reset` zeroes offsets and removes the saved config; `autostart` must keep using Task Scheduler (`schtasks`) without admin prompts beyond what is required.
- Startup tasks are generated as XML by pure functions (unit-tested) and written as UTF-16LE with BOM inside the admin-only Program Files folder (never TEMP), then deleted even on failure. `apply --boot` uses the bootguard crash-loop counter and waits 120 s before clearing it; `apply --resume` refuses when bootguard::is_blocked but never calls `begin`/`clear` or waits; `--boot` and `--resume` together are an error. Boot task = BootTrigger + System `Microsoft-Windows-Kernel-Boot` event 27; resume task = System `Microsoft-Windows-Power-Troubleshooter` event 1; principal S-1-5-18, HighestAvailable, run on batteries, PT10M limit, IgnoreNew. `refresh` must upgrade installations missing the resume task or using the old triggers.
- GUI and CLI user text are English; CLI prints offsets/readback clearly and returns non-zero on failure. Keep both executables independent of an installer.
- README is English (badges, GUI/CLI quick starts, GUI tour, compatibility, requirements, build-from-source, how it works, config/startup task, status, FAQ, credits/licenses). Update README when commands, compatibility, version or test counts change.
- `RyzenSMU.bin` is third-party (PawnIO.Modules, LGPL-2.1-or-later); keep its license text and attribution. Project license is MIT. Do not copy GPL-incompatible code; ZenStates-Core/zensmu-derived tables/constants need their notices kept current.
- Commit messages in English, imperative/conventional (`Add Curve Optimizer support for Zen 3/4/5 families and refresh the GUI`); releases are tagged `v*` (keep `Cargo.toml` version and README in sync).
