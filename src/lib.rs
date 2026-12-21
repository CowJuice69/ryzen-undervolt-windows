//! Minimal Ryzen Curve Optimizer undervolting tool for Windows.
//!
//! Talks to the SMU through the PawnIO driver and the official signed
//! `RyzenSMU.bin` module, applying the same Vermeer SMU commands used by the
//! Linux `ryzen-undervolt` tool.

pub mod autostart;
pub mod config;
pub mod cpu;
pub mod error;
pub mod pawnio;
pub mod smu;
pub mod win;

pub use error::Error;
