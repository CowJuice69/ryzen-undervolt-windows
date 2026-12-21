//! CPU detection via CPUID and the Windows logical processor topology.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    Untested,
    Unsupported,
}

impl Support {
    pub fn as_str(self) -> &'static str {
        match self {
            Support::Supported => "supported",
            Support::Untested => "untested",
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
}

impl CpuInfo {
    pub fn description(&self) -> String {
        format!(
            "{} (family {:#x}, model {:#x}, {} physical cores)",
            self.codename, self.family, self.model, self.cores
        )
    }
}

/// Classify an AMD family/model pair. Vermeer is the only confirmed family.
pub fn classify(vendor: &str, family: u32, model: u32) -> (&'static str, Support) {
    if vendor != "AuthenticAMD" {
        return ("Non-AMD", Support::Unsupported);
    }
    match (family, model) {
        (25, 33) => ("Vermeer", Support::Supported),
        (25, 80) => ("Cezanne", Support::Untested),
        (23, 113) => ("Matisse", Support::Unsupported),
        (23, 96) => ("Renoir", Support::Unsupported),
        (25, 97) => ("Raphael", Support::Unsupported),
        (26, 68) => ("Granite Ridge", Support::Unsupported),
        _ => ("Unknown", Support::Unsupported),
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
    let (codename, support) = classify(&vendor, family, model);
    CpuInfo {
        vendor,
        family,
        model,
        cores,
        codename,
        support,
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

    #[test]
    fn vermeer_5700x3d_is_supported() {
        assert_eq!(classify("AuthenticAMD", 25, 33), ("Vermeer", Support::Supported));
    }

    #[test]
    fn cezanne_is_untested() {
        assert_eq!(classify("AuthenticAMD", 25, 80), ("Cezanne", Support::Untested));
    }

    #[test]
    fn matisse_is_unsupported() {
        assert_eq!(classify("AuthenticAMD", 23, 113), ("Matisse", Support::Unsupported));
    }

    #[test]
    fn intel_is_unsupported() {
        assert_eq!(classify("GenuineIntel", 6, 158), ("Non-AMD", Support::Unsupported));
    }

    #[test]
    fn decodes_family_19h_model_21h() {
        // base family 0xF, ext family 0xA -> 0x19; base model 0x1, ext model 0x2 -> 0x21
        let eax = (0xAu32 << 20) | (0x2u32 << 16) | (0xFu32 << 8) | (0x1u32 << 4);
        assert_eq!(parse_family_model(eax), (25, 33));
    }
}
