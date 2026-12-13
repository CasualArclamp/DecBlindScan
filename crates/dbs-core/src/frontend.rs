// made by CasualArclamp
//! The receiver interface. The TBS BDA back end, the Linux DVB back end and the
//! simulator all implement [`Frontend`]. One tuner does one job at a time, so
//! every call blocks; the GUI runs them on a worker thread.

use crate::carrier::{Carrier, Pol};
use crate::lnb::Lnb;

/// One blind-scan range: RF start and stop in kHz on one polarisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanRange {
    pub start_khz: u32,
    pub stop_khz: u32,
    pub pol: Pol,
}

impl ScanRange {
    pub fn span_khz(&self) -> u32 {
        self.stop_khz.saturating_sub(self.start_khz)
    }
}

/// What a scan reports while it runs.
#[derive(Debug, Clone, PartialEq)]
pub enum ScanEvent {
    /// The search is at this RF frequency.
    Progress {
        at_khz: u32,
    },
    Found(Carrier),
    Log(String),
}

/// The demodulator status, as the EBSpro status bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SignalInfo {
    pub present: bool,
    pub locked: bool,
    pub rf_level_dbm: f32,
    pub snr_db: f32,
    /// SNR above the threshold of the current MODCOD.
    pub margin_db: f32,
    /// Level and quality bars in percent.
    pub level_pct: u8,
    pub quality_pct: u8,
    pub pre_ber: f64,
    pub ber: f64,
    /// TS bit rate at the capture pin, bit/s.
    pub ts_bitrate: f64,
}

/// A satellite receiver.
pub trait Frontend: Send {
    /// The name that the device list shows.
    fn name(&self) -> String;

    /// Blind-scan one range. Call `event` for each step and each carrier;
    /// stop early when it returns `false` (the user pressed Stop).
    fn blind_scan(
        &mut self,
        lnb: &Lnb,
        range: &ScanRange,
        event: &mut dyn FnMut(ScanEvent) -> bool,
    ) -> Result<(), String>;

    /// Tune to a carrier and return the first status after the lock attempt.
    fn tune(&mut self, lnb: &Lnb, carrier: &Carrier) -> Result<SignalInfo, String>;

    /// The current status of the tuned carrier.
    fn signal(&mut self) -> Result<SignalInfo, String>;
}
