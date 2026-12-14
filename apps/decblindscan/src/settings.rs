// made by CasualArclamp
//! The settings file: the satellites (name, position, LNB with its DiSEqC
//! port, scan ranges, last scan results), the last device and satellite,
//! the blind scan mode and the window size.
//!
//! Place: `%APPDATA%\DecBlindScan\settings.json` (on Linux
//! `$XDG_CONFIG_HOME` or `~/.config`). `DBS_SETTINGS` names another file
//! (unattended checks use a scratch file).

use std::path::PathBuf;

use dbs_core::{BlindMode, Carrier, Lnb, Pol};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedRange {
    pub enabled: bool,
    pub start_mhz: f64,
    pub stop_mhz: f64,
    pub pol: Pol,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Satellite {
    pub name: String,
    /// Orbital position as text, for example "160.0E".
    #[serde(default)]
    pub position: String,
    pub lnb: Lnb,
    pub ranges: Vec<SavedRange>,
    /// The carriers of the last blind scan.
    #[serde(default)]
    pub carriers: Vec<Carrier>,
    /// When that scan ended, Unix seconds.
    #[serde(default)]
    pub scanned: Option<u64>,
}

impl Satellite {
    /// A universal LNB, high band, vertical on: the defaults of a new entry.
    pub fn new(name: &str) -> Self {
        let lnb = Lnb::default();
        let (lo, hi) = (lnb.switch_khz, lnb.rf_span_khz().1);
        let range = |enabled, pol| SavedRange {
            enabled,
            start_mhz: f64::from(lo) / 1000.0,
            stop_mhz: f64::from(hi) / 1000.0,
            pol,
        };
        Self {
            name: name.into(),
            position: String::new(),
            lnb,
            ranges: vec![range(true, Pol::V), range(false, Pol::H)],
            carriers: Vec::new(),
            scanned: None,
        }
    }

    /// "160.0E Optus D1", or the name alone.
    pub fn title(&self) -> String {
        if self.position.trim().is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.position.trim(), self.name)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub satellites: Vec<Satellite>,
    /// Index into `satellites`.
    pub satellite: usize,
    /// "sim" or "tbs".
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub blind_mode: BlindMode,
    /// Window: outer position and inner size, points: x, y, width, height.
    #[serde(default)]
    pub window: Option<[f32; 4]>,
    /// The Transponder tab's search form.
    #[serde(default)]
    pub search: crate::transponder::SearchForm,
    /// The light theme (the sun/moon switch); false = dark.
    #[serde(default)]
    pub light: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            satellites: vec![Satellite::new("My satellite")],
            satellite: 0,
            device: None,
            blind_mode: BlindMode::default(),
            search: Default::default(),
            light: false,
            window: None,
        }
    }
}

pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("DBS_SETTINGS") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("DecBlindScan").join("settings.json"))
}

impl Settings {
    /// The saved settings, or the defaults (no file, or a file that does
    /// not parse: the error goes to the log, the file stays).
    pub fn load() -> (Self, Option<String>) {
        let Some(p) = path() else {
            return (Self::default(), None);
        };
        match std::fs::read_to_string(&p) {
            Ok(t) => match serde_json::from_str::<Settings>(&t) {
                Ok(mut s) => {
                    if s.satellites.is_empty() {
                        s.satellites.push(Satellite::new("My satellite"));
                    }
                    s.satellite = s.satellite.min(s.satellites.len() - 1);
                    (s, None)
                }
                Err(e) => (
                    Self::default(),
                    Some(format!("{}: {e}. The defaults are used.", p.display())),
                ),
            },
            Err(_) => (Self::default(), None),
        }
    }

    /// Write the file (through a temporary file, so a crash cannot leave
    /// half a file).
    pub fn save(&self) -> Result<(), String> {
        let p = path().ok_or("no settings folder")?;
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
    }
}

/// Unix seconds now.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// "5 min ago", "3 h ago", "2 days ago".
pub fn age(t: u64) -> String {
    let s = now().saturating_sub(t);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.satellites[0].position = "160.0E".into();
        s.satellites[0].lnb.diseqc = dbs_core::Diseqc::Committed(2);
        s.satellites.push(Satellite::new("Second"));
        s.satellite = 1;
        s.window = Some([10.0, 20.0, 1400.0, 820.0]);
        let t = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&t).unwrap(), s);
        assert_eq!(s.satellites[0].title(), "160.0E My satellite");
    }

    #[test]
    fn old_file_without_new_fields() {
        let s = Settings::default();
        let mut v: serde_json::Value = serde_json::to_value(&s).unwrap();
        v.as_object_mut().unwrap().remove("window");
        v["satellites"][0]
            .as_object_mut()
            .unwrap()
            .remove("carriers");
        let back: Settings = serde_json::from_value(v).unwrap();
        assert!(back.satellites[0].carriers.is_empty());
    }
}
