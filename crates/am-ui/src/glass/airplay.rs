//! The AirPlay button of the player and the list of its speakers. The volume of the
//! player is the speaker's own volume while one is chosen.

use rust_glass::prelude::*;

use super::player::bare_button;
use super::{icons, GlassApp};
use crate::lang::tr;
use crate::theme::colors;
use crate::{App, Message};

pub(super) const WIDTH: f32 = 260.0;
/// How often a list that stays open looks for more speakers, in seconds. On the Wi-Fi
/// of a phone or a TV the first answers often come late.
const AGAIN: Option<f64> = if cfg!(target_os = "android") {
    Some(3.0)
} else {
    None
};
/// What the outputs add after the name of a speaker.
const SUFFIX: &str = " (AirPlay)";

/// Whether the music plays on an AirPlay speaker.
pub(super) fn chosen(app: &App) -> bool {
    let config = app.services.config.lock();
    let key = config.audio.device.as_deref();
    key.is_some_and(am_output::is_airplay)
}

impl GlassApp {
    pub(super) fn airplay_button(&mut self, ui: &mut Ui, app: &App, key: &str) {
        let (area, base, clicked) = bare_button(ui, "AirPlay", true);
        let id = Id::new("player-airplay").with(key);
        let color = if chosen(app) {
            crate::song_tone::accent(colors::SYSTEM_BLUE)
        } else {
            base
        };
        icons::OUTPUT.draw_sized(ui, area.center(), color, super::player::size::size());
        if clicked {
            self.send(Message::LoadDevices);
            ui.ctx.toggle_popup(id);
        }
        popup(ui.ctx, id, area, WIDTH, |ui| {
            self.airplay_panel(ui, app);
        });
    }

    /// The speakers, under the volume of the one that plays.
    pub(super) fn airplay_panel(&mut self, ui: &mut Ui, app: &App) {
        super::player::size::at_size(1.0, || {
            // Elsewhere the slider is beside the button.
            if (ui.ctx.remote || cfg!(target_os = "android")) && chosen(app) {
                self.volume_row(ui, app, WIDTH - 50.0);
            }
            self.airplay_speakers(ui, app);
        });
    }

    /// This computer and the speakers found, with a check on the one that plays.
    pub(super) fn airplay_speakers(&mut self, ui: &mut Ui, app: &App) {
        if let Some(every) = AGAIN {
            let asked = Id::new("airplay-asked");
            let now = ui.ctx.time;
            if now - ui.ctx.get::<f64>(asked) >= every {
                ui.ctx.set(asked, now);
                self.send(Message::LoadDevices);
            }
            let wait = std::time::Duration::from_secs_f64(every);
            ui.ctx.request_repaint_after(wait);
        }
        let saved = app.services.config.lock().audio.device.clone();
        let here = !saved.as_deref().is_some_and(am_output::is_airplay);
        let item = MenuItem::new(tr("This device")).checked(here);
        if ui.add(item).clicked() && !here {
            self.send(Message::SelectDevice(None));
        }
        let devices = app.devices();
        let mut speakers = devices
            .iter()
            .filter(|device| am_output::is_airplay(&device.key))
            .peekable();
        if speakers.peek().is_none() {
            // Every list has the outputs of the computer: an empty one is on its way.
            let text = if devices.is_empty() {
                tr("Searching…")
            } else {
                tr("No AirPlay speakers found")
            };
            ui.caption(text);
        }
        for device in speakers {
            let checked = saved.as_deref() == Some(device.key.as_str());
            let name = device.name.strip_suffix(SUFFIX).unwrap_or(&device.name);
            let id = ui.make_id(&device.key);
            if am_output::is_out_of_reach(device) {
                let name = format!("{name} · {}", tr("Not supported"));
                ui.scope_id(id, |ui| {
                    ui.add_enabled(false, |ui| ui.add(MenuItem::new(&name)));
                });
                continue;
            }
            let item = MenuItem::new(name).checked(checked);
            let (item, _) = ui.scope_id(id, |ui| ui.add(item));
            if item.clicked() && !checked {
                self.send(Message::SelectDevice(Some(device.key.clone())));
            }
        }
    }
}
