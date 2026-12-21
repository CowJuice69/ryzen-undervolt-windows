//! CPU detection via CPUID and classification into SMU capability sets.

use crate::caps::{self, PlatformCaps};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Command table verified by this tool on real hardware (Vermeer / 5700X3D).
    Verified,
    /// Command table derived from ZenStates-Core/zensmu (community-verified upstream).
    Supported,
    /// No Curve Optimizer support (Zen 1/Zen 2, server parts, unknown CPUs).
    Unsupported,
}

impl Support {
    pub fn as_str(self) -> &'static str {
        match self {
            Support::Verified => "verified",
            Support::Supported => "supported",
            Support::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CpuInfo {
    pub vendor: String,
    pub family: u32,
    pub model: u32,
    pub cores: usize,
    pub codename: &'static str,
    pub support: Support,
    pub caps: Option<PlatformCaps>,
}

impl CpuInfo {
    pub fn description(&self) -> String {
        format!(
            "{} (family {:#x}, model {:#x}, {} physical cores)",
            self.codename, self.family, self.model, self.cores
        )
    }

    /// Whether Curve Optimizer commands are available for this CPU.
    pub fn is_supported(&self) -> bool {
        self.caps.is_some()
    }
}

/// Classify an AMD family/model pair.
pub fn classify(vendor: &str, family: u32, model: u32) -> (&'static str, Support, Option<PlatformCaps>) {
    if vendor != "AuthenticAMD" {
        return ("Non-AMD", Support::Unsupported, None);
    }
    match (family, model) {
        // Zen 3
        (25, 33) => ("Vermeer", Support::Verified, Some(caps::zen3_desktop())),
        (25, 8) => ("Chagall", Support::Supported, Some(caps::zen3_desktop())),
        (25, 80) => ("Cezanne", Support::Supported, Some(caps::cezanne())),
        // Zen 3+ / Zen 4 mobile
        (25, 68) => ("Rembrandt", Support::Supported, Some(caps::rembrandt())),
        // Zen 4 APUs
        (25, 116) | (25, 117) => ("Phoenix", Support::Supported, Some(caps::phoenix())),
        (25, 120) => ("Phoenix 2", Support::Supported, Some(caps::phoenix())),
        (25, 124) => ("Hawk Point", Support::Supported, Some(caps::phoenix())),
        // Zen 4 desktop / HEDT
        (25, 97) => ("Raphael / Dragon Range", Support::Supported, Some(caps::zen4_desktop())),
        (25, 24) => ("Storm Peak", Support::Supported, Some(caps::zen4_desktop())),
        // Zen 5 desktop / HEDT
        (26, 68) => ("Granite Ridge / Fire Range", Support::Supported, Some(caps::zen5_desktop())),
        (26, 8) => ("Shimada Peak", Support::Supported, Some(caps::shimada_peak())),
        // Zen 5 APUs
        (26, 32) | (26, 36) => ("Strix Point", Support::Supported, Some(caps::strix_apu())),
        (26, 96) => ("Krackan Point", Support::Supported, Some(caps::strix_apu())),
        (26, 104) => ("Krackan Point 2", Support::Supported, Some(caps::strix_apu())),
        (26, 112) => ("Strix Halo", Support::Supported, Some(caps::strix_apu())),
        // Consoles / handhelds
        (23, 144) | (23, 145) => ("Van Gogh", Support::Supported, Some(caps::vangogh())),
        (23, 71) => ("Cyan Skillfish", Support::Supported, Some(caps::cyan_skillfish())),

        // Known CPUs without Curve Optimizer support.
        (23, 1) => ("Summit Ridge / Naples / Whitehaven", Support::Unsupported, None),
        (23, 8) => ("Pinnacle Ridge / Colfax", Support::Unsupported, None),
        (23, 17) => ("Raven Ridge", Support::Unsupported, None),
        (23, 24) => ("Picasso / Raven Ridge 2", Support::Unsupported, None),
        (23, 32) => ("Dali", Support::Unsupported, None),
        (23, 49) => ("Matisse / Castle Peak / Rome", Support::Unsupported, None),
        (23, 96) => ("Renoir", Support::Unsupported, None),
        (23, 104) => ("Lucienne", Support::Unsupported, None),
        (23, 113) => ("Matisse", Support::Unsupported, None),
        (23, 152) => ("Mero", Support::Unsupported, None),
        (23, 160) => ("Mendocino", Support::Unsupported, None),
        (25, 0) | (25, 1) => ("Milan", Support::Unsupported, None),
        (25, 17) => ("Genoa", Support::Unsupported, None),
        (26, 2) => ("Turin", Support::Unsupported, None),
        (26, 17) => ("Turin Dense", Support::Unsupported, None),
        _ => ("Unknown", Support::Unsupported, None),
    }
}

/// Decode family and model from CPUID leaf 1 EAX.
pub fn parse_family_model(eax: u32) -> (u32, u32) {
    let base_family = (eax >> 8) & 0xF;
    let ext_family = (eax >> 20) & 0xFF;
    let family = if base_family == 0xF {
        base_family + ext_family
    } else {
        base_family
    };

    let base_model = (eax >> 4) & 0xF;
    let ext_model = (eax >> 16) & 0xF;
    let model = if base_family == 0x6 || base_family == 0xF {
        base_model | (ext_model << 4)
    } else {
        base_model
    };
    (family, model)
}

pub fn detect() -> CpuInfo {
    #[cfg(target_arch = "x86_64")]
    let (vendor, family, model) = {
        use std::arch::x86_64::__cpuid;
        let leaf0 = __cpuid(0);
        let mut bytes = Vec::with_capacity(12);
        bytes.extend_from_slice(&leaf0.ebx.to_le_bytes());
        bytes.extend_from_slice(&leaf0.edx.to_le_bytes());
        bytes.extend_from_slice(&leaf0.ecx.to_le_bytes());
        let vendor = String::from_utf8_lossy(&bytes)
            .trim_end_matches('\0')
            .to_string();
        let leaf1 = __cpuid(1);
        let (family, model) = parse_family_model(leaf1.eax);
        (vendor, family, model)
    };

    #[cfg(not(target_arch = "x86_64"))]
    let (vendor, family, model) = (String::from("unknown"), 0u32, 0u32);

    let cores = physical_core_count();
    let (codename, support, caps) = classify(&vendor, family, model);
    CpuInfo {
        vendor,
        family,
        model,
        cores,
        codename,
        support,
        caps,
    }
}

fn logical_cpu_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

#[cfg(windows)]
fn physical_core_count() -> usize {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
    };

    unsafe {
        let mut len: u32 = 0;
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len);
        if len == 0 {
            return logical_cpu_count();
        }
        let mut buffer = vec![0u8; len as usize];
        if GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr() as *mut _,
            &mut len,
        ) == 0
        {
            return logical_cpu_count();
        }

