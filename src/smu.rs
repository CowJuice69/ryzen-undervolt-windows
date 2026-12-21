//! Ryzen SMU Curve Optimizer commands using the per-generation capability
//! tables in [`crate::caps`].
//!
//! Commands are sent through the RSMU or MP1 mailboxes exposed by the PawnIO
//! RyzenSMU module (`ioctl_read_smu_register` / `ioctl_write_smu_register`),
//! using the same handshake as `ryzen_smu` and ZenStates:
//! wait for RSP != 0, clear RSP, write the six arguments, write the command,
//! poll RSP until non-zero, then read the arguments back.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use crate::caps::{DualOp, Mb, Mbox, Opcode, PlatformCaps};
use crate::error::Error;
use crate::pawnio::PawnIo;

/// Maximum core mask slots: 16 CCDs x 8 slots (Threadripper 9000 has 12 CCDs).
pub const MAX_CORES: usize = 128;
const MAX_CCDS: u32 = 16;
const SLOTS_PER_CCD: u32 = 8;

/// Codename enum value of Vermeer in the RyzenSMU PawnIO module.
pub const MODULE_CODENAME_VERMEER: i64 = 11;

const POLL_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreResult {
    pub core: usize,
    pub requested: i32,
    /// Read-back value, or `None` when the platform has no CO readback.
    pub actual: Option<i32>,
    /// True when the write succeeded and (if readback is available) it matched.
    pub ok: bool,
    pub error: Option<String>,
}

pub struct Smu {
    pawn: PawnIo,
    caps: PlatformCaps,
    physical_cores: usize,
    masks: RefCell<Option<Vec<u32>>>,
}

impl Smu {
    pub fn open(caps: PlatformCaps, physical_cores: usize) -> Result<Self, Error> {
        Ok(Smu {
            pawn: PawnIo::open()?,
            caps,
            physical_cores: physical_cores.clamp(1, MAX_CORES),
            masks: RefCell::new(None),
        })
    }

    pub fn caps(&self) -> &PlatformCaps {
        &self.caps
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

    fn mailbox(&self, mb: Mb) -> Result<Mbox, Error> {
        match mb {
            Mb::Rsmu => Ok(self.caps.rsmu),
            Mb::Mp1 => self
                .caps
                .mp1
                .ok_or_else(|| Error::Smu("MP1 mailbox is not available on this platform".to_string())),
        }
    }

    fn mailbox_name(mb: Mb) -> &'static str {
        match mb {
            Mb::Rsmu => "RSMU",
            Mb::Mp1 => "MP1",
        }
    }

    /// Send a command to a specific mailbox and return the response arguments.
    fn send_raw(&self, op: Opcode, args: [u32; 6]) -> Result<[u32; 6], Error> {
        let mailbox = self.mailbox(op.mb)?;
        self.pawn.with_pci_lock(|| {
            // The SMU requires the previous response to be consumed (RSP != 0)
            // before a new command can be issued.
            self.wait_for_nonzero(mailbox.rsp, "mailbox to become idle")?;
            self.write_reg(mailbox.rsp, 0)?;

            for (index, value) in args.iter().enumerate() {
                self.write_reg(mailbox.args + (index as u64) * 4, *value)?;
            }

            self.write_reg(mailbox.cmd, op.op)?;

            let status = self.wait_for_nonzero(mailbox.rsp, "command response")?;
            if status != 0x01 {
                return Err(Error::SmuRejected {
                    mailbox: Self::mailbox_name(op.mb),
                    opcode: op.op,
                    status,
                });
            }

            let mut result = [0u32; 6];
            for (index, slot) in result.iter_mut().enumerate() {
                *slot = self.read_reg(mailbox.args + (index as u64) * 4)?;
            }
            Ok(result)
        })
    }

    /// Send a command trying the primary opcode/mailbox first and the fallback
    /// when the SMU rejects it.
    fn send_dual(&self, op: &DualOp, args: [u32; 6]) -> Result<[u32; 6], Error> {
        match self.send_raw(op.primary, args) {
            Ok(result) => Ok(result),
            Err(rejected @ Error::SmuRejected { .. }) => match op.fallback {
                Some(fallback) => self.send_raw(fallback, args),
                None => Err(rejected),
            },
            Err(other) => Err(other),
        }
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

    /// Discover the SMU core masks for each physical core.
    ///
    /// When readback is available, probe the SMU so harvested dies (for
    /// example a 12-core Ryzen 9 with 6 active slots per CCD) are mapped to
    /// their real silicon slots. Otherwise fall back to sequential masks.
    fn core_masks(&self) -> Vec<u32> {
        if let Some(masks) = self.masks.borrow().as_ref() {
            return masks.clone();
        }
        let masks = self.resolve_masks();
        *self.masks.borrow_mut() = Some(masks.clone());
        masks
    }

    fn resolve_masks(&self) -> Vec<u32> {
        let cores = self.physical_cores;
        if let Some(get_op) = self.caps.get {
            let mut found = Vec::with_capacity(cores);
            if self.caps.apu {
                for slot in 0..MAX_CORES as u32 {
                    let mask = slot << 20;
                    match self.send_dual(&get_op, [mask, 0, 0, 0, 0, 0]) {
                        Ok(_) => {
                            found.push(mask);
                            if found.len() == cores {
                                return found;
                            }
                        }
                        Err(Error::SmuRejected { .. }) => continue,
                        Err(_) => break,
                    }
                }
            } else {
                'ccds: for ccd in 0..MAX_CCDS {
                    for slot in 0..SLOTS_PER_CCD {
                        let mask = (ccd << 28) | (slot << 20);
                        match self.send_dual(&get_op, [mask, 0, 0, 0, 0, 0]) {
                            Ok(_) => {
                                found.push(mask);
                                if found.len() == cores {
                                    return found;
                                }
                            }
                            Err(Error::SmuRejected { .. }) => continue,
                            Err(_) => break 'ccds,
                        }
                    }
                }
            }
            if found.len() == cores {
                return found;
            }
        }
        self.sequential_masks()
    }

