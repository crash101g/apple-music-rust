//! The colours of the card, taken from the cover, and its controls.

use rust_glass::accessibility::Role;
use rust_glass::geometry::lerp;
use rust_glass::prelude::*;
use rust_glass::Painter;

use super::{GlassApp, Look};
use crate::song_tone;
use crate::theme::colors;

/// Behind a song without a cover.
const NO_COVER: Color = Color::hex(0x6A6A70);
/// Of an icon at rest, and of a bar without the pointer.
pub(super) const BAR: f32 = 5.6;

impl Look {
    /// `amount` is how much of the cover's colour shows, from 0 to 1.
    pub(super) fn new(cover: Color, amount: f32) -> Self {
        let (hue, saturation, value) = cover.to_hsv();
        // A pale or a neon cover would take the words with it: the card keeps to
        // the colours that white reads well on.
        let saturation = (saturation * 0.72 * amount).min(0.62);
        let depth = lerp(0.62, 1.0, (value * 2.0).min(1.0));
        let shade = |share: f32, value: f32, most: f32| {
            let color = Color::from_hsv(hue, saturation * share, value * depth);
            color.lerp(Color::BLACK, 1.0 - (most / color.luma()).min(1.0))
        };
        let tint = Color::from_hsv(hue, saturation * 0.58, 0.97);
        let tint = tint.lerp(Color::WHITE, ((0.74 - tint.luma()) / 0.26).clamp(0.0, 1.0));
        Self {
            top: shade(0.72, 0.48, 0.34),
            middle: shade(1.0, 0.49, 0.32),
            bottom: shade(0.96, 0.32, 0.2),
            tint,
        }
    }
}

impl GlassApp {
    pub(super) fn mini_look(&self) -> Look {
        let config = &self.mini_player.config;
        if config.artwork_backdrop {
            // The share of 0.8, which everybody starts from, is the design.
            let amount = config.backdrop_opacity.clamp(0.25, 1.0) / 0.8;
            Look::new(song_tone::song(NO_COVER), amount)
        } else {
            Look::new(Color::gray(0.3), 1.0)
        }
    }
}

pub(super) fn backdrop(ui: &mut Ui, area: Rect, look: &Look) {
    let middle = area.min.y + area.height() * 0.52;
    let mut painter = ui.painter();
    // The soft edges of the two halves would show as a line where they meet.
    painter.fill(area.expand(1.0), Corner::Radius(0.0), look.middle);
    let down = vec2(0.0, 1.0);
    for (from, to, above, below) in [
        (area.min.y, middle, look.top, look.middle),
        (middle, area.max.y, look.middle, look.bottom),
    ] {
        let part = rect(area.min.x - 1.0, from, area.width() + 2.0, to - from);
        painter.gradient(part, Corner::Radius(0.0), above, below, down);
    }
}