        let total = len as usize;
        let mut count = 0usize;
        let mut offset = 0usize;
        let wanted = RelationProcessorCore as u32;
        while offset + 8 <= total {
            let relationship = u32::from_ne_bytes(buffer[offset..offset + 4].try_into().unwrap());
            let size = u32::from_ne_bytes(buffer[offset + 4..offset + 8].try_into().unwrap()) as usize;
            if size == 0 || offset + size > total {
                break;
            }
            if relationship == wanted {
                count += 1;
            }
            offset += size;
        }
        if count > 0 {
            count
        } else {
            logical_cpu_count()
        }
    }
}

#[cfg(not(windows))]
fn physical_core_count() -> usize {
    logical_cpu_count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::Mb;

    #[test]
    fn vermeer_5700x3d_is_verified() {
        let (name, support, caps) = classify("AuthenticAMD", 25, 33);
        assert_eq!(name, "Vermeer");
        assert_eq!(support, Support::Verified);
        let caps = caps.unwrap();
        assert_eq!(caps.min, -30);
        let get = caps.get.unwrap().primary;
        assert_eq!((get.mb, get.op), (Mb::Mp1, 0x48));
    }

    #[test]
    fn cezanne_is_supported_apu() {
        let (name, support, caps) = classify("AuthenticAMD", 25, 80);
        assert_eq!(name, "Cezanne");
        assert_eq!(support, Support::Supported);
        let caps = caps.unwrap();
        assert!(caps.apu);
        assert_eq!(caps.get.unwrap().primary.op, 0xC3);
        assert_eq!(caps.set_per_core.unwrap().primary.op, 0x54);
    }

    #[test]
    fn raphael_uses_rsmu_co_commands() {
        let (_, support, caps) = classify("AuthenticAMD", 25, 97);
        assert_eq!(support, Support::Supported);
        let caps = caps.unwrap();
        assert_eq!((caps.get.unwrap().primary.mb, caps.get.unwrap().primary.op), (Mb::Rsmu, 0xD5));
        assert_eq!((caps.set_per_core.unwrap().primary.mb, caps.set_per_core.unwrap().primary.op), (Mb::Rsmu, 0x06));
        assert_eq!(caps.set_per_core.unwrap().fallback.unwrap().op, 0x35);
    }

    #[test]
    fn granite_ridge_extends_zen4_bounds() {
        let caps = classify("AuthenticAMD", 26, 68).2.unwrap();
        assert_eq!((caps.min, caps.max), (-60, 50));
    }

    #[test]
    fn strix_point_has_no_readback() {
        let caps = classify("AuthenticAMD", 26, 32).2.unwrap();
        assert!(caps.get.is_none());
        assert_eq!(caps.set_per_core.unwrap().primary.op, 0x4B);
    }

    #[test]
    fn shimada_peak_is_rsmu_only() {
        let caps = classify("AuthenticAMD", 26, 8).2.unwrap();
        assert!(caps.mp1.is_none());
        assert_eq!(caps.get.unwrap().primary.op, 0xA3);
    }

    #[test]
    fn matisse_has_no_curve_optimizer() {
        let (name, support, caps) = classify("AuthenticAMD", 23, 113);
        assert_eq!(name, "Matisse");
        assert_eq!(support, Support::Unsupported);
        assert!(caps.is_none());
    }

    #[test]
    fn intel_is_unsupported() {
        assert_eq!(classify("GenuineIntel", 6, 158), ("Non-AMD", Support::Unsupported, None));
    }

    #[test]
    fn decodes_family_19h_model_21h() {
        let eax = (0xAu32 << 20) | (0x2u32 << 16) | (0xFu32 << 8) | (0x1u32 << 4);
        assert_eq!(parse_family_model(eax), (25, 33));
    }
}
