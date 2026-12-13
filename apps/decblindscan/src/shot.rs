// made by CasualArclamp
//! `--screenshot OUT.png --after SECS`: save the window after a delay and quit.
//! Used for the docs and for unattended checks. Same method as DecSAT `automation.rs`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;

#[derive(Default)]
pub struct Shot {
    path: Option<PathBuf>,
    after: Option<f64>,
    start: Option<Instant>,
    requested: Option<Instant>,
}

impl Shot {
    pub fn new(path: Option<PathBuf>, after: Option<f64>) -> Self {
        Self {
            path,
            after,
            start: Some(Instant::now()),
            requested: None,
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        let (Some(after), Some(start)) = (self.after, self.start) else {
            return;
        };
        self.save_if_delivered(ctx);
        let now = Instant::now();
        if now.duration_since(start).as_secs_f64() < after {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        match (&self.path, self.requested) {
            (Some(_), None) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.requested = Some(now);
            }
            (Some(_), Some(t)) if now.duration_since(t) < Duration::from_secs(3) => {
                ctx.request_repaint();
            }
            _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn save_if_delivered(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else { return };
        let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        let (w, h) = (image.size[0] as u32, image.size[1] as u32);
        match image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8) {
            Ok(()) => eprintln!("screenshot saved to {}", path.display()),
            Err(e) => eprintln!("cannot save screenshot {}: {e}", path.display()),
        }
        self.path = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
