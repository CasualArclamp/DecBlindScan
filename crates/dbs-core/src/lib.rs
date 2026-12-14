// made by CasualArclamp
//! DecBlindScan core: the types that the GUI and the front ends share.
//!
//! - [`carrier`]: one carrier that a blind scan found, and its DVB-S/S2 parameters.
//! - [`dvbs2`]: useful bit rates from the PL frame layout (ETSI EN 302 307-1).
//! - [`lnb`]: RF to IF arithmetic for a universal LNB, with 22 kHz and V/H.
//! - [`frontend`]: the [`frontend::Frontend`] trait that a receiver implements.
//! - [`sim`]: a simulated receiver, for the GUI and the tests (no hardware).

pub mod bbframe;
pub mod carrier;
pub mod dvbs2;
pub mod frontend;
pub mod lnb;
pub mod peaks;
pub mod sim;
pub mod ts;

pub use carrier::{Carrier, Coding, Fec, Modulation, Pol, RollOff, Standard};
pub use frontend::{
    BlindMode, COMMON_GOLD_CODES, Frontend, PlScrambling, RfPoint, ScanEvent, ScanRange,
    SignalInfo, TsReader, pls_search_order,
};
pub use lnb::{Diseqc, Lnb};
