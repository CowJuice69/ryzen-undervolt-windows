//! Per-generation AMD SMU capability tables for Curve Optimizer control.
//!
//! The SMU mailbox addresses and opcodes are reverse-engineered; the tables
//! below are derived from irusanov/ZenStates-Core (`Hardware/Smu/Settings`) and
//! brauliobo/zensmu (`crates/zensmu-core/src/hw/profiles`), cross-checked with
//! the ryzen_smu driver used by the Linux version of this tool.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mb {
    Rsmu,
    Mp1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcode {
    pub mb: Mb,
    pub op: u32,
}

pub const fn r(op: u32) -> Opcode {
    Opcode { mb: Mb::Rsmu, op }
}

pub const fn m(op: u32) -> Opcode {
    Opcode { mb: Mb::Mp1, op }
}

/// Primary opcode with an optional fallback on the other mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualOp {
    pub primary: Opcode,
    pub fallback: Option<Opcode>,
}

pub const fn one(op: Opcode) -> DualOp {
    DualOp {
        primary: op,
        fallback: None,
    }
}

pub const fn dual(primary: Opcode, fallback: Opcode) -> DualOp {
    DualOp {
        primary,
        fallback: Some(fallback),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mbox {
    pub cmd: u64,
    pub rsp: u64,
    pub args: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformCaps {
    pub rsmu: Mbox,
    pub mp1: Option<Mbox>,
    /// Per-core Curve Optimizer read (optional: some APUs do not expose it).
    pub get: Option<DualOp>,
    /// Per-core Curve Optimizer write (optional: some platforms only have all-core).
    pub set_per_core: Option<DualOp>,
    /// All-core Curve Optimizer write (arg0 = margin in the low 16 bits); also used for reset.
    pub set_all: Option<DualOp>,
    /// Supported offset range in Curve Optimizer steps (labelled mV).
    pub min: i32,
    pub max: i32,
    /// Values below this trigger the "aggressive" warning / confirmation.
    pub soft_min: i32,
    /// APU-style core masks (core index in bits 20..23) instead of CCD/slot masks.
    pub apu: bool,
}

// Desktop (Zen 3 / Zen 4 / Zen 5) mailboxes.
const DESKTOP_RSMU: Mbox = Mbox {
    cmd: 0x3B10_524,
    rsp: 0x3B10_570,
    args: 0x3B10_A40,
};
const DESKTOP_MP1: Mbox = Mbox {
    cmd: 0x3B10_530,
    rsp: 0x3B10_57C,
    args: 0x3B10_9C4,
};
// Threadripper 9000 (Shimada Peak): RSMU only, different mailbox base.
const SHIMADA_RSMU: Mbox = Mbox {
    cmd: 0x3B10_924,
    rsp: 0x3B10_970,
    args: 0x3B10_A40,
};
// APU family-1 mailboxes (Renoir through Strix Halo).
const APU_RSMU: Mbox = Mbox {
    cmd: 0x3B10_A20,
    rsp: 0x3B10_A80,
    args: 0x3B10_A88,
};
const APU_MP1: Mbox = Mbox {
    cmd: 0x3B10_528,
    rsp: 0x3B10_564,
    args: 0x3B10_998,
};
const APU_MP1_PHOENIX: Mbox = Mbox {
    cmd: 0x3B10_528,
    rsp: 0x3B10_578,
    args: 0x3B10_998,
};
const APU_MP1_STRIX: Mbox = Mbox {
    cmd: 0x3B10_928,
    rsp: 0x3B10_978,
    args: 0x3B10_998,
};

/// Zen 3 desktop (Vermeer, Chagall).
///
/// MP1 0x48 is the read command verified on Ryzen 7 5700X3D (SMU 56.78.0);
/// RSMU 0x7C is the fallback used on other Vermeer firmware/CPUs.
pub const fn zen3_desktop() -> PlatformCaps {
    PlatformCaps {
        rsmu: DESKTOP_RSMU,
        mp1: Some(DESKTOP_MP1),
        get: Some(dual(m(0x48), r(0x7C))),
        set_per_core: Some(dual(m(0x35), r(0x0A))),
        set_all: Some(dual(m(0x36), r(0x0B))),
        min: -30,
        max: 30,
        soft_min: -25,
        apu: false,
    }
}

/// Zen 4 desktop / HEDT (Raphael, Dragon Range, Storm Peak).
pub const fn zen4_desktop() -> PlatformCaps {
    PlatformCaps {
        rsmu: DESKTOP_RSMU,
        mp1: Some(DESKTOP_MP1),
        get: Some(one(r(0xD5))),
        set_per_core: Some(dual(r(0x06), m(0x35))),
        set_all: Some(dual(r(0x07), m(0x36))),
        min: -50,
        max: 50,
        soft_min: -35,
        apu: false,
    }
}

/// Zen 5 desktop / mobile chiplet (Granite Ridge, Fire Range).
pub const fn zen5_desktop() -> PlatformCaps {
    PlatformCaps {
        min: -60,
        ..zen4_desktop()
    }
}

/// Zen 5 Threadripper (Shimada Peak): RSMU only, get opcode 0xA3.
pub const fn shimada_peak() -> PlatformCaps {
    PlatformCaps {
        rsmu: SHIMADA_RSMU,
        mp1: None,
        get: Some(one(r(0xA3))),
        set_per_core: Some(one(r(0x06))),
        set_all: Some(one(r(0x07))),
        min: -50,
        max: 50,
        soft_min: -35,
        apu: false,
    }
}

/// Zen 3 APU (Cezanne: Ryzen 5000G).
pub const fn cezanne() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: Some(APU_MP1),
        get: Some(one(r(0xC3))),
        set_per_core: Some(dual(m(0x54), r(0x52))),
        set_all: Some(dual(m(0x55), r(0xB1))),
        min: -30,
        max: 30,
        soft_min: -25,
        apu: true,
    }
}

/// Zen 3+ / Zen 4 mobile APU (Rembrandt: Ryzen 6000).
pub const fn rembrandt() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: Some(APU_MP1_PHOENIX),
        get: Some(one(r(0x2F))),
        set_per_core: Some(dual(r(0x53), m(0x4B))),
        set_all: Some(dual(r(0x5D), m(0x4C))),
        min: -30,
        max: 30,
        soft_min: -25,
        apu: true,
    }
}