    fn sequential_masks(&self) -> Vec<u32> {
        (0..self.physical_cores)
            .map(|core| {
                let core = core as u32;
                if self.caps.apu {
                    core << 20
                } else {
                    ((core / 8) << 28) | ((core % 8) << 20)
                }
            })
            .collect()
    }

    pub fn target_count(&self) -> usize {
        self.core_masks().len()
    }

    pub fn get_core_offset(&self, core: usize) -> Result<i32, Error> {
        let get_op = self
            .caps
            .get
            .ok_or_else(|| Error::Unsupported("this CPU does not provide Curve Optimizer readback".to_string()))?;
        let masks = self.core_masks();
        let mask = *masks
            .get(core)
            .ok_or_else(|| Error::Smu(format!("core index {core} is out of range")))?;

        let result = self.send_dual(&get_op, [mask, 0, 0, 0, 0, 0])?;

        // Guard against the SMU (or a broken mailbox) echoing the input mask
        // back unchanged instead of returning an offset.
        if mask & 0xFFFF_0000 != 0 && result[0] == mask {
            return Err(Error::Smu(format!(
                "SMU echoed the core mask back (0x{mask:08X}); readback is not reliable"
            )));
        }
        Ok(decode_offset(result[0]))
    }

    fn set_core_offset(&self, core: usize, offset: i32) -> Result<(), Error> {
        let op = self
            .caps
            .set_per_core
            .ok_or_else(|| Error::Unsupported("this CPU does not support per-core offsets".to_string()))?;
        let masks = self.core_masks();
        let mask = *masks
            .get(core)
            .ok_or_else(|| Error::Smu(format!("core index {core} is out of range")))?;
        let arg = (mask & 0xFFF0_0000) | ((offset as u32) & 0xFFFF);
        self.send_dual(&op, [arg, 0, 0, 0, 0, 0])?;
        Ok(())
    }

    fn set_all_offsets(&self, offset: i32) -> Result<(), Error> {
        let op = self
            .caps
            .set_all
            .ok_or_else(|| Error::Unsupported("this CPU does not support setting offsets".to_string()))?;
        self.send_dual(&op, [(offset as u32) & 0xFFFF, 0, 0, 0, 0, 0])?;
        Ok(())
    }

    pub fn reset_all_offsets(&self) -> Result<(), Error> {
        self.set_all_offsets(0)
    }

    pub fn apply_offset(&self, offset: i32, cores: usize) -> Result<Vec<CoreResult>, Error> {
        if !(self.caps.min..=self.caps.max).contains(&offset) {
            return Err(Error::Smu(format!(
                "offset {offset} mV is outside the supported range {}..{} for this CPU",
                self.caps.min, self.caps.max
            )));
        }
        let targets = cores.min(self.target_count());
        if targets == 0 {
            return Err(Error::Smu("no cores to apply the offset to".to_string()));
        }

        let mut results = Vec::with_capacity(targets);
        let has_readback = self.caps.get.is_some();

        if self.caps.set_per_core.is_some() {
            for core in 0..targets {
                let mut entry = CoreResult {
                    core,
                    requested: offset,
                    actual: None,
                    ok: false,
                    error: None,
                };
                match self.set_core_offset(core, offset) {
                    Ok(()) => {
                        if has_readback {
                            match self.get_core_offset(core) {
                                Ok(readback) => {
                                    entry.actual = Some(readback);
                                    entry.ok = readback == offset;
                                }
                                Err(err) => entry.error = Some(err.to_string()),
                            }
                        } else {
                            // No reliable readback on this platform: trust the accepted write.
                            entry.ok = true;
                        }
                    }
                    Err(err) => entry.error = Some(err.to_string()),
                }
                results.push(entry);
                std::thread::sleep(Duration::from_millis(50));
            }
        } else {
            // Platforms that only expose an all-core opcode (e.g. Cyan Skillfish).
            match self.set_all_offsets(offset) {
                Ok(()) => {
                    for core in 0..targets {
                        results.push(CoreResult {
                            core,
                            requested: offset,
                            actual: None,
                            ok: true,
                            error: None,
                        });
                    }
                }
                Err(err) => {
                    for core in 0..targets {
                        results.push(CoreResult {
                            core,
                            requested: offset,
                            actual: None,
                            ok: false,
                            error: Some(err.to_string()),
                        });
                    }
                }
            }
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

/// Encode the core id into the SMU core mask used as the first argument
/// (legacy CCD/slot layout; APUs and discovered masks are handled elsewhere).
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
/// complement), matching the 16-bit write mask.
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
        assert!(core_mask(MAX_CORES).is_err());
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
