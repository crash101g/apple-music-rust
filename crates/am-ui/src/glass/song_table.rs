//! The songs of the library in columns, as Music for macOS lists them: no
//! covers, striped rows, and names of columns that sort.
use super::{locate, queue_button, song_click, GlassApp};
use crate::lang::{fill, tr};
use crate::theme::{colors, golden};
use crate::{widgets, App, Message};
use am_config::{SongKey, SongSort};
use am_core::Track;
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

mod columns;
use columns::{Columns, LEAD};

/// Width from which the columns fit.
const FROM: f32 = 560.0;
const ROW: f32 = 24.0;
const HEAD: f32 = 26.0;
const GAP: f32 = 8.0;
/// The row clicked last, and the bars of the song that plays.
const ACTIVE: Color = Color::hex(0x3478F6);
const STAR: Color = Color::hex(0xFFCC00);

/// Only in the macOS 27 look, where there is room for the columns, and with a
/// pointer: the rows are too low for a finger or a remote control.
pub(super) fn fits(ui: &Ui) -> bool {
    let pointer = !ui.ctx.input.touch && !ui.ctx.remote;
    golden() && pointer && ui.available_width() >= FROM
}

/// A click on the name of a column sorts by it, and a second one turns it over.
pub(super) fn sorted_by(sort: SongSort, key: SongKey) -> SongSort {
    SongSort {
        key,
        descending: match sort.key == key {
            true => !sort.descending,
            false => key == SongKey::Added,
        },
    }
}

impl GlassApp {
    pub(super) fn song_table(&mut self, ui: &mut Ui, tracks: &[Track], app: &App) {
        let spacing = std::mem::replace(&mut ui.spacing, 0.0);
        let width = ui.available_width();
        let columns = Columns::of(ui.next_pos().x, width);
        let head = ui.allocate(vec2(width, HEAD));
        // The names of the columns stay in sight, and the rows go by under them.
        let clip = ui.clip;
        let top = head.min.y.max(clip.min.y + 8.0);
        self.table_head(ui, app, rect(head.min.x, top, width, HEAD), &columns);
        let from = clip.min.y.max(top + HEAD);
        ui.clip = rect(clip.min.x, from, clip.width(), (clip.max.y - from).max(0.0));
        let reveal = locate::target(ui.ctx, app, tracks);
        // No page here can reorder: a drag in flight ends without a move.
        self.track_drag = None;
        for (index, track) in tracks.iter().enumerate() {
            // A row far from the screen only takes its space. The margin keeps
            // the next rows reachable with the keyboard.
            let row = Rect::from_min_size(ui.next_pos(), vec2(width, ROW));
            if !row.expand(192.0).intersects(&ui.clip) && !ui.ctx.accessibility() {
                let response = ui.allocate_response(row.size(), Sense::Hover);
                if reveal == Some(index) {
                    locate::found(ui.ctx, response.id);
                }
                if response.focused {
                    ui.focusable(response.id);
                }
                if ui.ctx.popup_open(response.id.with("ctx")) {
                    self.track_menu(ui, &response, track, app);
                }
                continue;
            }
            let response = self.table_row(ui, app, track, index, &columns);
            if reveal == Some(index) {
                locate::found(ui.ctx, response.id);
            }
            if song_click::play(ui, app, &response, track, false) {
                let (tracks, start) = self
                    .playlist_view
                    .queue_from(track, index)
                    .unwrap_or_else(|| (tracks.to_vec(), index));
                self.send(Message::PlayTracks { tracks, start });
            }
            if response.rect.intersects(&ui.clip) || ui.ctx.popup_open(response.id.with("ctx")) {
                self.track_menu(ui, &response, track, app);
            }
        }
        ui.spacing = spacing;
        ui.clip = clip;
    }