/// Zen 4 APU (Phoenix, Phoenix 2, Hawk Point: Ryzen 7040/8040/...).
pub const fn phoenix() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: Some(APU_MP1_PHOENIX),
        get: Some(one(r(0xE1))),
        set_per_core: Some(dual(r(0x53), m(0x4B))),
        set_all: Some(dual(r(0x5D), m(0x4C))),
        min: -50,
        max: 50,
        soft_min: -35,
        apu: true,
    }
}

/// Zen 5 APUs (Strix Point, Strix Halo, Krackan Point).
///
/// These do not expose a reliable per-core CO readback opcode, so writes are
/// reported as applied without verification.
pub const fn strix_apu() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: Some(APU_MP1_STRIX),
        get: None,
        set_per_core: Some(dual(m(0x4B), r(0x53))),
        set_all: Some(dual(m(0x4C), r(0x5D))),
        min: -50,
        max: 50,
        soft_min: -35,
        apu: true,
    }
}

/// Van Gogh (Steam Deck): MP1 write only, no readback.
pub const fn vangogh() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: Some(APU_MP1_PHOENIX),
        get: None,
        set_per_core: Some(one(m(0x4B))),
        set_all: Some(one(m(0x4C))),
        min: -30,
        max: 30,
        soft_min: -25,
        apu: true,
    }
}

/// Cyan Skillfish / Oberon (AMD BC-250): RSMU-only all-core undervolt opcode.
pub const fn cyan_skillfish() -> PlatformCaps {
    PlatformCaps {
        rsmu: APU_RSMU,
        mp1: None,
        get: None,
        set_per_core: None,
        set_all: Some(one(r(0x50))),
        min: -50,
        max: 0,
        soft_min: -35,
        apu: true,
    }
}
