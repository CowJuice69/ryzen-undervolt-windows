//! Ryzen SMU Curve Optimizer commands (Vermeer / Ryzen 5000 desktop).
//!
//! Uses the `ioctl_send_smu_command` export of the signed PawnIO RyzenSMU
//! module. The command IDs and argument encoding match the Linux
//! `ryzen_smu` driver implementation.

use std::time::Duration;

use crate::error::Error;
use crate::pawnio::PawnIo;

pub const OP_SET_CORE_OFFSET: u64 = 0x35;
pub const OP_RESET_ALL_OFFSETS: u64 = 0x36;
pub const OP_GET_CORE_OFFSET: u64 = 0x48;

pub const OFFSET_MIN: i32 = -200;
pub const OFFSET_MAX: i32 = 0;

/// The SMU core mask supports core ids 0..15.
pub const MAX_CORES: usize = 16;

/// Codename enum value of Vermeer in the RyzenSMU PawnIO module.
pub const MODULE_CODENAME_VERMEER: i64 = 11;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreResult {
    pub core: usize,
    pub requested: i32,
    pub actual: Option<i32>,
    pub ok: bool,
    pub error: Option<String>,
}

pub struct Smu {
    pawn: PawnIo,
}

impl Smu {
    pub fn open() -> Result<Self, Error> {
        Ok(Smu {
            pawn: PawnIo::open()?,
        })
    }

    fn send(&self, op: u64, args: [u64; 6]) -> Result<[u64; 6], Error> {
        let mut input = [0u64; 7];
        input[0] = op;
        input[1..].copy_from_slice(&args);
        let output = self
            .pawn
            .with_pci_lock(|| self.pawn.execute("ioctl_send_smu_command", &input, 6))?;
        if output.len() < 6 {
            return Err(Error::Smu(format!(
                "command 0x{op:02X} returned {} values, expected 6",
                output.len()
            )));
        }
        let mut result = [0u64; 6];
        result.copy_from_slice(&output[..6]);
        Ok(result)
    }

    /// Codename as reported by the RyzenSMU PawnIO module (11 = Vermeer).
    pub fn module_codename(&self) -> Result<i64, Error> {
        let output = self
            .pawn
            .with_pci_lock(|| self.pawn.execute("ioctl_get_code_name", &[], 1))?;
        output
            .first()
            .map(|value| *value as i64)
            .ok_or_else(|| Error::Smu("ioctl_get_code_name returned no data".to_string()))
    }

    /// SMU firmware version packed as reported by the module.
    pub fn smu_version(&self) -> Result<u32, Error> {
        let output = self
            .pawn
            .with_pci_lock(|| self.pawn.execute("ioctl_get_smu_version", &[], 1))?;
        output
            .first()
            .map(|value| *value as u32)
            .ok_or_else(|| Error::Smu("ioctl_get_smu_version returned no data".to_string()))
    }

    pub fn get_core_offset(&self, core: usize) -> Result<i32, Error> {
        let result = self.send(OP_GET_CORE_OFFSET, core_args(core_mask(core)?))?;
        Ok(to_signed_32(result[0] as u32))
    }

    pub fn set_core_offset(&self, core: usize, offset: i32) -> Result<(), Error> {
        if !(OFFSET_MIN..=OFFSET_MAX).contains(&offset) {
            return Err(Error::Smu(format!(
                "offset {offset} mV is outside the supported range {OFFSET_MIN}..{OFFSET_MAX}"
            )));
        }
        let arg = core_mask(core)? | ((offset as u32 as u64) & 0xFFFF);
        self.send(OP_SET_CORE_OFFSET, core_args(arg))?;
        Ok(())
    }

    pub fn reset_all_offsets(&self) -> Result<(), Error> {
        self.send(OP_RESET_ALL_OFFSETS, [0; 6])?;
        Ok(())
    }

    pub fn apply_offset(&self, offset: i32, cores: usize) -> Result<Vec<CoreResult>, Error> {
        if !(1..=MAX_CORES).contains(&cores) {
            return Err(Error::Smu(format!(
                "core count must be between 1 and {MAX_CORES}, got {cores}"
            )));
        }
        let mut results = Vec::with_capacity(cores);
        for core in 0..cores {
            let mut entry = CoreResult {
                core,
                requested: offset,
                actual: None,
                ok: false,
                error: None,
            };
            match self
                .set_core_offset(core, offset)
                .and_then(|()| self.get_core_offset(core))
            {
                Ok(readback) => {
                    entry.actual = Some(readback);
                    entry.ok = readback == offset;
                }
                Err(err) => entry.error = Some(err.to_string()),
            }
            results.push(entry);
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(results)
    }
}

fn core_args(arg1: u64) -> [u64; 6] {
    [arg1, 0, 0, 0, 0, 0]
}

/// Encode the core id into the SMU core mask used as the first argument.
pub fn core_mask(core_id: usize) -> Result<u64, Error> {
    if core_id >= MAX_CORES {
        return Err(Error::Smu(format!("core id out of range: {core_id}")));
    }
    let id = core_id as u64;
    Ok((((id & 8) << 5) | (id & 7)) << 20)
}

/// Interpret an SMU response word as a signed 32-bit offset.
pub fn to_signed_32(value: u32) -> i32 {
    value as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_mask_maps_expected_bits() {
        assert_eq!(core_mask(0).unwrap(), 0);
        assert_eq!(core_mask(7).unwrap(), 7 << 20);
        assert_eq!(core_mask(8).unwrap(), 256 << 20);
        assert_eq!(core_mask(15).unwrap(), (256 | 7) << 20);
    }

    #[test]
    fn core_mask_rejects_out_of_range() {
        assert!(core_mask(16).is_err());
    }

    #[test]
    fn signed_conversion() {
        assert_eq!(to_signed_32(0xFFFF_FFE2), -30);
        assert_eq!(to_signed_32(0x8000_0000), i32::MIN);
        assert_eq!(to_signed_32(0x7FFF_FFFF), i32::MAX);
    }
}