    fn table_head(&mut self, ui: &mut Ui, app: &App, area: Rect, columns: &Columns) {
        let sort = app.services.config.lock().ui.song_sort;
        let ink = colors::label(app.dark);
        let style = TextStyle::new(12.0);
        let named = [
            (SongKey::Title, tr("Title"), Some(columns.title)),
            (SongKey::Artist, tr("Artist"), Some(columns.artist)),
            (SongKey::Album, tr("Album"), Some(columns.album)),
            (SongKey::Duration, tr("Time"), Some(columns.time)),
            (SongKey::Added, tr("Date Added"), columns.date),
        ];
        for (key, name, place) in named {
            let Some((x, width)) = place else { continue };
            let cell = rect(x, area.min.y, width, HEAD);
            let id = ui.make_id(("song-column", key as u8));
            let head = ui.interact(id, cell, Sense::Click);
            ui.ctx.focusable(id);
            if let Some(node) = ui.access(id, Role::Button, cell) {
                node.label = fill("Sort by {0}", &[&name]);
            }
            if head.clicked {
                self.send(Message::SetSongSort(sorted_by(sort, key)));
            }
            let chosen = sort.key == key;
            let caret = if chosen { 16.0 } else { 0.0 };
            let text = ui.layout_text(name, &style.truncate((width - GAP - caret).max(16.0)));
            let at = match key == SongKey::Duration && !chosen {
                true => x + width - GAP - text.size.x,
                false => x,
            };
            let shade = ink.alpha(if chosen || head.hovered { 0.9 } else { 0.62 });
            let middle = cell.center().y;
            ui.painter()
                .text(vec2(at, middle - text.size.y * 0.5), &text, shade);
            if chosen {
                let icon = match sort.descending {
                    true => Icon::ChevronDown,
                    false => Icon::ChevronUp,
                };
                let at = vec2(x + width - GAP - 6.0, middle);
                ui.painter().icon(at, 10.0, icon, shade);
            }
            let edge = rect(x - 5.0, area.min.y + 6.0, 1.0, HEAD - 12.0);
            ui.painter().fill(edge, 0.0, ink.alpha(0.12));
        }
        let line = rect(area.min.x, area.max.y - 1.0, area.width(), 1.0);
        ui.painter().fill(line, 0.0, ink.alpha(0.1));
    }

