//! In the macOS 27 look a wide page has its release beside the top songs, as in
//! Music on a Mac.

use super::*;
use crate::theme::typography;

/// Narrower, the songs would be left with a column too small for their titles.
const WIDTH: f32 = 720.0;
const COVER: f32 = 160.0;
/// The cover of a song is this far from the top of its row.
const SONG_COVER: f32 = (SONG_HEIGHT - 48.0) * 0.5;

pub(super) fn fits(ui: &Ui) -> bool {
    crate::theme::golden() && ui.available_width() >= WIDTH
}

/// The share of the page the release takes, one of two to four columns.
fn columns(width: f32) -> f32 {
    match width {
        ..1000.0 => 2.0,
        ..1500.0 => 3.0,
        _ => 4.0,
    }
}

impl GlassApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_featured_beside(
        &mut self,
        ui: &mut Ui,
        app: &App,
        page: Page,
        name: &str,
        artist: &ArtistPage,
        featured: &Featured,
        account: bool,
    ) {
        let room = ui.available_width();
        let start = ui.next_pos();
        let pitch = (room + spacing::XL) / columns(room);
        let release = rect(start.x, start.y, pitch - spacing::XL, 0.0);
        let songs = rect(start.x + pitch, start.y, room - pitch, 0.0);
        // The arrows make the title of the songs taller than that of the release:
        // both covers start as far from the top, as the frame before tells.
        let heading = ui.make_id("release-heading");
        let head = ui.ctx.get::<f32>(heading);
        let ((), left) = ui.in_rect_sized("release", release, |ui| {
            self.draw_release(ui, app, page, head, featured, account);
        });
        let (top, right) = ui.in_rect_sized("songs", songs, |ui| {
            self.draw_top_songs(ui, app, page, name, artist)
        });
        let top = top - start.y;
        if (top - head).abs() > 0.5 {
            ui.ctx.set(heading, top);
            ui.ctx.request_repaint();
        }
        ui.allocate(vec2(room, left.y.max(right.y)));
    }

    /// Its cover, with the date, the title and the songs at its side, under a
    /// title `head` tall.
    fn draw_release(
        &mut self,
        ui: &mut Ui,
        app: &App,
        page: Page,
        head: f32,
        featured: &Featured,
        account: bool,
    ) {
        let heading = if featured.latest {
            tr("Latest Release")
        } else {
            tr("Featured Release")
        };
        let style = TextStyle::new(typography::SUBTITLE).weight(Weight::Bold);
        let title = ui.layout_text(heading, &style.truncate(ui.available_width()));
        let head = head - ui.spacing;
        let row = ui.allocate(vec2(ui.available_width(), (head + SONG_COVER).max(0.0)));
        let middle = row.min.y + head * 0.5;
        let at = vec2(row.min.x, middle - title.size.y * 0.5);
        ui.painter().text(at, &title, colors::label(app.dark));
        let card = &featured.card;
        let response = ui.allocate_response(vec2(ui.available_width(), COVER), Sense::Click);
        ui.ctx.focusable(response.id);
        ui.ctx.access_label(response.id, &card.title);
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        let area = response.rect;
        let art = rect(area.min.x, area.min.y, COVER, COVER);
        let image = self.listed_artwork(card.artwork.as_ref());
        widgets::cover(ui, art, image, rounded::COVER, app.dark);
        self.request_card_artwork(area.intersects(&ui.clip), card.artwork.as_ref());

        let left = art.max.x + spacing::LG;
        let room = (area.max.x - left).max(40.0);
        let (date, tracks) = release_facts(featured);
        let plain = TextStyle::new(12.0);
        let title = TextStyle::new(13.0).weight(Weight::Semibold);
        let lines = [
            (&date, 1.0, plain, page.soft()),
            (&card.title, 3.0, title, page.ink),
            (&tracks, 1.0, plain, page.soft()),
        ]
        .map(|(text, most, style, color)| {
            // The words that end a line leave some of its width empty.
            let text = widgets::fitted(text, room * (0.1 + 0.9 * most), style.size);
            (ui.layout_text(&text, &style.wrap(room)), color)
        });
        let add = match &card.link {
            CardLink::Album(id) if account => Some(id),
            _ => None,
        };
        let button = add.map_or(0.0, |_| spacing::SM + BUTTON);
        let height: f32 = lines.iter().map(|(line, _)| line.size.y + 1.0).sum();
        let mut y = area.center().y - (height + button) * 0.5;
        for (line, color) in &lines {
            ui.painter().text(vec2(left, y), line, *color);
            y += line.size.y + 1.0;
        }
        let mut opened = response.clicked();
        if let Some(id) = add {
            opened &= !self.add_release(ui, app, page, id, vec2(left, y + spacing::SM));
        }
        ui.focus_ring(response.id, area, Corner::Radius(rounded::COVER));
        if opened {
            self.send(open(&card.link));
        }
    }
}
