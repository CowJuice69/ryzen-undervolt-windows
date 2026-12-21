# ryzen-undervolt (Windows)

Minimal Ryzen Curve Optimizer undervolting tool for Windows — the small, focused alternative to do-it-all tuning suites. Companion to [Linux-ryzen-undervolt-utility](https://github.com/CowJuice69/Linux-ryzen-undervolt-utility), using the same config format and SMU commands.

Tested on: **AMD Ryzen 7 5700X3D** (Vermeer, 8 cores).

> ⚠️ Early prototype (v0.1.0). Hardware access itself still needs an elevated smoke test on a real machine (see [Status](#status)).

## Features

- **CLI** (`ryzen-undervolt.exe`): `set`, `apply`, `list`, `reset`, `show`, `info`, `autostart`
- **Simple GUI** (`ryzen-undervolt-gui.exe`): offset slider, apply & save, reset, current offsets from the SMU, startup-task toggle
- Talks directly to the SMU through the [PawnIO](https://pawnio.eu) driver and the official signed `RyzenSMU.bin` module (no custom kernel driver, no WinRing0)
- CPU detection via CPUID: refuses untested/unsupported CPUs unless `--force` (or the GUI checkbox) is used
- Config saved to `%ProgramData%\ryzen-undervolt\config.conf`, same format as the Linux tool:

```
offset=-30
cores=8
```

Note: SMU offsets are runtime settings and reset on reboot. Enable "Apply saved config at Windows startup" (or `ryzen-undervolt autostart install`) to re-apply them at boot through a Task Scheduler task running as SYSTEM.

## Requirements

- Windows 10/11 x64
- [PawnIO](https://pawnio.eu) installed (the driver service must be running)
- Administrator privileges (the GUI self-elevates via UAC; the CLI requires an elevated prompt)
- AMD Ryzen CPU — Vermeer (Ryzen 5000 desktop) is the only confirmed family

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
ryzen-undervolt set -30 -c 8

# Apply the saved config (used by the startup task)
ryzen-undervolt apply

# Show saved config / CPU + task status
ryzen-undervolt show
ryzen-undervolt info

# Reset all offsets to 0 and remove the saved config
ryzen-undervolt reset

# Manage the startup task
ryzen-undervolt autostart install
ryzen-undervolt autostart status
ryzen-undervolt autostart remove
```

Offsets below `-100 mV` require `--force` (or a `y` confirmation in an interactive terminal). `--force` also skips the CPU support check.

### GUI

Double-click `ryzen-undervolt-gui.exe` (accept the UAC prompt). Use the slider to pick an offset, then:

- **Apply & Save** — applies to all selected cores and saves the config
- **Reset to 0** — resets the offsets and removes the saved config
- **Refresh** — reloads the saved config and re-reads the current offsets
- **Apply saved config at Windows startup** — installs/removes the boot task

## How it works

- `pawnio.rs` opens `\\?\GLOBALROOT\Device\PawnIO`, loads the signed `RyzenSMU.bin` module and executes exported functions through `DeviceIoControl` (the same interface used by UXTU/ZenStates). The global `Access_PCI` mutex is held while talking to the SMU.
- `smu.rs` talks to the Vermeer **MP1 mailbox** (`cmd 0x3B10530`, `rsp 0x3B1057C`, `args 0x3B109C4`) using the module's `ioctl_read_smu_register` / `ioctl_write_smu_register` exports (same handshake as `ryzen_smu`/ZenStates), and sends:
  - `0x35` set core offset (core mask in bits 20..28, offset in the low 16 bits)
  - `0x36` reset all offsets
  - `0x48` get core offset

  Note: the module's generic `ioctl_send_smu_command` export always targets the RSMU/PSMU mailbox (`0x3B10524`), which rejects `0x48` with `0xFD` (prerequisite unmet) on Vermeer — that is why the CO commands go through the MP1 register flow instead.
- `cpu.rs` uses CPUID (vendor/family/model) and `GetLogicalProcessorInformationEx` (physical core count).
- `config.rs` / `autostart.rs` handle the config file and the `schtasks` boot task.

## Status

What has been verified:

- `cargo test` (12 unit tests: CPU classification, CPUID decoding, core mask, sign conversion, config parsing/validation)
- CPU detection on a Ryzen 7 5700X3D: `Vermeer (family 0x19, model 0x21, 8 physical cores)`
- Release build of both executables

What has **not** been verified yet:

- Real SMU communication (`list` / `set` / GUI) on hardware — the PawnIO device only allows elevated processes, so this needs to be run once as administrator
- The startup task (`schtasks /SC ONSTART /RU SYSTEM`) end-to-end
- Behaviour on CPUs other than Vermeer

## Testing checklist (first run as administrator)

1. `ryzen-undervolt list` — should print current offsets for 8 cores (likely all `0 mV`)
2. `ryzen-undervolt set -20` — should apply and report `[8/8 cores OK]`
3. Reboot and verify `list` shows 0 again (offsets reset on reboot)
4. Follow the same steps in the GUI, including the startup-task checkbox, then reboot and confirm `list` shows the saved offset

If the SMU rejects the commands, check that no other tuning tool (UXTU, Ryzen Master, PBO2 Tuner) is running at the same time.

## Credits & licenses

- [PawnIO](https://github.com/namazso/PawnIO) by namazso — driver used for hardware access
- [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) — `RyzenSMU.bin` module (LGPL-2.1-or-later, see `licenses/PawnIO-Modules-COPYING.txt`), taken from release 0.2.12
- Command IDs and core-mask encoding follow [svenlange2/Ryzen-5800x3d-linux-undervolting](https://github.com/svenlange2/Ryzen-5800x3d-linux-undervolting) and the Linux `ryzen_smu` driver
- PawnIO client interface patterned after [UXTU](https://github.com/JamesCJ60/Universal-x86-Tuning-Utility) / ZenStates

## License

MIT (project code). Bundled `RyzenSMU.bin` is LGPL-2.1-or-later.