    fn table_row(
        &mut self,
        ui: &mut Ui,
        app: &App,
        track: &Track,
        index: usize,
        columns: &Columns,
    ) -> Response {
        let size = vec2(ui.available_width(), ROW);
        let mut response = ui.allocate_response(size, Sense::Click);
        let area = response.rect;
        let visible = area.intersects(&ui.clip);
        let date = columns.date.filter(|_| visible);
        let date = date.and_then(|place| Some((place, widgets::day_added(&track.info)?)));
        let spoken = date.as_ref().filter(|_| ui.ctx.accessibility());
        let spoken = spoken.map(|(_, day)| widgets::date_added(day));
        widgets::accessible(ui, &response, &track.title, spoken, Corner::Radius(4.0));
        if !visible {
            return response;
        }
        // The row clicked last stays lit, as a selection does on a Mac.
        // It is the song that does, wherever the next sort puts it.
        let key = Id::new("song-table-row");
        let song = Some(Id::new(&track.id.0));
        if response.pressed || response.secondary_clicked {
            ui.ctx.set(key, song);
        }
        let lit = ui.ctx.get::<Option<Id>>(key) == song;
        let label = colors::label(app.dark);
        if lit {
            ui.painter().fill(area, 0.0, ACTIVE);
        } else if index % 2 == 1 {
            ui.painter().fill(area, 0.0, label.alpha(0.045));
        }
        let (ink, soft) = match lit {
            true => (Color::WHITE, Color::white(0.85)),
            false => (label, colors::secondary(app.dark)),
        };
        let opacity = ui.opacity;
        if track.info.unavailable {
            ui.opacity = opacity * widgets::UNAVAILABLE;
        }
        let middle = area.center().y;
        let mark = vec2(area.min.x + LEAD * 0.5 - 2.0, middle);
        if app.now.as_ref().is_some_and(|now| now.id == track.id) {
            let playing = app.transport == am_audio::Transport::Playing;
            let bars = if lit { ink } else { ACTIVE };
            widgets::playing_indicator(ui, mark, playing, bars);
        } else if app.favourite_ids.contains(&track.id.0) {
            ui.painter().icon(mark, 12.0, Icon::Star, STAR);
        }

        let (x, width) = columns.title;
        let end = rect(x + width - GAP - 24.0, area.min.y, 24.0, ROW);
        let blue = if lit {
            ink
        } else {
            crate::song_tone::accent(colors::SYSTEM_BLUE)
        };
        let button = app.song_button();
        if queue_button::available(button, track) {
            self.queue_button(ui, &mut response, track, button, end, blue);
        } else {
            let more = ui.interact(response.id.with("more"), end, Sense::Click);
            ui.ctx
                .access_label(more.id, fill("Options for {0}", &[&track.title]));
            let shade = blue.alpha(if more.hovered { 1.0 } else { 0.75 });
            ui.painter().icon(end.center(), 14.0, Icon::Ellipsis, shade);
            response.secondary_clicked |= more.clicked() || more.secondary_clicked;
        }

        let style = TextStyle::new(13.0);
        let mut marks = x;
        let downloaded = app.is_downloaded(&track.id.0);
        let upload = app.upload_badge(&track.id.0);
        let badges = track.info.explicit as u8 + downloaded as u8 + upload.is_some() as u8;
        let badges = 18.0 * f32::from(badges);
        let room = (width - GAP - 28.0 - badges).max(20.0);
        marks += cell(ui, &style, &track.title, (x, room), middle, ink) + 7.0;
        if track.info.explicit {
            crate::glyphs::EXPLICIT.draw(ui, vec2(marks, middle - 5.5), 11.0, soft);
            marks += 18.0;
        }
        if downloaded {
            let at = vec2(marks + 5.5, middle);
            ui.painter().icon(at, 11.0, Icon::Download, soft);
            marks += 18.0;
        }
        if let Some(upload) = upload {
            widgets::draw_upload_badge(ui, vec2(marks + 7.0, middle), upload);
        }
        let (x, width) = columns.artist;
        let width = cell(ui, &style, &track.artist, (x, width - GAP), middle, ink);
        let name = rect(x, middle - 9.0, width, 18.0);
        let link = ui.interact(response.id.with("artist"), name, Sense::Click);
        ui.ctx.access_label(link.id, &track.artist);
        if link.hovered {
            let line = rect(x, middle + 8.0, width, 1.0);
            ui.painter().fill(line, 0.0, ink);
        }
        if link.clicked {
            self.send(Message::OpenTrackArtist {
                id: track.id.0.clone(),
                name: track.artist.clone(),
            });
        }
        let (x, width) = columns.album;
        cell(ui, &style, &track.album, (x, width - GAP), middle, ink);
        let length = match track.info.unavailable {
            true => String::new(),
            false => am_platform::format_duration(track.duration_ms),
        };
        let (x, width) = columns.time;
        let time = ui.layout_text(&length, &style);
        let at = vec2(x + width - GAP - time.size.x, middle - time.size.y * 0.5);
        ui.painter().text(at, &time, ink);
        if let Some(((x, width), date)) = date {
            cell(ui, &style, &date, (x, width - GAP), middle, ink);
        }
        ui.opacity = opacity;
        response
    }
}

/// Writes `text` in its column and returns the width it took.
fn cell(
    ui: &mut Ui,
    style: &TextStyle,
    text: &str,
    (x, room): (f32, f32),
    middle: f32,
    ink: Color,
) -> f32 {
    let text = ui.layout_text(text, &style.truncate(room));
    let at = vec2(x, middle - text.size.y * 0.5);
    ui.painter().text(at, &text, ink);
    text.size.x
}

#[cfg(test)]
mod tests;
