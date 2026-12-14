// made by CasualArclamp
//! The main window. Its layout follows EBSpro's Discover screen:
//! menu, device and satellite bar, tabs, scan bar, carrier table,
//! output line and status bar.

use std::time::{Duration, Instant};

use dbs_core::{BlindMode, Carrier, Frontend, Lnb, Pol, ScanRange, SignalInfo};
use eframe::egui::{self, Color32, RichText};

use crate::discover::{self, Discover};
use crate::iqview::{self, IqView};
use crate::rfscan::{self, RfScan};
use crate::shot::Shot;
use crate::theme;
use crate::worker::{Event, Job, Worker};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Satellite,
    Discover,
    Transponder,
    RfScan,
    Player,
    Ip,
    Log,
}

/// One row of the scan-range list in the Satellite tab.
/// A scan range row of the Satellite tab (as saved in the settings).
type RangeRow = crate::settings::SavedRange;

/// What to do at start (command-line flags).
pub struct Start {
    /// "sim" or "tbs". Default: the TBS 5927 when one is plugged in.
    pub device: Option<String>,
    pub scan: bool,
    pub tune: bool,
    pub rfscan: bool,
    /// Blindscan 1 instead of Blindscan 2.
    pub mode1: bool,
    /// Open the I/Q tab (with `--tune`: after the tune).
    pub iq: bool,
    /// Open the Player tab (with `--tune`: after the tune).
    pub player: bool,
    /// Open the IP tab (with `--tune`: after the tune).
    pub ip: bool,
    /// The switch port at start (`--diseqc`).
    pub diseqc: dbs_core::Diseqc,
    /// Show the Satellite tab at start (`--satellite`).
    pub satellite_tab: bool,
    /// Show the Transponder tab (`--transponder`); `--search` starts a
    /// search with the saved form.
    pub transponder: bool,
    pub search: bool,
    /// Show the Log tab at start (`--log`).
    pub log: bool,
    /// The row (sorted by frequency) that `--tune` tunes.
    pub tune_index: usize,
    /// The settings file as loaded, and an error from the load.
    pub settings: crate::settings::Settings,
    pub settings_error: Option<String>,
    /// Do not write the settings file (unattended runs without `DBS_SETTINGS`).
    pub no_save: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    Sim,
    Tbs5927,
}

impl Device {
    fn label(self) -> &'static str {
        match self {
            Device::Sim => "Simulated receiver (no hardware)",
            Device::Tbs5927 => "TBS 5927 / 5927SE USB DVB-S2 Tuner",
        }
    }
}

fn tbs_present() -> bool {
    #[cfg(windows)]
    {
        dbs_tbs::tbs5927::present()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn open_frontend(d: Device) -> Result<Box<dyn Frontend>, String> {
    match d {
        Device::Sim => Ok(Box::new(dbs_core::sim::SimFrontend::default())),
        #[cfg(windows)]
        Device::Tbs5927 => dbs_tbs::open_any(),
        #[cfg(not(windows))]
        Device::Tbs5927 => Err("The TBS 5927 needs Windows.".into()),
    }
}

pub struct App {
    worker: Worker,
    ctx: egui::Context,
    dev: Device,
    tbs_present: bool,
    device: String,
    /// The satellites and the other saved settings; the current entry's
    /// LNB, ranges and carriers live in `lnb`, `ranges` and `discover`.
    settings: crate::settings::Settings,
    /// The JSON last written, to write only on a change.
    saved_json: String,
    last_save: Instant,
    no_save: bool,
    lnb: Lnb,
    ranges: Vec<RangeRow>,
    tab: Tab,
    discover: Discover,
    rf: RfScan,
    iq: IqView,
    player: crate::playerview::PlayerView,
    transponder: crate::transponder::Transponder,
    ipview: crate::ipview::IpView,
    modcods: crate::modcods::Modcods,
    tuned_carrier: Option<dbs_core::Carrier>,
    /// `--iq`: open the I/Q tab when a tune starts.
    iq_after_tune: bool,
    player_after_tune: bool,
    ip_after_tune: bool,
    blind_mode: BlindMode,
    rf_scanning: Option<ScanState>,
    log: Vec<String>,
    /// The last line of the output panel.
    output: String,
    scanning: Option<ScanState>,
    last_elapsed: Duration,
    signal: Option<SignalInfo>,
    tuned_name: Option<String>,
    /// `--tune`: tune the first carrier when the scan ends (unattended checks).
    tune_after_scan: bool,
    tune_index: usize,
    shot: Shot,
}

struct ScanState {
    started: Instant,
    ranges: Vec<ScanRange>,
    range: usize,
    at_khz: u32,
}

impl ScanState {
    /// Progress over all ranges, 0..1.
    fn fraction(&self) -> f32 {
        let total: u64 = self.ranges.iter().map(|r| u64::from(r.span_khz())).sum();
        if total == 0 {
            return 0.0;
        }
        let done: u64 = self.ranges[..self.range]
            .iter()
            .map(|r| u64::from(r.span_khz()))
            .sum();
        let r = &self.ranges[self.range.min(self.ranges.len() - 1)];
        let here = u64::from(self.at_khz.saturating_sub(r.start_khz).min(r.span_khz()));
        (done + here) as f32 / total as f32
    }
}

fn hms(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// A small square status lamp with a label, as in EBSpro's status bar.
fn lamp(ui: &mut egui::Ui, on: bool, colour: Color32, label: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 1.0, if on { colour } else { theme::off() });
    ui.label(RichText::new(label).color(if on { colour } else { theme::muted() }));
}

/// A labelled bar for level, quality and SNR.
fn meter(ui: &mut egui::Ui, width: f32, fill: f32, colour: Color32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 16.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 1.0, theme::meter_bg());
    let mut bar = rect;
    bar.set_width(rect.width() * fill.clamp(0.0, 1.0));
    p.rect_filled(bar, 1.0, colour.gamma_multiply(0.55));
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(11.0),
        theme::fg(),
    );
}

