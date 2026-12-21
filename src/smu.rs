//! Ryzen SMU Curve Optimizer commands (Vermeer / Ryzen 5000 desktop).
//!
//! Uses the signed PawnIO RyzenSMU module for SMU register access and talks
//! to the Vermeer MP1 mailbox (`0x3B10530` / `0x3B1057C` / `0x3B109C4`) with
//! the same handshake as `ryzen_smu` and ZenStates:
//! wait for RSP != 0, clear RSP, write the six arguments, write the command,
//! poll RSP until non-zero, then read the arguments back.

use std::time::{Duration, Instant};

use crate::error::Error;
use crate::pawnio::PawnIo;

pub const OP_SET_CORE_OFFSET: u32 = 0x35;
pub const OP_RESET_ALL_OFFSETS: u32 = 0x36;
pub const OP_GET_CORE_OFFSET: u32 = 0x48;

pub const OFFSET_MIN: i32 = -200;
pub const OFFSET_MAX: i32 = 0;

/// The SMU core mask supports core ids 0..15.
pub const MAX_CORES: usize = 16;

/// Codename enum value of Vermeer in the RyzenSMU PawnIO module.
pub const MODULE_CODENAME_VERMEER: i64 = 11;

// MP1 mailbox registers on Vermeer (also used for Matisse, Milan, Chagall, ...).
const MP1_CMD: u64 = 0x3B10_530;
const MP1_RSP: u64 = 0x3B10_57C;
const MP1_ARGS: u64 = 0x3B10_9C4;

const POLL_TIMEOUT: Duration = Duration::from_secs(1);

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

    fn read_reg(&self, address: u64) -> Result<u32, Error> {
        let output = self
            .pawn
            .execute("ioctl_read_smu_register", &[address], 1)?;
        output
            .first()
            .map(|value| *value as u32)
            .ok_or_else(|| Error::Smu(format!("reading SMU register {address:#x} returned no data")))
    }

    fn write_reg(&self, address: u64, value: u32) -> Result<(), Error> {
        self.pawn
            .execute("ioctl_write_smu_register", &[address, value as u64], 0)?;
        Ok(())
    }

    fn wait_for_nonzero(&self, register: u64, what: &str) -> Result<u32, Error> {
        let deadline = Instant::now() + POLL_TIMEOUT;
        loop {
            let value = self.read_reg(register)?;
            if value != 0 {
                return Ok(value);
            }
            if Instant::now() >= deadline {
                return Err(Error::Smu(format!("timed out waiting for the SMU {what}")));
            }
            std::thread::yield_now();
        }
    }

    /// Send a command to the MP1 mailbox and return the response arguments.
    fn send_mp1(&self, op: u32, args: [u32; 6]) -> Result<[u32; 6], Error> {
        self.pawn.with_pci_lock(|| {
            // The SMU requires the previous response to be consumed (RSP != 0)
            // before a new command can be issued.
            self.wait_for_nonzero(MP1_RSP, "mailbox to become idle")?;
            self.write_reg(MP1_RSP, 0)?;

            for (index, value) in args.iter().enumerate() {
                self.write_reg(MP1_ARGS + (index as u64) * 4, *value)?;
            }

            self.write_reg(MP1_CMD, op)?;

            let status = self.wait_for_nonzero(MP1_RSP, "command response")?;
            if status != 0x01 {
                return Err(Error::Smu(format!(
                    "command 0x{op:02X} failed: {} (0x{status:02X})",
                    status_name(status)
                )));
            }

            let mut result = [0u32; 6];
            for (index, slot) in result.iter_mut().enumerate() {
                *slot = self.read_reg(MP1_ARGS + (index as u64) * 4)?;
            }
            Ok(result)
        })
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
        let args = [core_mask(core)? as u32, 0, 0, 0, 0, 0];
        let result = self.send_mp1(OP_GET_CORE_OFFSET, args)?;
        Ok(decode_offset(result[0]))
    }

    pub fn set_core_offset(&self, core: usize, offset: i32) -> Result<(), Error> {
        if !(OFFSET_MIN..=OFFSET_MAX).contains(&offset) {
            return Err(Error::Smu(format!(
                "offset {offset} mV is outside the supported range {OFFSET_MIN}..{OFFSET_MAX}"
            )));
        }
        let arg = (core_mask(core)? as u32) | ((offset as u32) & 0xFFFF);
        self.send_mp1(OP_SET_CORE_OFFSET, [arg, 0, 0, 0, 0, 0])?;
        Ok(())
    }

    pub fn reset_all_offsets(&self) -> Result<(), Error> {
        self.send_mp1(OP_RESET_ALL_OFFSETS, [0; 6])?;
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

pub fn status_name(status: u32) -> &'static str {
    match status {
        0x01 => "OK",
        0xFC => "REJECTED - BUSY",
        0xFD => "REJECTED - PREREQUISITE UNMET",
        0xFE => "UNKNOWN COMMAND",
        0xFF => "FAILED",
        _ => "UNKNOWN STATUS",
    }
}

/// Encode the core id into the SMU core mask used as the first argument.
pub fn core_mask(core_id: usize) -> Result<u64, Error> {
    if core_id >= MAX_CORES {
        return Err(Error::Smu(format!("core id out of range: {core_id}")));
    }
    let id = core_id as u64;
    Ok((((id & 8) << 5) | (id & 7)) << 20)
}

/// Decode a Curve Optimizer offset response.
///
/// The offset lives in the low 16 bits of the response word (two's
/// complement), matching the 16-bit write mask. Masking before sign
/// extension avoids stray upper bits turning a negative offset into a large
/// positive number.
pub fn decode_offset(value: u32) -> i32 {
    (value & 0xFFFF) as u16 as i16 as i32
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
    fn offset_decoding_handles_16_and_32_bit_values() {
        assert_eq!(decode_offset(0xFFFF_FFE2), -30);
        assert_eq!(decode_offset(0x0000_FFE2), -30);
        assert_eq!(decode_offset(0x0000_0000), 0);
        assert_eq!(decode_offset(0x0000_001E), 30);
        assert_eq!(decode_offset(0xABCD_0000), 0);
    }

    #[test]
    fn status_names() {
        assert_eq!(status_name(0x01), "OK");
        assert_eq!(status_name(0xFD), "REJECTED - PREREQUISITE UNMET");
    }
}
