//! The artists of the library: a round picture and the name of each one.

use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

use super::GlassApp;
use crate::artist_pictures::ArtistPicturesMessage;
use crate::lang::tr;
use crate::library_artists::CreditsMessage;
use crate::theme::colors;
use crate::{widgets, App, Message};

const ROW: f32 = 60.0;
const PICTURE: f32 = 44.0;
/// Where the name starts, and the line under it.
const NAME: f32 = 64.0;

/// Keep nearby rows available to keyboard navigation. Screen readers
/// need the complete list regardless of scroll position.
fn artist_window(area: Rect, clip: Rect, count: usize, accessible: bool) -> std::ops::Range<usize> {
    if accessible {
        return 0..count;
    }
    let near = clip.expand(192.0);
    let first = ((near.min.y - area.min.y) / ROW) as usize;
    let end = ((near.max.y - area.min.y) / ROW).ceil() as usize;
    first.min(count)..end.min(count)
}

impl GlassApp {
    pub(super) fn draw_artists(&mut self, ui: &mut Ui, app: &App) {
        widgets::page_title(ui, tr("Artists"), None, app.dark);
        if app.credits.wants() {
            self.send(Message::ArtistCredits(CreditsMessage::Wanted));
        }
        let artists = &app.library.artists;
        if artists.is_empty() {
            let wait = app.library_wait(app.account_songs_read);
            let (title, text) = match wait {
                Some(wait) => (wait, ""),
                None => (tr("No Artists"), tr("Import your music from Settings.")),
            };
            widgets::empty_state(ui, title, text, app.dark);
            return;
        }
        let artists = self.artist_tools(ui, app);
        let count = artists.len();
        if count == 0 {
            widgets::empty_state(ui, tr("No Results"), "", app.dark);
            return;
        }
        let mut on_screen = Vec::new();
        let mut news = false;
        let spacing = std::mem::replace(&mut ui.spacing, 0.0);
        let list = ui.allocate(vec2(ui.available_width(), count as f32 * ROW));
        ui.spacing = spacing;
        for index in artist_window(list, ui.clip, count, ui.ctx.accessibility()) {
            let artist = artists.at(index);
            let row = rect(
                list.min.x,
                list.min.y + index as f32 * ROW,
                list.width(),
                ROW,
            );
            let visible = row.intersects(&ui.clip);
            let picture = app.artist_pictures.get(&artist.name);
            let image = picture
                .filter(|_| visible)
                .and_then(|p| self.artwork(Some(p)));
            if visible {
                news |= app.artist_pictures.missing(&artist.name);
                on_screen.push(artist.name.as_str());
            }
            let last = index + 1 == count;
            if artist_row(ui, row, &artist.name, image, last, app.dark).clicked() {
                self.send(Message::OpenArtist(artist.name.clone()));
            }
        }
        if news {
            let names = on_screen.into_iter().map(String::from).collect();
            let message = ArtistPicturesMessage::OnScreen(names);
            self.send(Message::ArtistPictures(message));
        }
    }
}

fn artist_row(
    ui: &mut Ui,
    area: Rect,
    name: &str,
    image: Option<ImageId>,
    last: bool,
    dark: bool,
) -> Response {
    let response = ui.interact(ui.make_id(("library-artist", name)), area, Sense::Click);
    ui.ctx.focusable(response.id);
    if let Some(node) = ui.access(response.id, Role::Button, area) {
        node.label(name);
    }
    if !area.intersects(&ui.clip) {
        return response;
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        let tint = colors::label(dark).alpha(0.045);
        ui.painter().fill(area, Corner::Radius(10.0), tint);
    }
    let center = vec2(area.min.x + 6.0 + PICTURE / 2.0, area.center().y);
    let circle = Rect::from_center_size(center, Vec2::splat(PICTURE));
    match image {
        Some(image) => {
            let whole = rect(0.0, 0.0, 1.0, 1.0);
            ui.painter()
                .image(circle, Corner::Capsule, image, whole, Color::WHITE);
        }
        None => {
            let disc = colors::label(dark).alpha(0.08);
            ui.painter().fill(circle, Corner::Capsule, disc);
            ui.painter()
                .icon(center, 19.0, Icon::User, colors::secondary(dark));
        }
    }
    let fitted = widgets::fitted(name, area.width() - NAME - 12.0, 16.0);
    let layout = ui.layout_text(&fitted, &TextStyle::new(16.0).weight(Weight::Medium));
    let at = vec2(area.min.x + NAME, area.center().y - layout.size.y / 2.0);
    ui.painter().text(at, &layout, colors::label(dark));
    if !last {
        let line = rect(
            area.min.x + NAME,
            area.max.y - 1.0,
            area.width() - NAME,
            1.0,
        );
        ui.painter().fill(line, 0.0, colors::GLASS_DIVIDER);
    }
    ui.focus_ring(response.id, area, Corner::Radius(10.0));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_artist_lists_keep_keyboard_neighbours_and_the_full_accessible_list() {
        let count = 10_000;
        let list = rect(0.0, -5000.0 * ROW, 720.0, count as f32 * ROW);
        let clip = rect(0.0, 0.0, 720.0, 10.0 * ROW);
        assert_eq!(artist_window(list, clip, count, false), 4996..5014);
        assert_eq!(artist_window(list, clip, count, true), 0..count);
        // A narrower search can leave the old scroll offset beyond the end.
        assert_eq!(artist_window(list, clip, 2, false), 2..2);
        let top = rect(0.0, 0.0, 720.0, 2.0 * ROW);
        assert_eq!(artist_window(top, clip, 2, false), 0..2);
    }
}
