// made by CasualArclamp
//! The Player tab (layout C): the services of the tuned transport stream on
//! the left, the picture of the one playing on the right, and the PID table
//! with each PID's bit rate under them.
//!
//! The picture and sound come from DecSAT's player (`decsat_video`: ffmpeg
//! in a child process, the sound card as the clock). The services and PIDs
//! come from DecSAT's PSI/SI analyser (`decsat_ts::TsAnalyser`).

use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use decsat_ts::{Programme, TsReport};
use decsat_video::{Deinterlace, Selection, VideoPlayer};
use eframe::egui::{
    self, Color32, ColorImage, RichText, Sense, TextureHandle, TextureOptions, vec2,
};
use egui_extras::{Column, TableBuilder};

use crate::theme;
use crate::tsfeed::TsShared;

/// Packet batches waiting for the player: about 3 s at 16 Mbit/s.
const TAP_DEPTH: usize = 64;
/// Height of the PID table.
const TABLE_H: f32 = 210.0;

pub struct PlayerView {
    player: Option<VideoPlayer>,
    texture: Option<TextureHandle>,
    /// The service playing (its programme number) and its sound PID.
    programme: Option<u16>,
    audio: Option<u16>,
    volume: f32,
    error: Option<String>,
    /// The stream this view knows (see [`TsShared::epoch`]).
    epoch: u64,
    report: TsReport,
    last_report: Option<Instant>,
    /// Play the first service with a picture when one shows up.
    pub auto: bool,
}

impl Default for PlayerView {
    fn default() -> Self {
        Self {
            player: None,
            texture: None,
            programme: None,
            audio: None,
            volume: 0.8,
            error: None,
            epoch: 0,
            report: TsReport::default(),
            last_report: None,
            auto: true,
        }
    }
}

/// The PIDs a service needs (PAT, its PMT and PCR, its streams), its video,
/// and its sound: `audio` if it is one of its streams, else its first audio.
fn selection(p: &Programme, audio: Option<u16>) -> Selection {
    let mut pids = vec![0, p.pmt_pid];
    pids.extend(p.pcr_pid);
    pids.extend(p.streams.iter().map(|e| e.pid));
    pids.sort_unstable();
    pids.dedup();
    let video = p.streams.iter().find(|e| e.is_video()).map(|e| e.pid);
    let audio = audio
        .filter(|a| p.streams.iter().any(|e| e.pid == *a))
        .or_else(|| p.streams.iter().find(|e| e.is_audio()).map(|e| e.pid));
    Selection {
        pids,
        video,
        audio,
        deint: Deinterlace::default(),
        gpu: false,
        av1: p
            .streams
            .iter()
            .any(|e| Some(e.pid) == video && e.kind == Some("AV1 video")),
        ..Selection::default()
    }
}

fn service_name(p: &Programme) -> String {
    p.name
        .clone()
        .unwrap_or_else(|| format!("service {}", p.number))
}

