<div align="center">

# ⚡ ryzen-undervolt (Windows)

### Lower your Ryzen's voltage from Windows — a tiny CLI + GUI for Curve Optimizer, without a full tuning suite.

[![Release](https://img.shields.io/github/v/release/CowJuice69/ryzen-undervolt-windows?style=for-the-badge&label=release)](https://github.com/CowJuice69/ryzen-undervolt-windows/releases)
[![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-2f81f7?style=for-the-badge&logo=windows11&logoColor=white)](#requirements)
[![Rust](https://img.shields.io/badge/Rust-built-e86f2a?style=for-the-badge&logo=rust&logoColor=white)](#build-from-source)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=for-the-badge)](LICENSE)

[**⬇️ Download latest release**](https://github.com/CowJuice69/ryzen-undervolt-windows/releases) · [**🐧 Linux version**](https://github.com/CowJuice69/Linux-ryzen-undervolt-utility) · [**☕ Support on Ko-fi**](https://ko-fi.com/cowjuice69)

</div>

---

**ryzen-undervolt** applies a Curve Optimizer offset to your AMD Ryzen CPU directly from the SMU, using the [PawnIO](https://pawnio.eu) driver and the official signed `RyzenSMU.bin` module. No custom kernel driver, no WinRing0, no installer — just two small executables and a config file.

It is the focused alternative to do-it-all tuning suites, and the companion to the [Linux version](https://github.com/CowJuice69/Linux-ryzen-undervolt-utility) (same config format and SMU commands).

> [!IMPORTANT]
> **Verified on AMD Ryzen 7 5700X3D** (Vermeer, 8 cores, SMU 56.78.0 / `0x00384e00`). Other CPU families use hardware-verified tables from ZenStates-Core/zensmu and are **community-tested at best** — see [Compatibility](#compatibility).

> [!WARNING]
> Undervolting can cause crashes, corrupted data or failure to boot on an unstable CPU. Start with a small offset, test stability thoroughly, and keep a way to reset (a reboot clears the offsets, or run `ryzen-undervolt reset`). Use at your own risk.

## ✨ Why use it

- **Simple by design** — a slider, Apply & Save, and you are done. No profiles, no telemetry, no background bloat.
- **CLI and GUI included** — use `ryzen-undervolt-gui.exe` day to day or script `ryzen-undervolt.exe` for automation.
- **Safe driver path** — talks to the SMU through PawnIO and the signed `RyzenSMU.bin` module (bundled); no custom kernel driver and no WinRing0.
- **Per-generation support** — Curve Optimizer tables for Zen 3, Zen 4 and Zen 5 desktop CPUs and supported APUs, with CPU detection via CPUID.
- **Readback where supported** — confirm the SMU actually accepted your offset instead of guessing.
- **Survives reboots, sleep and hibernation** — optional Task Scheduler tasks re-apply your saved config as SYSTEM after boot (including Fast Startup) and after sleep/hibernation.
- **Tiny footprint** — two portable executables, no installer and no background services.

## 🚀 Quick start (GUI)

1. **Install [PawnIO](https://pawnio.eu)** and make sure the driver service is running. This is required to reach the SMU.
2. **Download both files** from the [latest release](https://github.com/CowJuice69/ryzen-undervolt-windows/releases):
   - `ryzen-undervolt-gui.exe`
   - `ryzen-undervolt.exe`

   Keep them **in the same folder** — the GUI uses the CLI executable to manage the startup task.
3. **Double-click `ryzen-undervolt-gui.exe`** and accept the UAC prompt.
4. **Pick a conservative offset** (for example `-20`), click **Apply & Save**, then verify with **Refresh** and the readback table.
5. *(Optional)* Turn on **Apply saved config at Windows startup** so the undervolt is re-applied after every reboot, wake from sleep or hibernation.

SMU offsets are runtime settings and reset on reboot, sleep and hibernation. Without the startup tasks (or `ryzen-undervolt apply`), your CPU returns to stock offsets after a restart or resume.

## 💻 Quick start (CLI)

Open an **elevated** PowerShell or Command Prompt in the folder with the executables:

```powershell
# Read current offsets from the SMU (read-only)
ryzen-undervolt list

# Set, apply and save a conservative offset (all physical cores detected automatically)
ryzen-undervolt set -20

# Apply the saved config (this is what the startup tasks run)
ryzen-undervolt apply

# Show saved config, CPU capabilities and startup-task status
ryzen-undervolt show
ryzen-undervolt info

# Reset all offsets to 0 and remove the saved config
ryzen-undervolt reset

# Manage the optional boot and resume tasks
ryzen-undervolt autostart install
ryzen-undervolt autostart status
ryzen-undervolt autostart remove

# Check GitHub Releases for a newer version (optional, no admin rights needed)
ryzen-undervolt check-update
```

Values below the conservative limit (`-25 mV` on Zen 3, `-35 mV` on Zen 4/5) require confirmation in an interactive terminal, or `--force` in scripts.

## 🖥️ GUI tour

| Control | What it does |
|---|---|
| **Offset slider** | Choose the Curve Optimizer offset to apply to all selected cores. |
| **Apply & Save** | Applies the offset to the chosen cores and saves `config.conf`. |
| **Reset to 0** | Sets offsets back to 0 and removes the saved config. |
| **Refresh** | Reloads the saved config and re-reads current offsets from the SMU. |
| **Apply saved config at Windows startup** | Installs or removes the Task Scheduler tasks (at boot and after sleep/hibernation). |
| **Last-apply table** | Shows per-core readback after applying. |
| **Check for newer versions on startup** | Turns the background update notice on or off (saved in `settings.conf`, on by default). |
| **Update available line** | Shows the newer version and an **Open release page** button, with the link as copyable text. |

The GUI self-elevates via UAC. The CLI must be started from an elevated prompt.

## 🔔 Update notice

Newer versions are only **announced** — nothing is ever downloaded or installed automatically.

- **GUI:** checks once at startup on a background thread, so it never delays or blocks the controls. When a newer release exists, a small line shows the version (pre-releases are labelled "pre-release") and an **Open release page** button. The button opens the release page through the absolute `%Windows%\explorer.exe` path (built from `GetWindowsDirectoryW`, not from an environment variable or a bare name), so the elevated GUI does not start a browser with administrator rights and cannot run a planted `explorer.exe` from its own folder; the link is also shown as copyable text. Failed automatic checks are silent. Untick **Check for newer versions on startup** at the bottom of the window to turn this off; the choice is saved as `update-check=false` in `%ProgramData%\ryzen-undervolt\settings.conf` (next to `config.conf`). Existing config files do not need any change.
- **CLI:** only the explicit `ryzen-undervolt check-update` command uses the network. It needs no administrator rights, patches no hardware and is never called by `apply`, the startup tasks or any other command. It prints the newer version and release link, or explains why the check failed and exits non-zero.
- **How the check works:** one HTTPS GET to `https://api.github.com/repos/CowJuice69/ryzen-undervolt-windows/releases?per_page=20` with a 5 second timeout, a 512 KiB response cap, no redirects and the generic User-Agent `ryzen-undervolt-update-check` (no user or machine data). Both executables are linked with `/DEPENDENTLOADFLAG:0x800` (MSVC builds via `build.rs`), so imported DLLs such as WinHTTP load only from System32; `schtasks.exe` is also started from its absolute System32 path. Drafts and unparsable tags are ignored; all valid releases, including pre-releases, are compared numerically as semantic versions and the highest is chosen. Only the strictly validated version tag is displayed, and the link is built from the fixed release-page URL plus that tag — no other response text or URL is used.
- **Existing versions must be updated by hand once.** Releases up to 0.3.0 have no update check, so replacing both executables manually from the [releases page](https://github.com/CowJuice69/ryzen-undervolt-windows/releases) is required one time to get a version that includes this notice.

<a id="compatibility"></a>

## 🧩 Compatibility

| Family | Codename (examples) | Support | Offset range | Readback |
|---|---|---|---|---|
| Zen 3 desktop | Vermeer (5700X3D, 5800X3D, 5600X, 5800X, 5900X, 5950X), Chagall | ✅ Vermeer verified; Chagall via community tables | -30..+30 | yes |
| Zen 3 APU | Cezanne (5600G, 5700G) | Supported (community tables) | -30..+30 | yes |
| Zen 3+ APU | Rembrandt (6800H, 6900HX, ...) | Supported (community tables) | -30..+30 | yes |
| Zen 4 APU | Phoenix (7840U, 8700G, ...), Phoenix 2, Hawk Point | Supported (community tables) | -50..+50 | yes |
| Zen 4 desktop / HEDT | Raphael (7600X, 7800X3D, 7950X, ...), Dragon Range, Storm Peak | Supported (community tables) | -50..+50 | yes |
| Zen 5 desktop | Granite Ridge (9600X, 9800X3D, 9950X, ...), Fire Range | Supported (community tables) | -60..+50 | yes |
| Zen 5 HEDT | Shimada Peak (Threadripper 9000) | Supported (community tables) | -50..+50 | yes |
| Zen 5 APU | Strix Point, Strix Halo, Krackan Point | Supported (community tables) | -50..+50 | no |
| Handheld / console | Van Gogh (Steam Deck), Cyan Skillfish (BC-250) | Supported (community tables) | -30..+30 / -50..0 | no |
| Zen 1 / Zen 2 / EPYC | Summit Ridge, Pinnacle Ridge, Matisse (3600, 3700X, 3900X), Renoir, Milan, Genoa, Turin, ... | ❌ not supported (no Curve Optimizer or unverified server opcodes) | — | — |

**"Community tables"** means the mailbox addresses and opcodes come from the hardware-verified capability tables of [ZenStates-Core](https://github.com/irusanov/ZenStates-Core) and [zensmu](https://github.com/brauliobo/zensmu); only Vermeer (Ryzen 7 5700X3D) has been tested with this tool on real hardware. On platforms without readback, offsets are applied without verification.

<a id="requirements"></a>

## 📋 Requirements

- Windows 10/11 x64
- [PawnIO](https://pawnio.eu) installed and its driver service running
- Administrator privileges (the GUI self-elevates via UAC; the CLI needs an elevated prompt)
- A supported AMD Ryzen CPU (see the table above)

<a id="build-from-source"></a>

## 🛠️ Build from source

Requires the Rust toolchain (stable):

```powershell
cargo build --release
```

Outputs:

- `target\release\ryzen-undervolt.exe`
- `target\release\ryzen-undervolt-gui.exe`

Keep both executables in the same folder.

Run the tests with `cargo test` (39 unit tests covering CPU classification, capability tables, CPUID decoding, core masks, offset decoding, config parsing/validation, task XML generation/encoding, `apply` argument parsing, update version parsing/selection from local fixtures, the update-check setting and the explorer path builder). The update tests never use the network or touch the CPU.

## 🔍 How it works

- `pawnio.rs` opens `\\?\GLOBALROOT\Device\PawnIO`, loads the signed `RyzenSMU.bin` module and executes exported functions through `DeviceIoControl` (the same interface used by UXTU/ZenStates). The global `Access_PCI` mutex is held while talking to the SMU.
- `caps.rs` holds per-generation capability tables: RSMU/MP1 mailbox addresses, Curve Optimizer opcodes (`get`, `set per-core`, `set all`) with primary/fallback mailboxes, offset bounds and APU vs. desktop core-mask layout.
- `smu.rs` sends commands to the RSMU or MP1 mailbox with the `ryzen_smu`/ZenStates handshake (wait for RSP != 0, clear RSP, write args, write command, poll RSP, read args back). If the primary opcode is rejected, the fallback mailbox/opcode is tried.
- Core masks are discovered by probing the read command, so harvested dies (for example a 12-core Ryzen 9 with 6 active slots per CCD) map to their real silicon slots. When the CPU has no readback, sequential masks are used.
- `cpu.rs` uses CPUID (vendor/family/model) and `GetLogicalProcessorInformationEx` (physical core count).
- `config.rs` / `autostart.rs` handle the config file and the `schtasks` boot and resume tasks (defined as Task Scheduler XML).

## ⚙️ Config and startup task

Config is saved to `%ProgramData%\ryzen-undervolt\config.conf`, in the same format as the Linux tool:

```
offset=-30
cores=8
```

The optional startup tasks run the CLI copy in `%ProgramFiles%\ryzen-undervolt` as SYSTEM (`S-1-5-18`, highest privileges) through Task Scheduler, so other programs cannot replace it. Opening the GUI updates that copy and repairs incomplete installations (with the CLI, run `autostart install` again). Two tasks are installed as Task Scheduler XML:

- **`ryzen-undervolt`** runs `apply --boot` on every boot (`BootTrigger` plus the `Microsoft-Windows-Kernel-Boot` event 27, which is also logged for Fast Startup boots).
- **`ryzen-undervolt-resume`** runs `apply --resume` when Windows resumes from sleep or hibernation (`Microsoft-Windows-Power-Troubleshooter` event 1).

Both tasks ignore new instances, run on battery, and have a 10-minute execution limit. If Windows does not stay up for two minutes on two boots in a row, the boot task stops applying the offset until you apply one again, and the resume task refuses to re-apply it as well (it does not change the crash counter). Manage both with the GUI toggle or `ryzen-undervolt autostart <install|remove|status>`.

## ✅ Status

Verified on an AMD Ryzen 7 5700X3D (Vermeer, SMU 56.78.0 / `0x00384e00`):

- `cargo test` — 39 unit tests pass
- CPU detection: `Vermeer (family 0x19, model 0x21, 8 physical cores)`
- `list` reads per-core offsets from the SMU
- `set -30` and the GUI **Apply & Save** apply to all 8 cores with `-30 mV` readback and save the config
- GUI: UAC self-elevation, offset slider, cores selector, current offsets, last-apply results
- Startup task: after a reboot the saved config is re-applied automatically as SYSTEM

Not yet verified by this project:

- Real hardware runs on any CPU family other than Vermeer (the command tables come from ZenStates-Core/zensmu; treat other families as community-tested)
- Readback-less APUs (Strix Point/Halo, Van Gogh) and the all-core-only Cyan Skillfish path
- Automatic re-apply after sleep/hibernation through the `ryzen-undervolt-resume` task (its XML and argument handling are unit-tested, but it has not been exercised on real hardware yet)
- The live GitHub update check and the GUI's **Open release page** button (their parsing, selection and link-building are unit-tested with local fixtures only; the real network call and opening a browser were not exercised)

## ❓ FAQ and troubleshooting

**Which offset should I start with?** Start small — `-15` to `-20` on Zen 3 — then test stability (games, benchmarks, a stress test) before going lower. Every chip is different.

**The SMU rejects the commands.** Check that no other tuning tool (UXTU, Ryzen Master, PBO2 Tuner) is running at the same time, and that the PawnIO service is running.

**My PC became unstable after applying an offset.** Run `ryzen-undervolt reset` (or click **Reset to 0** in the GUI), then try a smaller offset. A reboot also clears the offsets, but the startup task applies the saved one again; it pauses itself after two failed boots in a row.

**Do my settings survive a reboot, sleep or hibernation?** Not by themselves. SMU offsets are runtime settings; enable **Apply saved config at Windows startup** (or `ryzen-undervolt autostart install`) to re-apply them at boot and after sleep/hibernation. An installation made by an older version only has the boot task; reopen the GUI or run `autostart install` again to add the resume task.

**The GUI will not start or says it needs elevation.** Accept the UAC prompt; if it is dismissed, the GUI cannot access the SMU. The CLI must also be run from an Administrator prompt.

**The GUI cannot find the CLI.** Keep `ryzen-undervolt.exe` and `ryzen-undervolt-gui.exe` in the same folder.

**Readback says "applied (no readback)" or does not match.** Some APUs and handhelds cannot read offsets back. When readback is supported but differs from the requested value, the CPU likely clamped the offset in hardware.

**Is this an official AMD tool?** No. It is an independent open-source project using community-documented SMU interfaces. Use at your own risk.

## 🙏 Credits & licenses

- [PawnIO](https://github.com/namazso/PawnIO) by namazso — driver used for hardware access
- [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) — `RyzenSMU.bin` module (LGPL-2.1-or-later, see `licenses/PawnIO-Modules-COPYING.txt`), taken from release 0.2.12
- Curve Optimizer command tables from [irusanov/ZenStates-Core](https://github.com/irusanov/ZenStates-Core) and [brauliobo/zensmu](https://github.com/brauliobo/zensmu)
- Command IDs and core-mask encoding also match [svenlange2/Ryzen-5800x3d-linux-undervolting](https://github.com/svenlange2/Ryzen-5800x3d-linux-undervolting) and the Linux `ryzen_smu` driver

## 📄 License

MIT (project code). The bundled `RyzenSMU.bin` module is LGPL-2.1-or-later.

<div align="center">

If this tool is useful to you, you can support development on Ko-fi:

[![Support me on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cowjuice69)

</div>

## Credits

Created and maintained by [CowJuice69](https://github.com/CowJuice69). Bug fixes and code review with help from [Claude](https://claude.com) (Anthropic).