/// EBSpro's words for the lock margin.
fn margin_word(m: f32) -> (&'static str, Color32) {
    if m < 0.0 {
        ("No lock", theme::bad())
    } else if m < 2.0 {
        ("Bad", theme::bad())
    } else if m < 5.0 {
        ("Poor", theme::wait())
    } else if m < 8.0 {
        ("Good", theme::good())
    } else {
        ("Excellent", theme::good())
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shot: Shot, start: Start) -> Self {
        theme::apply(&cc.egui_ctx, start.settings.light);
        let ctx = cc.egui_ctx.clone();
        let tbs_present = tbs_present();
        let settings = start.settings.clone();
        let mut dev = match start.device.as_deref().or(settings.device.as_deref()) {
            Some("sim") => Device::Sim,
            Some("tbs") => Device::Tbs5927,
            _ if tbs_present => Device::Tbs5927,
            _ => Device::Sim,
        };
        let mut first_log = Vec::new();
        if let Some(e) = &start.settings_error {
            first_log.push(format!("Settings: {e}"));
        }
        let fe = open_frontend(dev).unwrap_or_else(|e| {
            first_log.push(format!("Error: {e}. The simulated receiver is used."));
            dev = Device::Sim;
            Box::new(dbs_core::sim::SimFrontend::default())
        });
        let device = fe.name();
        let c2 = ctx.clone();
        let worker = Worker::start(fe, move || c2.request_repaint());
        // The satellite entry: its LNB (a `--diseqc` flag overrides the
        // port), scan ranges and saved carriers.
        let sat = settings.satellites[settings.satellite].clone();
        let mut lnb = sat.lnb;
        if start.diseqc != dbs_core::Diseqc::None {
            lnb.diseqc = start.diseqc;
        }
        let mut app = Self {
            worker,
            ctx,
            dev,
            tbs_present,
            device,
            saved_json: serde_json::to_string(&settings).unwrap_or_default(),
            settings,
            last_save: Instant::now(),
            no_save: start.no_save,
            lnb,
            ranges: sat.ranges.clone(),
            tab: if start.rfscan {
                Tab::RfScan
            } else {
                Tab::Discover
            },
            discover: Discover::default(),
            rf: RfScan::default(),
            iq: IqView::default(),
            player: crate::playerview::PlayerView::default(),
            ipview: crate::ipview::IpView::default(),
            transponder: crate::transponder::Transponder::default(),
            modcods: crate::modcods::Modcods::default(),
            tuned_carrier: None,
            iq_after_tune: start.iq,
            player_after_tune: start.player,
            ip_after_tune: start.ip,
            blind_mode: if start.mode1 {
                BlindMode::Frequencies
            } else {
                start.settings.blind_mode
            },
            rf_scanning: None,
            log: first_log,
            output: String::new(),
            scanning: None,
            last_elapsed: Duration::ZERO,
            signal: None,
            tuned_name: None,
            tune_after_scan: start.tune,
            tune_index: start.tune_index,
            shot,
        };
        if start.satellite_tab {
            app.tab = Tab::Satellite;
        }
        if start.transponder || start.search {
            app.tab = Tab::Transponder;
        }
        if start.search {
            app.start_search();
        }
        if start.log {
            app.tab = Tab::Log;
        }
        app.show_saved_carriers();
        if start.scan {
            app.start_scan();
        }
        if start.rfscan {
            app.start_rf_scan();
        }
        app
    }

    fn sat(&self) -> &crate::settings::Satellite {
        &self.settings.satellites[self.settings.satellite]
    }

    fn sat_title(&self) -> String {
        self.sat().title()
    }

    /// Put the saved carriers of the current satellite in the Discover list.
    fn show_saved_carriers(&mut self) {
        self.discover.clear();
        let sat = self.sat().clone();
        for c in sat.carriers.clone() {
            self.discover.push(c);
        }
        if let Some(t) = sat.scanned {
            self.output = format!(
                "{} | {} saved carriers from the scan {}",
                sat.title(),
                self.discover.carriers.len(),
                crate::settings::age(t)
            );
        }
    }

    /// Copy the working LNB, ranges and app choices into the settings.
    fn store_current(&mut self, ctx: &egui::Context) {
        let i = self.settings.satellite;
        let sat = &mut self.settings.satellites[i];
        sat.lnb = self.lnb;
        sat.ranges = self.ranges.clone();
        self.settings.blind_mode = self.blind_mode;
        self.settings.light = theme::is_light(ctx);
        self.settings.device = Some(match self.dev {
            Device::Sim => "sim".into(),
            Device::Tbs5927 => "tbs".into(),
        });
        // Outer position (the title bar's corner) and inner size, as the
        // viewport builder takes them.
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        if let (Some(o), Some(r)) = (outer, inner) {
            self.settings.window = Some([o.min.x, o.min.y, r.width(), r.height()]);
        }
    }

    /// Write the settings file when something changed (checked once a
    /// second, and at close).
    fn autosave(&mut self, ctx: &egui::Context, force: bool) {
        if !force && self.last_save.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_save = Instant::now();
        self.store_current(ctx);
        let json = serde_json::to_string(&self.settings).unwrap_or_default();
        if json == self.saved_json || self.no_save {
            return;
        }
        match self.settings.save() {
            Ok(()) => self.saved_json = json,
            Err(e) => {
                self.saved_json = json;
                self.log(format!("Error: settings: {e}"));
            }
        }
    }

    fn select_satellite(&mut self, i: usize) {
        if i == self.settings.satellite || self.worker.busy() {
            return;
        }
        let ctx = self.ctx.clone();
        self.store_current(&ctx);
        self.settings.satellite = i;
        let sat = self.sat().clone();
        self.lnb = sat.lnb;
        self.ranges = sat.ranges;
        self.signal = None;
        self.tuned_name = None;
        self.tuned_carrier = None;
        self.modcods.clear();
        self.output = format!("Satellite: {}", self.sat_title());
        self.show_saved_carriers();
        let t = self.sat_title();
        self.log(format!("Satellite: {t}"));
    }

    fn select_device(&mut self, d: Device) {
        if d == self.dev || self.worker.busy() {
            return;
        }
        match open_frontend(d) {
            Ok(fe) => {
                self.device = fe.name();
                let c2 = self.ctx.clone();
                self.worker = Worker::start(fe, move || c2.request_repaint());
                self.dev = d;
                self.signal = None;
                self.tuned_name = None;
                self.tuned_carrier = None;
                self.log(format!("Device: {}", self.device));
            }
            Err(e) => {
                self.output = format!("Error: {e}");
                self.log(format!("Error: {e}"));
            }
        }
    }

    fn start_rf_scan(&mut self) {
        let ranges = self.enabled_ranges();
        if ranges.is_empty() {
            self.output = "No scan range is enabled. Add one in the Satellite tab.".into();
            return;
        }
        self.rf.clear();
        self.signal = None;
        self.tuned_name = None;
        self.tuned_carrier = None;
        self.rf_scanning = Some(ScanState {
            started: Instant::now(),
            ranges: ranges.clone(),
            range: 0,
            at_khz: ranges[0].start_khz,
        });
        self.worker.send(Job::RfScan {
            lnb: self.lnb,
            ranges,
            step_khz: self.rf.step_khz,
        });
    }

    fn log(&mut self, line: String) {
        self.log.push(line);
    }

    /// The enabled ranges, split at the band switch of a universal LNB.
    fn enabled_ranges(&self) -> Vec<ScanRange> {
        self.ranges
            .iter()
            .filter(|r| r.enabled && r.stop_mhz > r.start_mhz)
            .flat_map(|r| {
                ScanRange {
                    start_khz: (r.start_mhz * 1000.0).round() as u32,
                    stop_khz: (r.stop_mhz * 1000.0).round() as u32,
                    pol: r.pol,
                }
                .split_at_switch(&self.lnb)
            })
            .collect()
    }

    fn start_scan(&mut self) {
        let ranges = self.enabled_ranges();
        if ranges.is_empty() {
            self.output = "No scan range is enabled. Add one in the Satellite tab.".into();
            return;
        }
        self.discover.clear();
        self.signal = None;
        self.tuned_name = None;
        self.tuned_carrier = None;
        self.scanning = Some(ScanState {
            started: Instant::now(),
            ranges: ranges.clone(),
            range: 0,
            at_khz: ranges[0].start_khz,
        });
        if self.blind_mode == BlindMode::Frequencies {
            self.rf.clear();
        }
        self.worker.send(Job::Scan {
            lnb: self.lnb,
            mode: self.blind_mode,
            ranges,
        });
    }

    /// Start a manual search with the Transponder tab's form.
    fn start_search(&mut self) {
        let f = self.settings.search.clone();
        self.transponder.state = crate::transponder::State::Searching;
        self.signal = None;
        self.tuned_name = None;
        self.worker.send(Job::Search {
            lnb: self.lnb,
            freq_khz: (f.freq_mhz * 1000.0).round() as u32,
            range_khz: f.range_mhz * 1000,
            pol: f.pol(),
            min_sr: f.min_sr_ksps * 1000,
            standard: f.standard,
            pls: f.pls(),
            auto_code: f.auto_code,
        });
    }

    /// Put a carrier in the Discover list (and the satellite's saved list),
    /// unless the list has it already. Returns its row.
    fn add_carrier(&mut self, c: Carrier) -> usize {
        let near = |d: &Carrier| {
            d.pol == c.pol && d.freq_khz.abs_diff(c.freq_khz) < (c.symbol_rate / 4000).max(1_000)
        };
        if let Some(i) = self.discover.carriers.iter().position(near) {
            return i;
        }
        self.discover.push(c.clone());
        let s = self.settings.satellite;
        self.settings.satellites[s].carriers = self.discover.carriers.clone();
        self.log(format!("Added {} to the list", c.short_name()));
        self.discover.carriers.iter().position(near).unwrap_or(0)
    }

    fn tune(&mut self, i: usize) {
        let carrier = self.discover.carriers[i].clone();
        self.discover.selected = Some(i);
        self.tuned_name = Some(carrier.short_name());
        self.tuned_carrier = Some(carrier.clone());
        self.modcods.clear();
        self.iq.clear();
        if self.iq_after_tune {
            self.tab = Tab::Transponder;
        }
        if self.player_after_tune {
            self.tab = Tab::Player;
        }
        if self.ip_after_tune {
            self.tab = Tab::Ip;
        }
        self.signal = None;
        self.worker.send(Job::Tune {
            lnb: self.lnb,
            carrier,
        });
    }

    fn drain_events(&mut self) {
        while let Some(e) = self.worker.poll() {
            match e {
                Event::Progress { range, at_khz } => {
                    if let Some(s) = &mut self.scanning {
                        s.range = range;
                        s.at_khz = at_khz;
                    }
                }
                Event::Found(c) => {
                    self.log(format!("Found {} SNR {:.1} dB", c.short_name(), c.snr_db));
                    self.discover.push(c);
                }
                Event::Log(s) => self.log(s),
                Event::ScanDone { stopped, elapsed } => {
                    self.scanning = None;
                    self.last_elapsed = elapsed;
                    self.output = format!(
                        "{} | {} | blind scan | {} @ {}{}",
                        self.sat_title(),
                        self.device,
                        self.discover.carriers.len(),
                        hms(elapsed),
                        if stopped { " | stopped" } else { "" }
                    );
                    let line = self.output.clone();
                    self.log(line);
                    // The scan results stay with the satellite.
                    let i = self.settings.satellite;
                    self.settings.satellites[i].carriers = self.discover.carriers.clone();
                    self.settings.satellites[i].scanned = Some(crate::settings::now());
                    if self.tune_after_scan && !self.discover.carriers.is_empty() {
                        self.tune(self.tune_index.min(self.discover.carriers.len() - 1));
                    }
                }
                Event::RfPoint { range, point } => {
                    if let Some(st) = &mut self.rf_scanning {
                        st.range = range;
                        st.at_khz = point.rf_khz;
                        let pol = st.ranges[range.min(st.ranges.len() - 1)].pol;
                        self.rf.push(range, pol, point);
                    } else if let Some(st) = &self.scanning {
                        // Blindscan 1 sweeps first: keep the trace for the RF Scan tab.
                        let pol = st.ranges[range.min(st.ranges.len() - 1)].pol;
                        self.rf.push(range, pol, point);
                    }
                }
                Event::RfDone { stopped, elapsed } => {
                    self.rf_scanning = None;
                    let n: usize = self.rf.traces.iter().map(|t| t.points.len()).sum();
                    self.output = format!(
                        "{} | RF scan | {n} points @ {}{}",
                        self.device,
                        hms(elapsed),
                        if stopped { " | stopped" } else { "" }
                    );
                    let line = self.output.clone();
                    self.log(line);
                }
                Event::CodeSearch { code, tried } => {
                    use crate::transponder::State;
                    let since = match self.transponder.state {
                        State::CodeSearch { since, .. } => since,
                        _ => Instant::now(),
                    };
                    self.transponder.state = State::CodeSearch { code, tried, since };
                }
                Event::SearchDone {
                    found,
                    others,
                    elapsed,
                    code,
                } => {
                    // The found code goes into the form: the next search and
                    // the tune use it.
                    if let Some(p) = code {
                        let f = &mut self.settings.search;
                        (f.pls_mode, f.pls_code) = match p {
                            dbs_core::PlScrambling::Root(n) => (1, n),
                            dbs_core::PlScrambling::Gold(n) => (2, n),
                        };
                    }
                    use crate::transponder::State;
                    self.output = match &found {
                        Some(c) => format!(
                            "{} | search | {} SNR {:.1} dB @ {:.1} s",
                            self.device,
                            c.short_name(),
                            c.snr_db,
                            elapsed.as_secs_f32()
                        ),
                        None => format!(
                            "{} | search | no carrier @ {:.1} s",
                            self.device,
                            elapsed.as_secs_f32()
                        ),
                    };
                    let line = self.output.clone();
                    self.log(line);
                    self.transponder.state = match found {
                        Some(carrier) => State::Found {
                            carrier,
                            others,
                            elapsed,
                            code,
                        },
                        None => State::Nothing { elapsed },
                    };
                }
                Event::Signal(s) => {
                    self.modcods.add(&s);
                    self.signal = Some(s);
                }
                Event::Iq(v) => self.iq.push(&v),
                Event::Error(e) => {
                    self.output = format!("Error: {e}");
                    self.log(format!("Error: {e}"));
                }
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Tools", |ui| {
                if ui.button("Clear the carrier list").clicked() {
                    self.discover.clear();
                }
            });
            ui.menu_button("Help", |ui| {
                ui.label(format!("DecBlindScan {}", env!("CARGO_PKG_VERSION")));
            });
            // The sun/moon switch: light or dark theme.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let light = theme::is_light(ui.ctx());
                let (icon, tip) = if light {
                    ("🌙", "Dark theme")
                } else {
                    ("☀", "Light theme")
                };
                if ui
                    .add(egui::Button::new(RichText::new(icon).size(16.0)).frame(false))
                    .on_hover_text(tip)
                    .clicked()
                {
                    ui.ctx().set_theme(if light {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("Device");
            let mut pick = self.dev;
            let busy = self.worker.busy();
            ui.add_enabled_ui(!busy, |ui| {
                egui::ComboBox::from_id_salt("device")
                    .width(260.0)
                    .selected_text(&self.device)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut pick, Device::Sim, Device::Sim.label());
                        ui.add_enabled_ui(self.tbs_present, |ui| {
                            ui.selectable_value(
                                &mut pick,
                                Device::Tbs5927,
                                Device::Tbs5927.label(),
                            );
                        });
                    });
            });
            if pick != self.dev {
                self.select_device(pick);
            }
            ui.separator();
            ui.label("Satellite");
            let busy = self.worker.busy();
            let mut pick = self.settings.satellite;
            ui.add_enabled_ui(!busy, |ui| {
                egui::ComboBox::from_id_salt("satellite")
                    .width(260.0)
                    .selected_text(self.sat_title())
                    .show_ui(ui, |ui| {
                        for (i, sat) in self.settings.satellites.iter().enumerate() {
                            let n = sat.carriers.len();
                            let text = if n > 0 {
                                format!("{}  ({n})", sat.title())
                            } else {
                                sat.title()
                            };
                            ui.selectable_value(&mut pick, i, text);
                        }
                    });
                if ui
                    .button("+")
                    .on_hover_text("Add a satellite (a copy of this LNB, no carriers)")
                    .clicked()
                {
                    let mut new = crate::settings::Satellite::new("New satellite");
                    new.lnb = self.lnb;
                    new.ranges = self.ranges.clone();
                    self.settings.satellites.push(new);
                    pick = self.settings.satellites.len() - 1;
                    self.tab = Tab::Satellite;
                }
                if ui
                    .button("Rename")
                    .on_hover_text("Name and position are in the Satellite tab")
                    .clicked()
                {
                    self.tab = Tab::Satellite;
                }
                let can_delete = self.settings.satellites.len() > 1;
                if ui
                    .add_enabled(can_delete, egui::Button::new("Delete"))
                    .on_hover_text("Delete this satellite and its saved carriers")
                    .clicked()
                {
                    let i = self.settings.satellite;
                    let gone = self.settings.satellites.remove(i).title();
                    self.log(format!("Deleted satellite {gone}"));
                    // Load the neighbour without storing the deleted entry.
                    let j = i.min(self.settings.satellites.len() - 1);
                    self.settings.satellite = j;
                    let sat = self.sat().clone();
                    self.lnb = sat.lnb;
                    self.ranges = sat.ranges;
                    self.tuned_name = None;
                    self.tuned_carrier = None;
                    self.signal = None;
                    self.show_saved_carriers();
                    pick = j;
                }
            });
            if pick != self.settings.satellite {
                self.select_satellite(pick);
            }
        });
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let n = self.discover.carriers.len();
            let tabs = [
                (Tab::Satellite, format!("Satellite ({})", self.sat_title())),
                (Tab::Discover, format!("Discover ({n})")),
                (Tab::Transponder, "Transponder".to_string()),
                (Tab::RfScan, "RF Scan".to_string()),
                (Tab::Player, "Player".to_string()),
                (Tab::Ip, "IP".to_string()),
                (Tab::Log, format!("Log ({})", self.log.len())),
            ];
            for (tab, label) in tabs {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
    }

    fn scan_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let enabled = self.ranges.iter().filter(|r| r.enabled).count();
            ui.label(RichText::new("Blind-Scanner").color(theme::accent()));
            if ui
                .link(format!("Scan Ranges ({enabled} of {})", self.ranges.len()))
                .clicked()
            {
                self.tab = Tab::Satellite;
            }
            ui.separator();
            let running = self.scanning.is_some();
            ui.add_enabled_ui(!running, |ui| {
                egui::ComboBox::from_id_salt("blindmode")
                    .width(200.0)
                    .selected_text(self.blind_mode.label())
                    .show_ui(ui, |ui| {
                        for m in BlindMode::ALL {
                            ui.selectable_value(&mut self.blind_mode, m, m.label());
                        }
                    });
            });
        });
        ui.horizontal(|ui| {
            let running = self.scanning.is_some();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !running && !self.worker.busy(),
                        egui::Button::new("▶ Start"),
                    )
                    .clicked()
                {
                    self.start_scan();
                }
                if ui
                    .add_enabled(running, egui::Button::new("■ Stop"))
                    .clicked()
                {
                    self.worker.stop();
                }
                let elapsed = self
                    .scanning
                    .as_ref()
                    .map_or(self.last_elapsed, |s| s.started.elapsed());
                ui.label(RichText::new(hms(elapsed)).strong());
                ui.label("Time elapsed:");
                ui.label(RichText::new(self.discover.carriers.len().to_string()).strong());
                ui.label("Total:");
                let (fraction, text) = match &self.scanning {
                    Some(s) => (
                        s.fraction(),
                        format!(
                            "{:.3} MHz {}",
                            f64::from(s.at_khz) / 1000.0,
                            s.ranges[s.range.min(s.ranges.len() - 1)].pol.label()
                        ),
                    ),
                    None => (0.0, String::new()),
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .text(text)
                        .fill(theme::accent().gamma_multiply(0.45))
                        .corner_radius(1.0),
                );
            });
        });
    }

    fn satellite_tab(&mut self, ui: &mut egui::Ui) {
        let i = self.settings.satellite;
        egui::Grid::new("sat_name")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.satellites[i].name)
                        .desired_width(260.0),
                );
                ui.end_row();
                ui.label("Position");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.satellites[i].position)
                        .hint_text("for example 160.0E")
                        .desired_width(120.0),
                );
                ui.end_row();
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("LNB");
            let single = self.lnb.is_single();
            let diseqc = self.lnb.diseqc;
            if ui.selectable_label(single, "Single LO").clicked() && !single {
                self.lnb = Lnb::single(self.lnb.lof_high_khz);
                self.lnb.diseqc = diseqc;
            }
            if ui
                .selectable_label(!single, "Universal (22 kHz switch)")
                .clicked()
                && single
            {
                self.lnb = Lnb {
                    diseqc,
                    ..Lnb::default()
                };
            }
        });
        if self.lnb.is_single() {
            ui.horizontal(|ui| {
                ui.label("LOF");
                let mut v = f64::from(self.lnb.lof_low_khz) / 1000.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut v)
                            .range(0.0..=30_000.0)
                            .suffix(" MHz"),
                    )
                    .changed()
                {
                    self.lnb = Lnb {
                        diseqc: self.lnb.diseqc,
                        ..Lnb::single((v * 1000.0).round() as u32)
                    };
                }
                let (lo, hi) = self.lnb.rf_span_khz();
                ui.label(
                    RichText::new(format!("RF {}-{} MHz", lo / 1000, hi / 1000))
                        .color(theme::muted()),
                );
            });
        } else {
            self.universal_grid(ui);
        }
        self.diseqc_row(ui);
        self.range_list(ui);
    }

    /// Layout A: one combo for the switch in front of the LNB, and a Test
    /// button that tunes the last carrier again through the chosen port.
    fn diseqc_row(&mut self, ui: &mut egui::Ui) {
        use dbs_core::Diseqc;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("DiSEqC");
            let mut d = self.lnb.diseqc;
            egui::ComboBox::from_id_salt("diseqc")
                .selected_text(d.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    let mut item = |ui: &mut egui::Ui, v: Diseqc| {
                        ui.selectable_value(&mut d, v, v.label());
                    };
                    item(ui, Diseqc::None);
                    for p in 1..=4 {
                        item(ui, Diseqc::Committed(p));
                    }
                    for p in 1..=16 {
                        item(ui, Diseqc::Uncommitted(p));
                    }
                    item(ui, Diseqc::ToneBurst(false));
                    item(ui, Diseqc::ToneBurst(true));
                });
            self.lnb.diseqc = d;
            let can = self.tuned_carrier.is_some() && !self.worker.busy();
            if ui
                .add_enabled(can, egui::Button::new("Test"))
                .on_hover_text("Tune the last carrier again through this port")
                .on_disabled_hover_text("Tune a carrier first (Discover tab)")
                .clicked()
                && let Some(c) = self.tuned_carrier.clone()
            {
                self.signal = None;
                self.worker.send(Job::Tune {
                    lnb: self.lnb,
                    carrier: c,
                });
            }
            ui.label(
                RichText::new("1.0: ports 1-4 (A-D) · 1.1: ports 1-16 · tone burst: A/B")
                    .color(theme::muted()),
            );
        });
    }

    fn universal_grid(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("lnb")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let mhz = |ui: &mut egui::Ui, label: &str, khz: &mut u32| {
                    ui.label(label);
                    let mut v = f64::from(*khz) / 1000.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut v)
                                .range(0.0..=30_000.0)
                                .suffix(" MHz"),
                        )
                        .changed()
                    {
                        *khz = (v * 1000.0).round() as u32;
                    }
                    ui.end_row();
                };
                mhz(ui, "LOF low", &mut self.lnb.lof_low_khz);
                mhz(ui, "LOF high", &mut self.lnb.lof_high_khz);
                mhz(ui, "Band switch (22 kHz)", &mut self.lnb.switch_khz);
            });
    }

    fn range_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.label(RichText::new("Scan ranges").strong());
        let mut remove = None;
        egui::Grid::new("ranges")
            .num_columns(5)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                for (i, r) in self.ranges.iter_mut().enumerate() {
                    ui.checkbox(&mut r.enabled, "");
                    ui.add(
                        egui::DragValue::new(&mut r.start_mhz)
                            .range(0.0..=30_000.0)
                            .suffix(" MHz"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut r.stop_mhz)
                            .range(0.0..=30_000.0)
                            .suffix(" MHz"),
                    );
                    egui::ComboBox::from_id_salt(("pol", i))
                        .width(90.0)
                        .selected_text(r.pol.label())
                        .show_ui(ui, |ui| {
                            for p in Pol::ALL {
                                ui.selectable_value(&mut r.pol, p, p.label());
                            }
                        });
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
        if let Some(i) = remove {
            self.ranges.remove(i);
        }
        if ui.button("Add range").clicked() {
            let (lo, hi) = self.lnb.rf_span_khz();
            self.ranges.push(RangeRow {
                enabled: true,
                start_mhz: f64::from(lo) / 1000.0,
                stop_mhz: f64::from(hi) / 1000.0,
                pol: Pol::H,
            });
        }
    }

    fn rf_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let enabled = self.ranges.iter().filter(|r| r.enabled).count();
            ui.label(RichText::new("RF-Scanner").color(theme::accent()));
            if ui
                .link(format!("Scan Ranges ({enabled} of {})", self.ranges.len()))
                .clicked()
            {
                self.tab = Tab::Satellite;
            }
            ui.separator();
            ui.label("Step");
            let running = self.rf_scanning.is_some();
            ui.add_enabled_ui(!running, |ui| {
                egui::ComboBox::from_id_salt("rfstep")
                    .width(80.0)
                    .selected_text(format!("{} MHz", self.rf.step_khz / 1000))
                    .show_ui(ui, |ui| {
                        for s in rfscan::STEPS_KHZ {
                            ui.selectable_value(
                                &mut self.rf.step_khz,
                                s,
                                format!("{} MHz", s / 1000),
                            );
                        }
                    });
            });
            ui.checkbox(&mut self.rf.show_carriers, "Show Discover carriers");
            for t in &self.rf.traces {
                ui.label(
                    RichText::new(format!("■ {}", t.pol.label())).color(rfscan::pol_colour(t.pol)),
                );
            }
        });
        ui.horizontal(|ui| {
            let running = self.rf_scanning.is_some();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !running && !self.worker.busy(),
                        egui::Button::new("▶ Start"),
                    )
                    .clicked()
                {
                    self.start_rf_scan();
                }
                if ui
                    .add_enabled(running, egui::Button::new("■ Stop"))
                    .clicked()
                {
                    self.worker.stop();
                }
                if let Some(s) = &self.rf_scanning {
                    ui.label(RichText::new(hms(s.started.elapsed())).strong());
                    ui.label("Time elapsed:");
                }
                let (fraction, text) = match &self.rf_scanning {
                    Some(s) => (
                        s.fraction(),
                        format!(
                            "{:.0} MHz {}",
                            f64::from(s.at_khz) / 1000.0,
                            s.ranges[s.range.min(s.ranges.len() - 1)].pol.label()
                        ),
                    ),
                    None => (0.0, String::new()),
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .text(text)
                        .fill(theme::accent().gamma_multiply(0.45))
                        .corner_radius(1.0),
                );
            });
        });
        ui.separator();
        // The x axis: the enabled ranges, inside what the LNB can reach.
        let (lnb_lo, lnb_hi) = self.lnb.rf_span_khz();
        let ranges = self.enabled_ranges();
        let span = (
            ranges
                .iter()
                .map(|r| r.start_khz)
                .min()
                .unwrap_or(lnb_lo)
                .max(lnb_lo),
            ranges
                .iter()
                .map(|r| r.stop_khz)
                .max()
                .unwrap_or(lnb_hi)
                .min(lnb_hi),
        );
        self.rf.plot(ui, span, &self.discover.carriers);
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Full TS").color(theme::accent()));
            ui.separator();
            let s = self.signal.unwrap_or_default();
            let name = self.tuned_name.as_deref().unwrap_or("-");
            let rate = if s.locked {
                format!(" | {:.2} Mbit/s", s.ts_bitrate / 1e6)
            } else {
                String::new()
            };
            ui.label(format!("Transponder: {name}{rate}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                lamp(ui, true, theme::good(), "Device");
                lamp(ui, s.present, theme::good(), "Signal");
                lamp(ui, s.locked, theme::good(), "Lock");
                let (word, colour) = margin_word(s.margin_db);
                let snr_text = if s.locked {
                    format!("{:.1} dB (LM: {:.1} dB | {word})", s.snr_db, s.margin_db)
                } else {
                    "SNR -".into()
                };
                meter(ui, 250.0, s.snr_db / 20.0, colour, &snr_text);
                meter(
                    ui,
                    90.0,
                    f32::from(s.quality_pct) / 100.0,
                    theme::good(),
                    &format!("Q: {}%", s.quality_pct),
                );
                meter(
                    ui,
                    90.0,
                    f32::from(s.level_pct) / 100.0,
                    theme::good(),
                    &format!("L: {}%", s.level_pct),
                );
            });
        });
    }
}

