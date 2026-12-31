//! Ryzen Curve Optimizer undervolting tool for Windows.
//!
//! Talks to the SMU through the PawnIO driver and the official signed
//! `RyzenSMU.bin` module, applying the generation-specific Curve Optimizer
//! commands for Ryzen 5000 / 7000 / 9000 desktop and APU families.

pub mod autostart;
pub mod bootguard;
pub mod caps;
pub mod config;
pub mod cpu;
pub mod error;
pub mod pawnio;
pub mod smu;
pub mod update;
pub mod win;

pub use error::Error;