impl PlayerView {
    /// Every frame, whichever tab shows: follow the stream, take the picture
    /// due now, and start the first service when `auto` is set.
    pub fn tick(&mut self, ctx: &egui::Context, sh: &TsShared) {
        let epoch = sh.epoch.load(Ordering::Relaxed);
        if epoch != self.epoch {
            self.epoch = epoch;
            self.stop(sh);
            self.programme = None;
            self.texture = None;
            self.report = TsReport::default();
            self.last_report = None;
        }
        if self
            .last_report
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            self.last_report = Some(Instant::now());
            self.report = sh.analyser.lock().unwrap().report();
        }
        if let Some(f) = self.player.as_mut().and_then(|p| p.poll()) {
            let img =
                ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.rgba);
            match &mut self.texture {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture("player", img, TextureOptions::LINEAR))
                }
            }
        }
        if self.player.is_some() {
            ctx.request_repaint_after(Duration::from_millis(10));
        } else if sh.running.load(Ordering::Relaxed) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.auto && self.player.is_none() && self.error.is_none() {
            let first = self
                .report
                .programmes
                .iter()
                .find(|p| p.streams.iter().any(|e| e.is_video()))
                .cloned();
            if let Some(p) = first {
                self.play(&p, None, sh);
            }
        }
    }

    fn play(&mut self, p: &Programme, audio: Option<u16>, sh: &TsShared) {
        self.stop(sh);
        self.programme = Some(p.number);
        let sel = selection(p, audio);
        self.audio = sel.audio;
        let Some(exe) = decsat_video::find_ffmpeg(None) else {
            self.error =
                Some("ffmpeg was not found. Install it: winget install Gyan.FFmpeg".into());
            return;
        };
        let (tx, rx) = sync_channel(TAP_DEPTH);
        match VideoPlayer::start(&exe, rx, sel, decsat_audio::OutputKind::Device) {
            Ok(pl) => {
                pl.set_volume(self.volume);
                *sh.tap.lock().unwrap() = Some(tx);
                self.player = Some(pl);
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn stop(&mut self, sh: &TsShared) {
        *sh.tap.lock().unwrap() = None;
        self.player = None;
        self.error = None;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, sh: &TsShared) {
        if let Some(e) = sh.error.lock().unwrap().clone() {
            ui.colored_label(theme::BAD, format!("Transport stream: {e}"));
        } else if !sh.running.load(Ordering::Relaxed) {
            ui.colored_label(
                theme::MUTED,
                "No transport stream. Tune a carrier in the Discover tab (double-click a row).",
            );
        }
        let top_h = (ui.available_height() - TABLE_H - 8.0).max(160.0);
        let w = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2(w, top_h),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_max_height(top_h);
                ui.allocate_ui(vec2(250.0, top_h), |ui| {
                    ui.set_min_size(vec2(250.0, top_h));
                    ui.vertical(|ui| self.side(ui, sh));
                });
                ui.separator();
                let size = vec2(ui.available_width(), top_h);
                self.picture(ui, size);
            },
        );
        ui.separator();
        self.pid_table(ui, sh);
    }

    fn side(&mut self, ui: &mut egui::Ui, sh: &TsShared) {
        ui.label(RichText::new("Services").color(theme::ACCENT));
        let mut pick = None;
        egui::ScrollArea::vertical()
            .id_salt("services")
            .max_height(ui.available_height() * 0.5)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if self.report.programmes.is_empty() {
                    ui.colored_label(theme::MUTED, "waiting for the PAT");
                }
                for p in &self.report.programmes {
                    let on = self.programme == Some(p.number);
                    let mut text = format!("{} {}", if on { "▶" } else { " " }, service_name(p));
                    if !p.ca_systems.is_empty() {
                        text.push_str("  [CA]");
                    }
                    let r = ui.selectable_label(on, RichText::new(text).monospace());
                    let r = r.on_hover_text(format!(
                        "programme {} · PMT {:#06x}{}{}",
                        p.number,
                        p.pmt_pid,
                        p.provider
                            .as_deref()
                            .map(|s| format!(" · {s}"))
                            .unwrap_or_default(),
                        p.now
                            .as_ref()
                            .map(|e| format!("\nnow: {}", e.name))
                            .unwrap_or_default()
                    ));
                    if r.clicked() {
                        pick = Some(p.clone());
                    }
                }
            });
        if let Some(p) = pick {
            self.auto = false;
            self.play(&p, None, sh);
        }
        ui.separator();
        let current = self
            .report
            .programmes
            .iter()
            .find(|p| Some(p.number) == self.programme)
            .cloned();
        if let Some(p) = &current {
            if let Some(prov) = &p.provider {
                ui.label(RichText::new(prov).small().color(theme::MUTED));
            }
            let audios: Vec<_> = p.streams.iter().filter(|e| e.is_audio()).collect();
            if !audios.is_empty() {
                let label = |pid: u16| {
                    audios
                        .iter()
                        .find(|e| e.pid == pid)
                        .map(|e| format!("{:#06x} {}", e.pid, e.describe()))
                        .unwrap_or_else(|| format!("{pid:#06x}"))
                };
                let mut sel = self.audio;
                egui::ComboBox::from_label("Audio")
                    .width(170.0)
                    .selected_text(sel.map(label).unwrap_or_default())
                    .show_ui(ui, |ui| {
                        for e in &audios {
                            ui.selectable_value(&mut sel, Some(e.pid), label(e.pid));
                        }
                    });
                if sel != self.audio {
                    self.play(p, sel, sh);
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label("Volume");
            if ui
                .add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false))
                .changed()
                && let Some(pl) = &self.player
            {
                pl.set_volume(self.volume);
            }
        });
        ui.horizontal(|ui| {
            if self.player.is_some() {
                if ui.button("Stop").clicked() {
                    self.auto = false;
                    self.stop(sh);
                }
            } else if let Some(p) = &current
                && ui.button("Play").clicked()
            {
                self.play(p, self.audio, sh);
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(theme::BAD, e);
        }
        if let Some(pl) = &self.player {
            let s = pl.status();
            let small = |ui: &mut egui::Ui, t: String| {
                ui.label(RichText::new(t).small().monospace().color(theme::MUTED));
            };
            small(
                ui,
                format!(
                    "pictures {} shown, {} dropped · ffmpeg starts {}",
                    s.frames_shown, s.frames_dropped, s.starts
                ),
            );
            small(
                ui,
                format!("clock: {} · decode errors {}", s.clock, s.errors),
            );
            for (pid, d) in s.streams.iter().take(3) {
                let pid = pid.map(|p| format!("{p:#06x} ")).unwrap_or_default();
                small(ui, format!("{pid}{}", short_stream(d)));
            }
            let dropped = sh.tap_dropped.load(Ordering::Relaxed);
            if dropped > 0 {
                small(ui, format!("player behind: {dropped} batches lost"));
            }
        }
    }

    fn picture(&self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        match &self.texture {
            Some(t) => {
                let [w, h] = t.size();
                let scale = (rect.width() / w as f32).min(rect.height() / h as f32);
                let r =
                    egui::Rect::from_center_size(rect.center(), vec2(w as f32, h as f32) * scale);
                ui.painter().image(
                    t.id(),
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            None => {
                let text = if self.player.is_some() {
                    "waiting for the first picture"
                } else {
                    "no picture"
                };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(14.0),
                    theme::MUTED,
                );
            }
        }
    }

    fn pid_table(&mut self, ui: &mut egui::Ui, sh: &TsShared) {
        let total = self.report.rate_bps.max(1.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PIDs").color(theme::ACCENT));
            ui.label(
                RichText::new(format!(
                    "{:.3} Mbit/s · {} packets{}",
                    self.report.rate_bps / 1e6,
                    self.report.packets,
                    self.report
                        .ts_id
                        .map(|t| format!(" · TS id {t}"))
                        .unwrap_or_default()
                ))
                .monospace()
                .color(theme::MUTED),
            );
            if ui
                .small_button("Reset")
                .on_hover_text(
                    "Clear the PID counts: PIDs that stopped (ghosts) go away, \
                     CC and other errors start again from 0",
                )
                .clicked()
            {
                let mut a = sh.analyser.lock().unwrap();
                a.pids.clear();
                self.report = a.report();
            }
        });
        TableBuilder::new(ui)
            .id_salt("pids")
            .striped(true)
            .max_scroll_height(TABLE_H - 30.0)
            .column(Column::exact(64.0))
            .column(Column::initial(190.0).at_least(80.0))
            .column(Column::initial(170.0).at_least(60.0))
            .column(Column::exact(70.0))
            .column(Column::remainder().at_least(120.0))
            .column(Column::exact(80.0))
            .column(Column::exact(80.0))
            .header(18.0, |mut h| {
                for t in [
                    "PID",
                    "Type",
                    "Service",
                    "Mbit/s",
                    "",
                    "CC errors",
                    "Scrambled",
                ] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).small().color(theme::MUTED));
                    });
                }
            })
            .body(|body| {
                body.rows(17.0, self.report.pids.len(), |mut row| {
                    let r = &self.report.pids[row.index()];
                    let mono = |ui: &mut egui::Ui, t: String, c: Color32| {
                        ui.label(RichText::new(t).monospace().color(c));
                    };
                    let fg = ui_fg(r.pid == 0x1FFF);
                    row.col(|ui| mono(ui, format!("{:#06x}", r.pid), fg));
                    row.col(|ui| mono(ui, r.kind.clone(), fg));
                    row.col(|ui| mono(ui, r.service.clone().unwrap_or_default(), fg));
                    row.col(|ui| mono(ui, format!("{:7.3}", r.stats.rate_bps / 1e6), fg));
                    row.col(|ui| {
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
                        let frac = (r.stats.rate_bps / total).clamp(0.0, 1.0) as f32;
                        ui.painter().rect_filled(rect, 0.0, theme::OFF);
                        let mut bar = rect;
                        bar.set_width((rect.width() * frac).max(1.0));
                        ui.painter().rect_filled(bar, 0.0, theme::ACCENT);
                    });
                    let cc = r.stats.cc_errors;
                    row.col(|ui| mono(ui, cc.to_string(), if cc > 0 { theme::WAIT } else { fg }));
                    let scr = r.stats.scrambled_now;
                    row.col(|ui| {
                        mono(
                            ui,
                            if scr { "yes" } else { "" }.into(),
                            if scr { theme::BAD } else { fg },
                        )
                    });
                });
            });
    }
}

fn ui_fg(null: bool) -> Color32 {
    if null {
        theme::MUTED
    } else {
        Color32::from_gray(220)
    }
}

/// ffmpeg's stream line without its codec tag: "Video: h264 (High), yuv420p…".
fn short_stream(d: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut rest = d;
    // Drop "([27][0][0][0] / 0x001B)": a bracket group holding a '['.
    while let Some(k) = rest.find(" ([") {
        out.push_str(&rest[..k]);
        rest = &rest[k + 1..];
        for (n, c) in rest.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        rest = &rest[n + 1..];
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    out.push_str(rest);
    let out = out.split(", start").next().unwrap_or_default();
    out.chars().take(60).collect()
}
