// made by CasualArclamp
//! DecBlindScan: blind scan, RF scan, I/Q symbols and playback for
//! TBS (STV0910) and Linux DVB-S2 receivers.

// No console window behind the GUI on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod discover;
mod ipstate;
mod ipview;
mod iqview;
mod modcods;
mod playerview;
mod rfscan;
mod settings;
mod shot;
mod theme;
mod transponder;
mod tsfeed;
mod worker;

use std::path::PathBuf;

const USAGE: &str = "decblindscan [--device sim|tbs] [--start] [--tune | --tune-index N] [--rfscan] [--mode1] [--iq | --player | --ip | --satellite] [--diseqc c1-c4|u1-u16|a|b] [--screenshot OUT.png] [--after SECS]";

fn main() -> eframe::Result {
    let mut screenshot = None;
    let mut after = None;
    let mut start = false;
    let mut tune = false;
    let mut rfscan = false;
    let mut mode1 = false;
    let mut iq = false;
    let mut player = false;
    let mut ip_tab = false;
    let mut transponder_tab = false;
    let mut log_tab = false;
    let mut search = false;
    let mut diseqc = dbs_core::Diseqc::None;
    let mut satellite_tab = false;
    let mut tune_index = 2usize;
    let mut device = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--start" => start = true,
            "--tune" => tune = true,
            "--tune-index" => {
                tune = true;
                tune_index = args.next().and_then(|s| s.parse().ok()).unwrap_or(2);
            }
            "--rfscan" => rfscan = true,
            "--mode1" => mode1 = true,
            "--iq" => iq = true,
            "--player" => player = true,
            "--ip" => ip_tab = true,
            "--transponder" => transponder_tab = true,
            "--log" => log_tab = true,
            "--search" => search = true,
            "--satellite" => satellite_tab = true,
            // --diseqc c1..c4 | u1..u16 | a | b
            "--diseqc" => {
                let v = args.next().unwrap_or_default();
                let n = v.get(1..).and_then(|x| x.parse().ok()).unwrap_or(1);
                diseqc = match v.chars().next() {
                    Some('c') => dbs_core::Diseqc::Committed(n),
                    Some('u') => dbs_core::Diseqc::Uncommitted(n),
                    Some('a') => dbs_core::Diseqc::ToneBurst(false),
                    Some('b') => dbs_core::Diseqc::ToneBurst(true),
                    _ => dbs_core::Diseqc::None,
                };
            }
            "--device" => device = args.next(),
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "--after" => after = args.next().and_then(|s| s.parse::<f64>().ok()),
            _ => {
                eprintln!("usage: {USAGE}");
                std::process::exit(2);
            }
        }
    }
    if screenshot.is_some() && after.is_none() {
        after = Some(5.0);
    }
    let (settings, settings_error) = settings::Settings::load();
    // Unattended runs (--screenshot) leave the user's settings file alone,
    // unless DBS_SETTINGS names a scratch file.
    let no_save = screenshot.is_some() && std::env::var_os("DBS_SETTINGS").is_none();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("DecBlindScan")
        .with_inner_size([1400.0, 820.0]);
    // The saved window: outer position and inner size (a sane size only).
    if let Some([x, y, w, h]) = settings.window
        && screenshot.is_none()
        && w >= 400.0
        && h >= 300.0
    {
        viewport = viewport.with_position([x, y]).with_inner_size([w, h]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "DecBlindScan",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                shot::Shot::new(screenshot, after),
                app::Start {
                    device,
                    scan: start,
                    tune,
                    rfscan,
                    mode1,
                    iq,
                    player,
                    ip: ip_tab,
                    transponder: transponder_tab,
                    log: log_tab,
                    search,
                    settings,
                    settings_error,
                    no_save,
                    diseqc,
                    satellite_tab,
                    tune_index,
                },
            )))
        }),
    )
}