impl eframe::App for App {
    /// The last state goes to the settings file at close.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let ctx = self.ctx.clone();
        self.autosave(&ctx, true);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        theme::sync(ctx);
        self.drain_events();
        self.autosave(ctx, false);
        // Read I/Q symbols only while the Transponder tab shows a locked carrier.
        let iq_on = self.tab == Tab::Transponder && self.signal.is_some_and(|s| s.locked);
        self.worker.set_iq(iq_on, self.iq.point);
        let ts = self.worker.ts.clone();
        self.player.tick(ctx, &ts);
        if iq_on {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.scanning.is_some() || self.rf_scanning.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        egui::Panel::top("top").show(ui, |ui| {
            self.top_bar(ui);
            ui.add_space(2.0);
            self.tabs(ui);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("output").show(ui, |ui| {
            ui.label(RichText::new("Output").color(theme::accent()).small());
            ui.label(RichText::new(&self.output).monospace());
        });
        // Layout A: the MODCODs of the tuned carrier, on every tab.
        egui::Panel::right("modcods")
            .resizable(false)
            .exact_size(250.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(c) = self.tuned_carrier.clone() {
                        ui.label(RichText::new("Carrier").color(theme::accent()));
                        if let Some(isi) = self.modcods.info(ui, &c, self.signal.as_ref()) {
                            self.worker.send(Job::Isi(isi));
                        }
                        ui.separator();
                    }
                    self.modcods.ui(ui, self.tuned_name.as_deref());
                });
            });
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Discover => {
                self.scan_bar(ui);
                ui.separator();
                if let discover::Action::Tune(i) = self.discover.ui(ui) {
                    self.tune(i);
                }
            }
            Tab::Satellite => self.satellite_tab(ui),
            Tab::RfScan => self.rf_tab(ui),
            Tab::Player => self.player.ui(ui, &ts),
            Tab::Transponder => {
                let busy = self.scanning.is_some()
                    || self.rf_scanning.is_some()
                    || matches!(
                        self.transponder.state,
                        crate::transponder::State::Searching
                            | crate::transponder::State::CodeSearch { .. }
                    );
                let carrier = self.tuned_carrier.clone();
                let signal = self.signal;
                let iqv = &mut self.iq;
                let mut point = None;
                let act =
                    self.transponder
                        .ui(ui, &mut self.settings.search, busy, &mut |ui, side| {
                            if let iqview::Action::Point(p) =
                                iqv.ui(ui, carrier.as_ref(), signal, side)
                            {
                                point = Some(p);
                            }
                        });
                if let Some(p) = point {
                    self.worker.set_iq(true, p);
                }
                match act {
                    Some(crate::transponder::Action::Search) => self.start_search(),
                    Some(crate::transponder::Action::Stop) => self.worker.stop(),
                    Some(crate::transponder::Action::Tune(c)) => {
                        let i = self.add_carrier(c);
                        self.tune(i);
                    }
                    Some(crate::transponder::Action::Add(c)) => {
                        self.add_carrier(c);
                    }
                    None => {}
                }
            }
            Tab::Ip => self.ipview.ui(ui, &ts),
            Tab::Log => {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.label(RichText::new(line).monospace());
                        }
                    });
            }
        });
        self.shot.tick(ctx);
    }
}
