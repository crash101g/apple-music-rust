//! Which Discord gets the activity, and the words of the song in it.
use am_config::{DiscordClient, DiscordConfig};
use rust_glass::prelude::*;

use crate::glass::settings::{choice, group, switch};
use crate::lang::tr;

const CLIENTS: [DiscordClient; 4] = [
    DiscordClient::Any,
    DiscordClient::Stable,
    DiscordClient::Ptb,
    DiscordClient::Canary,
];

pub(super) fn send_to(ui: &mut Ui, config: &DiscordConfig, changed: &mut DiscordConfig) {
    let on = CLIENTS.iter().position(|client| *client == config.client);
    // The last three are the names Discord gives them.
    let labels = [tr("Auto"), "Stable", "PTB", "Canary"];
    let text = tr("For when several Discord apps are open.");
    if let Some(index) = choice(ui, tr("Send To|discord"), text, on.unwrap_or(0), &labels) {
        changed.client = CLIENTS[index];
    }
}

pub(super) fn lyrics(ui: &mut Ui, config: &DiscordConfig, changed: &mut DiscordConfig) {
    group(ui, tr("Synced Lyrics"), |ui| {
        let text = tr("The words being sung, in place of the album title. Discord takes a new line every 4 seconds at most.");
        if switch(ui, tr("Lyrics"), text, config.lyrics) {
            changed.lyrics = !config.lyrics;
        }
        let text = tr("The last words stay until the next ones.");
        if config.lyrics && switch(ui, tr("Keep During Breaks"), text, config.lyrics_in_breaks) {
            changed.lyrics_in_breaks = !config.lyrics_in_breaks;
        }
    });
}
