//! The AirPlay button of the player and the list of its speakers. The volume of the
//! player is the speaker's own volume while one is chosen.

use rust_glass::prelude::*;

use super::player::bare_button;
use super::{icons, GlassApp};
use crate::lang::tr;
use crate::theme::colors;
use crate::{App, Message};

const WIDTH: f32 = 260.0;
/// What the outputs add after the name of a speaker.
const SUFFIX: &str = " (AirPlay)";

/// Whether the music plays on an AirPlay speaker.
fn chosen(app: &App) -> bool {
    let config = app.services.config.lock();
    let key = config.audio.device.as_deref();
    key.is_some_and(am_output::is_airplay)
}

impl GlassApp {
    pub(super) fn airplay_button(&mut self, ui: &mut Ui, app: &App) {
        let (area, base, clicked) = bare_button(ui, "AirPlay", true);
        let id = Id::new("player-airplay");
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
            self.airplay_speakers(ui, app);
        });
    }

    /// This computer and the speakers found, with a check on the one that plays.
    pub(super) fn airplay_speakers(&mut self, ui: &mut Ui, app: &App) {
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
            let item = MenuItem::new(name).checked(checked);
            let (item, _) = ui.scope_id(id, |ui| ui.add(item));
            if item.clicked() && !checked {
                self.send(Message::SelectDevice(Some(device.key.clone())));
            }
        }
    }
}
