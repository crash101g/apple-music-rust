//! Carrying a song of the immersive queue to another place.
//!
//! The column is turned towards the middle of the window: the pointer is
//! compared with the rows as they are seen, while the landing line is drawn on
//! the turned plane with them.

use rust_glass::prelude::*;
use rust_glass::Tilt;

use super::super::queue::{page_key, queue_insertion};
use super::{tilted, GlassApp};
use crate::track_drag::{line_y, TrackDrag, SLOP};
use crate::widgets;
use crate::{song_tone, App, Message};

/// A row of the column that can be carried.
pub(in crate::glass) struct QueueRow {
    /// Place among the songs to come.
    pub(in crate::glass) place: usize,
    /// On the flat column, before it is turned.
    pub(super) flat: Rect,
    /// As seen on screen.
    pub(in crate::glass) seen: Rect,
}

#[derive(Default)]
pub(in crate::glass) struct Reorder {
    pub(super) drag: Option<TrackDrag>,
    /// The rows laid out this frame.
    pub(in crate::glass) rows: Vec<QueueRow>,
    /// Rows scrolled by the carried one, short of a whole row.
    scrolled: f32,
}

impl Reorder {
    pub fn carrying(&self) -> bool {
        self.drag.is_some()
    }

    /// Forgets a row whose queue changed, or whose release was never seen
    /// because the column was not on screen.
    pub(super) fn check(&mut self, app: &App, input_held: bool) {
        let stale = self.drag.as_ref().is_some_and(|drag| {
            !input_held
                || drag.from >= app.upcoming().len()
                || drag.playlist != page_key(app, drag.from)
        });
        if stale {
            self.drag = None;
        }
    }

    /// A press on the row that moves picks it up; a click never does.
    pub(super) fn pick_up(
        &mut self,
        ui: &Ui,
        app: &App,
        response: &Response,
        row: &QueueRow,
    ) -> bool {
        let moved = response
            .pointer
            .is_some_and(|at| (at - ui.ctx.input.press_origin).length() > SLOP);
        // A swipe on a touch screen scrolls the column.
        if self.drag.is_some()
            || ui.ctx.input.touch
            || !response.held
            || ui.ctx.dragged_id().is_some()
            || !moved
        {
            return false;
        }
        self.scrolled = 0.0;
        self.drag = Some(TrackDrag {
            playlist: page_key(app, row.place),
            from: row.place,
            grab: ui.ctx.input.press_origin.y - row.seen.min.y,
            zone: 0.0,
            target: row.place,
        });
        true
    }

    /// Whole rows to scroll while the carried one is near an end of `list`,
    /// whose rows are `row` points tall.
    pub(super) fn scroll(&mut self, ui: &mut Ui, list: Rect, row: f32) -> f32 {
        let (Some(drag), Some(pointer)) = (&mut self.drag, ui.ctx.input.pointer) else {
            return 0.0;
        };
        let delta = drag.auto_scroll(list, pointer.y, ui.ctx.dt);
        if delta == 0.0 {
            return 0.0;
        }
        ui.ctx.request_repaint();
        self.scrolled += delta / row.max(1.0);
        let whole = self.scrolled.trunc();
        self.scrolled -= whole;
        whole
    }
}

/// Three lines at the end of the row under the pointer: it can be moved.
pub(super) fn grip(ui: &mut Ui, tilt: Tilt, flat: Rect, unit: f32, shown: f32) {
    let middle = flat.center().y;
    let left = flat.max.x - 16.0 * unit;
    let mut painter = tilted(ui, tilt);
    for line in [-3.5, 0.0, 3.5] {
        let line = rect(left, middle + (line - 0.5) * unit, 11.0 * unit, unit);
        painter.fill(line, Corner::Capsule, Color::white(0.55 * shown));
    }
}

impl GlassApp {
    /// Draws the song in the hand and where it would land, and moves it when
    /// it is let go.
    pub(super) fn drop_immersive_row(&mut self, ui: &mut Ui, app: &App, tilt: Tilt, unit: f32) {
        let Some(mut drag) = self.big_player.immersive.reorder.drag.clone() else {
            return;
        };
        let rows = &self.big_player.immersive.reorder.rows;
        let (Some(pointer), Some(track), Some(first)) = (
            ui.ctx.input.pointer,
            app.upcoming().get(drag.from),
            rows.first(),
        ) else {
            self.big_player.immersive.reorder.drag = None;
            return;
        };
        let seen: Vec<(usize, Rect)> = rows.iter().map(|row| (row.place, row.seen)).collect();
        let land = queue_insertion(&seen, drag.from, pointer, app.upcoming().len());
        if ui.ctx.input.released {
            self.big_player.immersive.reorder.drag = None;
            if let Some(to) = land.filter(|to| *to != drag.from) {
                let next = app.queue_index + 1;
                if let (Some(from), Some(to)) =
                    (app.queue_row(next + drag.from), app.queue_row(next + to))
                {
                    self.send(Message::MoveQueueRow { from, to });
                }
            }
            return;
        }
        let (seen_first, flat_first) = (first.seen, first.flat);
        drag.target = land.unwrap_or(drag.from);
        ui.ctx.cursor = rust_glass::context::Cursor::Grab;

        let flat: Vec<(usize, Rect)> = rows.iter().map(|row| (row.place, row.flat)).collect();
        let line = line_y(&flat, drag.from, drag.target)
            .map(|y| rect(flat_first.min.x, y - unit, flat_first.width(), 2.0 * unit));

        // Above the player and its bar, under the pointer, as large as the
        // rows it is carried over. Facing the window, its letters would look
        // larger than theirs at their size.
        let size = seen_first.size();
        let unit = unit * 0.85;
        let at = rect(seen_first.min.x, pointer.y - drag.grab, size.x, size.y);
        let id = Id::new("carried immersive row");
        let layer = ui.ctx.layer(id, Order::Tooltip);
        let mut lifted = Ui::new(&mut *ui.ctx, layer, id.with("copy"), at);
        let corner = Corner::Radius(8.0 * unit);
        lifted
            .painter()
            .shadow(at, corner, 9.0 * unit, Color::black(0.5));
        lifted.painter().fill(at, corner, Color::gray(0.13));
        let art = rect(
            at.min.x + 5.0 * unit,
            at.center().y - 15.0 * unit,
            30.0 * unit,
            30.0 * unit,
        );
        let image = self.artwork(track.artwork.as_ref());
        widgets::cover(&mut lifted, art, image, 5.0 * unit, true);
        let left = art.max.x + 10.0 * unit;
        let room = at.max.x - left - 6.0 * unit;
        for (text, size, weight, alpha, y) in [
            (&track.title, 12.2, Weight::Semibold, 1.0, -14.0),
            (&track.artist, 10.6, Weight::Medium, 0.72, 1.0),
        ] {
            let fitted = widgets::fitted(text, room, size * unit);
            let style = TextStyle::new(size * unit).weight(weight);
            let layout = lifted.layout_text(&fitted, &style);
            let place = vec2(left, at.center().y + y * unit);
            lifted.painter().text(place, &layout, Color::white(alpha));
        }
        // Over the row in the hand, which would hide it.
        if let Some(line) = line {
            let accent = song_tone::accent(crate::theme::colors::SYSTEM_BLUE);
            tilted(&mut lifted, tilt).fill(line, Corner::Capsule, accent);
        }
        self.big_player.immersive.reorder.drag = Some(drag);
    }
}
