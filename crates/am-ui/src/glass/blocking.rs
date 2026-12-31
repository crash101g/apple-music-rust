//! Blocking from the menu of a song, and the list of what is blocked.
use super::settings::{button, group, row};
use super::GlassApp;
use crate::blocking::{has_artist, has_song, Block, Change};
use crate::lang::{fill, tr};
use crate::{App, Message};
use rust_glass::prelude::*;

impl GlassApp {
    /// The items of the menu of a song. Returns whether one was pressed.
    pub(super) fn block_items(&mut self, ui: &mut Ui, app: &App, track: &am_core::Track) -> bool {
        let (song, artists) = {
            let config = app.services.config.lock();
            let blocked = &config.library.blocked;
            // Each artist on its own when Apple told them apart.
            let names: Vec<String> = match app.links_for(track) {
                Some(links) if !links.artists.is_empty() => {
                    links.artists.iter().map(|(_, name)| name.clone()).collect()
                }
                _ => vec![track.artist.clone()],
            };
            let artists: Vec<_> = names
                .into_iter()
                .filter(|name| !name.is_empty())
                .map(|name| {
                    let on = has_artist(blocked, &name);
                    (name, on)
                })
                .collect();
            (has_song(blocked, track), artists)
        };
        let mut chosen = None;
        let label = if song {
            tr("Allow in Stations Again")
        } else {
            tr("Block from Stations")
        };
        if ui.add(MenuItem::new(label).icon(Icon::Minus)).clicked() {
            chosen = Some((Block::song(track), song));
        }
        for (name, on) in artists {
            let label = if on {
                fill("Unblock {0}", &[&name])
            } else {
                fill("Block {0}", &[&name])
            };
            if ui.add(MenuItem::new(&label).icon(Icon::Minus)).clicked() {
                chosen = Some((Block::Artist(name), on));
            }
        }
        let Some((block, on)) = chosen else {
            return false;
        };
        self.send(Message::Blocking(if on {
            Change::Unblock(block)
        } else {
            Change::Block(block)
        }));
        true
    }

    pub(super) fn blocked_settings(&mut self, ui: &mut Ui, config: &am_config::Config) {
        let blocked = &config.library.blocked;
        group(ui, tr("Blocked from Stations"), |ui| {
            if blocked.is_empty() {
                let text = tr("Block a song or an artist from the menu of a song. Stations and similar songs leave them out, on this computer only.");
                row(ui, tr("Nothing Blocked"), text, 0.0, |_, _| {});
                return;
            }
            let songs = blocked.songs.iter().map(|song| {
                let block = Block::Song {
                    title: song.title.clone(),
                    artist: song.artist.clone(),
                };
                (song.title.as_str(), song.artist.as_str(), block)
            });
            let artists = blocked
                .artists
                .iter()
                .map(|name| (name.as_str(), tr("Artist"), Block::Artist(name.clone())));
            for (index, (name, about, block)) in artists.chain(songs).enumerate() {
                let (pressed, _) = ui.scope_id(ui.make_id(("blocked", index)), |ui| {
                    button(ui, name, about, tr("Unblock"))
                });
                if pressed {
                    self.send(Message::Blocking(Change::Unblock(block)));
                }
            }
        });
    }
}