/// A control without a background, which lights up under the pointer. `draw` gets
/// its centre and how large to draw, 1 at rest. Returns whether it was clicked.
pub(super) fn button(
    ui: &mut Ui,
    key: &str,
    area: Rect,
    label: &str,
    enabled: bool,
    draw: impl FnOnce(&mut Ui, Vec2, f32),
) -> Response {
    let id = ui.make_id(key);
    let sense = if enabled { Sense::Click } else { Sense::Hover };
    let mut response = ui.interact(id, area, sense);
    if let Some(node) = ui.access(id, Role::Button, area) {
        node.label(label).disabled = !enabled;
    }
    if enabled {
        ui.focusable(id);
        if ui.ctx.shows_focus(id) {
            // Space here should not also pause the song.
            ui.ctx.input.take_key(rust_glass::input::Key::Space);
        }
    }
    if response.hovered {
        if enabled {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        if !ui.ctx.input.touch {
            tooltip(ui.ctx, id, area, label);
        }
    }
    let lit = response.hovered && enabled;
    let hover = ui.ctx.animate_bool(id.with("hover"), lit, Tuning::SNAP);
    let held = response.held && enabled;
    let press = ui.ctx.animate_bool(id.with("press"), held, Tuning::SNAP);
    if hover > 0.01 {
        let color = Color::white(0.1 * hover.min(1.0));
        ui.painter().fill(area, Corner::Capsule, color);
    }
    draw(ui, area.center(), 1.0 - 0.1 * press);
    ui.focus_ring(id, area, Corner::Capsule);
    response.clicked &= enabled;
    response
}

/// A choice with a name, filled while it is on, as over the queue of the iPhone.
pub(super) fn pill(
    ui: &mut Ui,
    key: &str,
    area: Rect,
    label: &str,
    on: bool,
    look: &Look,
    draw: impl FnOnce(&mut Ui, Vec2, Color),
) -> Response {
    let id = ui.make_id(key);
    let response = ui.interact(id, area, Sense::Click);
    ui.focusable(id);
    if let Some(node) = ui.access(id, Role::Button, area) {
        node.label(label).toggled(on);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        tooltip(ui.ctx, id, area, label);
    }
    let hover = ui.ctx.animate_bool(id, response.hovered, Tuning::SNAP);
    let (fill, ink) = if on {
        (look.tint.fade(0.88 + 0.12 * hover), look.bottom)
    } else {
        (Color::white(0.13 + 0.08 * hover), Color::WHITE)
    };
    ui.painter().fill(area, Corner::Capsule, fill);
    draw(ui, area.center(), ink);
    ui.focus_ring(id, area, Corner::Capsule);
    response
}

/// A thick line with round ends that fills up to `fraction` and thickens under the
/// pointer. Returns whether it is held and, while it is, where.
pub(super) fn bar(
    ui: &mut Ui,
    key: &str,
    area: Rect,
    fraction: f32,
    size: f32,
    look: &Look,
) -> (bool, Option<f32>) {
    let id = ui.make_id(key);
    let response = ui.interact(id, area, Sense::Drag);
    let value = response
        .pointer
        .filter(|_| response.held)
        .map(|at| ((at.x - area.min.x) / area.width().max(1.0)).clamp(0.0, 1.0));
    let active = response.hovered || response.held;
    let grow = ui
        .ctx
        .animate_bool(id, active, Tuning::SNAP)
        .clamp(0.0, 1.2);
    let height = size * (1.0 + 0.5 * grow);
    let top = area.center().y - height * 0.5;
    let track = rect(area.min.x, top, area.width(), height);
    let empty = look.tint.alpha(0.4);
    let full = look.tint.lerp(Color::WHITE, 0.25 + 0.75 * grow.min(1.0));
    let filled = area.width() * value.unwrap_or(fraction).clamp(0.0, 1.0);
    let old = ui.mask;
    let mut painter = ui.painter();
    painter.fill(track, Corner::Capsule, empty);
    // Cut by the shape of the track, so that its end is straight as on the iPhone
    // and a little of it is not a dot.
    let inside = painter.add_mask(track, Corner::Capsule, false, Default::default());
    ui.mask = inside;
    let part = rect(track.min.x, track.min.y, filled, height);
    ui.painter().fill(part, Corner::Radius(0.0), full);
    ui.mask = old;
    (response.held, value)
}

pub(super) fn dots(ui: &mut Ui, center: Vec2, size: f32, color: Color) {
    for step in [-1.0, 0.0, 1.0] {
        let at = center + vec2(step * size * 0.37, 0.0);
        let dot = Rect::from_center_size(at, Vec2::splat(size * 0.235));
        ui.painter().fill(dot, Corner::Capsule, color);
    }
}

pub(super) fn heart(ui: &mut Ui, center: Vec2, size: f32, favourite: bool) {
    let (icon, size, color) = if favourite {
        (Icon::Heart, size, colors::FAVOURITE)
    } else {
        (Icon::HeartOutline, size * 0.96, Color::WHITE)
    };
    ui.painter().icon(center, size, icon, color);
}

/// A pin: the window stays above the others.
pub(super) fn pin(painter: &mut Painter, center: Vec2, color: Color) {
    let head = rect(center.x - 4.5, center.y - 5.5, 9.0, 2.2);
    painter.fill(head, Corner::Capsule, color);
    let body = rect(center.x - 2.7, center.y - 3.6, 5.4, 4.5);
    painter.fill(body, Corner::Radius(1.0), color);
    let brim = rect(center.x - 5.2, center.y + 0.6, 10.4, 1.9);
    painter.fill(brim, Corner::Capsule, color);
    let needle = rect(center.x - 0.8, center.y + 2.3, 1.6, 4.2);
    painter.fill(needle, Corner::Capsule, color);
}

/// A padlock: clicks go to what is below.
pub(super) fn lock(painter: &mut Painter, center: Vec2, size: f32, color: Color) {
    let scale = size / 13.0;
    let shackle = Rect::from_center_size(
        vec2(center.x, center.y - 2.6 * scale),
        vec2(6.2 * scale, 6.2 * scale),
    );
    painter.stroke(shackle, Corner::Capsule, (1.25 * scale).max(1.0), color);
    let body = Rect::from_center_size(
        vec2(center.x, center.y + 2.3 * scale),
        vec2(9.4 * scale, 6.8 * scale),
    );
    painter.fill(body, Corner::Radius(1.9 * scale), color);
}

/// A bar: the strip.
pub(super) fn strip(painter: &mut Painter, center: Vec2, color: Color) {
    let bar = Rect::from_center_size(center, vec2(13.0, 5.0));
    painter.stroke(bar, Corner::Radius(1.6), 1.3, color);
}

/// A window with something in it: back to the larger one.
pub(super) fn expand(painter: &mut Painter, center: Vec2, color: Color) {
    let outer = Rect::from_center_size(center, vec2(13.0, 11.0));
    painter.stroke(outer, Corner::Radius(2.0), 1.3, color);
    let dot = rect(outer.min.x + 2.5, outer.min.y + 2.5, 4.0, 3.0);
    painter.fill(dot, Corner::Radius(0.8), color);
}
