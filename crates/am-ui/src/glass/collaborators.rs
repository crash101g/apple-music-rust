//! Above the songs of an artist of the library: who they made some with.

use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

use super::GlassApp;
use crate::artist_pictures::ArtistPicturesMessage;
use crate::lang::tr;
use crate::theme::{colors, spacing};
use crate::{widgets, App, Message};

const CHIP: f32 = 40.0;
const PICTURE: f32 = 30.0;
/// The room of the picture and the margins around the name.
const AROUND: f32 = PICTURE + 27.0;
const WIDEST: f32 = 260.0;

impl GlassApp {
    pub(super) fn draw_collaborators(&mut self, ui: &mut Ui, app: &App, artist: &str) {
        let names = app.credits.collaborators(&app.library.tracks, artist);
        if names.is_empty() {
            return;
        }
        let style = TextStyle::new(17.0).weight(Weight::Bold);
        let heading = ui.layout_text(tr("Collaborations"), &style);
        let area = ui.allocate(vec2(ui.available_width(), heading.size.y));
        ui.painter()
            .text(area.min, &heading, colors::label(app.dark));
        ui.space(spacing::SM);

        // As many in a line as there is room for.
        let width = ui.available_width();
        let style = TextStyle::new(14.0).weight(Weight::Medium);
        let mut lines: Vec<Vec<(&str, String, f32)>> = Vec::new();
        let mut used = width;
        for name in &names {
            let fitted = widgets::fitted(name, width.min(WIDEST) - AROUND, 14.0);
            let chip = ui.layout_text(&fitted, &style).size.x + AROUND;
            if used + spacing::SM + chip > width {
                lines.push(Vec::new());
                used = chip;
            } else {
                used += spacing::SM + chip;
            }
            if let Some(line) = lines.last_mut() {
                line.push((name, fitted, chip));
            }
        }

        let mut missing = Vec::new();
        let mut news = false;
        for line in lines {
            let area = ui.allocate(vec2(width, CHIP));
            let mut x = area.min.x;
            for (name, fitted, wide) in line {
                let chip = rect(x, area.min.y, wide, CHIP);
                x += wide + spacing::SM;
                let picture = app.artist_pictures.get(name);
                let image = picture.and_then(|p| self.artwork(Some(p)));
                if chip.intersects(&ui.clip) {
                    news |= app.artist_pictures.missing(name);
                    missing.push(name.to_string());
                }
                if artist_chip(ui, chip, name, &fitted, image, app.dark) {
                    self.send(Message::OpenArtist(name.to_string()));
                }
            }
            ui.space(spacing::XS);
        }
        if news {
            let message = ArtistPicturesMessage::OnScreen(missing);
            self.send(Message::ArtistPictures(message));
        }
        ui.space(spacing::LG);
    }
}

/// Whether it was clicked.
fn artist_chip(
    ui: &mut Ui,
    area: Rect,
    name: &str,
    fitted: &str,
    image: Option<ImageId>,
    dark: bool,
) -> bool {
    let response = ui.row_in_rect(name, area, |ui| {
        ui.allocate_response(area.size(), Sense::Click)
    });
    ui.ctx.focusable(response.id);
    if let Some(node) = ui.access(response.id, Role::Button, area) {
        node.label(name);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let tint = if response.hovered { 0.12 } else { 0.07 };
    ui.painter()
        .fill(area, Corner::Capsule, colors::label(dark).alpha(tint));
    let center = vec2(area.min.x + 5.0 + PICTURE / 2.0, area.center().y);
    let circle = Rect::from_center_size(center, Vec2::splat(PICTURE));
    match image {
        Some(image) => {
            let whole = rect(0.0, 0.0, 1.0, 1.0);
            ui.painter()
                .image(circle, Corner::Capsule, image, whole, Color::WHITE);
        }
        None => ui
            .painter()
            .icon(center, 16.0, Icon::User, colors::secondary(dark)),
    }
    let style = TextStyle::new(14.0).weight(Weight::Medium);
    let layout = ui.layout_text(fitted, &style);
    let at = vec2(circle.max.x + 8.0, area.center().y - layout.size.y / 2.0);
    ui.painter().text(at, &layout, colors::label(dark));
    ui.focus_ring(response.id, area, Corner::Capsule);
    response.clicked()
}
