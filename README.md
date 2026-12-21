# ryzen-undervolt (Windows)

Minimal Ryzen Curve Optimizer undervolting tool for Windows — the small, focused alternative to do-it-all tuning suites. Companion to [Linux-ryzen-undervolt-utility](https://github.com/CowJuice69/Linux-ryzen-undervolt-utility), using the same config format and SMU commands.

Verified on: **AMD Ryzen 7 5700X3D** (Vermeer, 8 cores, SMU 56.78.0 / `0x00384e00`).

## Features

- **CLI** (`ryzen-undervolt.exe`): `set`, `apply`, `list`, `reset`, `show`, `info`, `autostart`
- **Simple GUI** (`ryzen-undervolt-gui.exe`): offset slider, apply & save, reset, current offsets from the SMU, last-apply table, startup-task toggle
- Talks directly to the SMU through the [PawnIO](https://pawnio.eu) driver and the official signed `RyzenSMU.bin` module (no custom kernel driver, no WinRing0)
- Per-generation Curve Optimizer tables for Zen 3 / Zen 4 / Zen 5 desktop CPUs and supported APUs
- CPU detection via CPUID with generation-specific offset limits and readback support
- Config saved to `%ProgramData%\ryzen-undervolt\config.conf`, same format as the Linux tool:

```
offset=-30
cores=8
```

SMU offsets are runtime settings and reset on reboot. Enable "Apply saved config at Windows startup" (or `ryzen-undervolt autostart install`) to re-apply them at boot through a Task Scheduler task running as SYSTEM.

## Compatibility

| Family | Codename (examples) | Support | Offset range | Readback |
|---|---|---|---|---|
| Zen 3 desktop | Vermeer (5700X3D, 5800X3D, 5600X, 5800X, 5900X, 5950X), Chagall | ✅ Vermeer verified here; Chagall via community tables | -30..+30 | yes |
| Zen 3 APU | Cezanne (5600G, 5700G) | Supported (community tables) | -30..+30 | yes |
| Zen 3+ APU | Rembrandt (6800H, 6900HX, ...) | Supported (community tables) | -30..+30 | yes |
| Zen 4 APU | Phoenix (7840U, 8700G, ...), Phoenix 2, Hawk Point | Supported (community tables) | -50..+50 | yes |
| Zen 4 desktop / HEDT | Raphael (7600X, 7800X3D, 7950X, ...), Dragon Range, Storm Peak | Supported (community tables) | -50..+50 | yes |
| Zen 5 desktop | Granite Ridge (9600X, 9800X3D, 9950X, ...), Fire Range | Supported (community tables) | -60..+50 | yes |
| Zen 5 HEDT | Shimada Peak (Threadripper 9000) | Supported (community tables) | -50..+50 | yes |
| Zen 5 APU | Strix Point, Strix Halo, Krackan Point | Supported (community tables) | -50..+50 | no |
| Handheld / console | Van Gogh (Steam Deck), Cyan Skillfish (BC-250) | Supported (community tables) | -30..+30 / -50..0 | no |
| Zen 1 / Zen 2 / EPYC | Summit Ridge, Pinnacle Ridge, Matisse (3600, 3700X, 3900X), Renoir, Milan, Genoa, Turin, ... | ❌ not supported (no Curve Optimizer or unverified server opcodes) | — | — |

"Community tables" means the mailbox addresses and opcodes come from the hardware-verified capability tables of [ZenStates-Core](https://github.com/irusanov/ZenStates-Core) and [zensmu](https://github.com/brauliobo/zensmu); only Vermeer (Ryzen 7 5700X3D) has been tested with this tool on real hardware. On platforms without readback, offsets are applied without verification.

## Requirements

- Windows 10/11 x64
- [PawnIO](https://pawnio.eu) installed (the driver service must be running)
- Administrator privileges (the GUI self-elevates via UAC; the CLI requires an elevated prompt)
- Supported AMD Ryzen CPU (see table above)

## Build

```powershell
cargo build --release
```

Outputs:

- `target\release\ryzen-undervolt.exe`
- `target\release\ryzen-undervolt-gui.exe`

Keep both executables in the same folder (the GUI uses the CLI executable for the startup task).

## Usage

```powershell
# Read current offsets from the SMU (read-only)
ryzen-undervolt list

# Set, apply and save an offset (physical cores detected automatically)
ryzen-undervolt set -30

# Override the core count
ryzen-undervolt set -20 -c 6

# Apply the saved config (used by the startup task)
ryzen-undervolt apply

# Show saved config / CPU + capability + task status
ryzen-undervolt show
ryzen-undervolt info

# Reset all offsets to 0 and remove the saved config
ryzen-undervolt reset

# Manage the startup task
ryzen-undervolt autostart install
ryzen-undervolt autostart status
ryzen-undervolt autostart remove
```

Offset limits depend on the CPU (`info` shows them). Values below the conservative limit (`-25 mV` on Zen 3, `-35 mV` on Zen 4/5) require a confirmation in an interactive terminal, or `--force` in scripts. `apply` only warns for such saved values.

### GUI

Double-click `ryzen-undervolt-gui.exe` (accept the UAC prompt). Use the slider to pick an offset, then:

- **Apply & Save** — applies to all selected cores and saves the config
- **Reset to 0** — resets the offsets and removes the saved config
- **Refresh** — reloads the saved config and re-reads the current offsets
- **Apply saved config at Windows startup** — installs/removes the boot task

## How it works

- `pawnio.rs` opens `\\?\GLOBALROOT\Device\PawnIO`, loads the signed `RyzenSMU.bin` module and executes exported functions through `DeviceIoControl` (the same interface used by UXTU/ZenStates). The global `Access_PCI` mutex is held while talking to the SMU.
- `caps.rs` holds per-generation capability tables: RSMU/MP1 mailbox addresses, Curve Optimizer opcodes (`get`, `set per-core`, `set all`) with primary/fallback mailboxes, offset bounds and APU vs. desktop core-mask layout.
- `smu.rs` sends commands to the RSMU or MP1 mailbox with the `ryzen_smu`/ZenStates handshake (wait for RSP != 0, clear RSP, write args, write command, poll RSP, read args back). If the primary opcode is rejected, the fallback mailbox/opcode is tried.
- Core masks are discovered by probing the read command, so harvested dies (for example a 12-core Ryzen 9 with 6 active slots per CCD) are mapped to their real silicon slots. When the CPU has no readback, sequential masks are used.
- `cpu.rs` uses CPUID (vendor/family/model) and `GetLogicalProcessorInformationEx` (physical core count).
- `config.rs` / `autostart.rs` handle the config file and the `schtasks` boot task.

## Status

Verified on an AMD Ryzen 7 5700X3D (Vermeer, SMU 56.78.0 / `0x00384e00`):

- `cargo test` (17 unit tests: CPU classification, capability tables, CPUID decoding, core mask, offset decoding, config parsing/validation)
- CPU detection: `Vermeer (family 0x19, model 0x21, 8 physical cores)` [verified]
- `list` reads per-core offsets from the SMU
- `set -30` and the GUI **Apply & Save** apply to all 8 cores with `-30 mV` readback and save the config
- GUI: UAC self-elevation, offset slider, cores selector, current offsets, last-apply results
- Startup task: after a reboot the saved config is re-applied automatically as SYSTEM

Not verified yet by this project:

- Real hardware runs on any CPU family other than Vermeer (the command tables come from ZenStates-Core/zensmu; treat other families as community-tested)
- Readback-less APUs (Strix Point/Halo, Van Gogh) and the all-core-only Cyan Skillfish path

If the SMU rejects the commands, check that no other tuning tool (UXTU, Ryzen Master, PBO2 Tuner) is running at the same time.

## Credits & licenses

- [PawnIO](https://github.com/namazso/PawnIO) by namazso — driver used for hardware access
- [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) — `RyzenSMU.bin` module (LGPL-2.1-or-later, see `licenses/PawnIO-Modules-COPYING.txt`), taken from release 0.2.12
- Curve Optimizer command tables from [irusanov/ZenStates-Core](https://github.com/irusanov/ZenStates-Core) and [brauliobo/zensmu](https://github.com/brauliobo/zensmu)
- Command IDs and core-mask encoding also match [svenlange2/Ryzen-5800x3d-linux-undervolting](https://github.com/svenlange2/Ryzen-5800x3d-linux-undervolting) and the Linux `ryzen_smu` driver

## Support

If this tool is useful to you, you can support development on Ko-fi:

[![Support me on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cowjuice69)

## License

MIT (project code). Bundled `RyzenSMU.bin` is LGPL-2.1-or-later.
