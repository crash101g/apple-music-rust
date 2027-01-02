//! A local week. Selecting a day reads the snapshot and never starts playback.

use super::super::playlists::long_date;
use super::{group, play_count, row, track_count, GlassApp};
use crate::lang::{fill, tr};
use crate::theme::colors;
use crate::{App, Message};
use am_db::listening::{Day, Week};
use chrono::{Datelike, NaiveDate};
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

fn selected(week: &Week, chosen: Option<NaiveDate>) -> usize {
    week.days
        .iter()
        .position(|day| Some(day.date) == chosen)
        .or_else(|| week.days.iter().rposition(|day| day.plays > 0))
        .unwrap_or(6)
}

fn description(day: &Day) -> String {
    let iso = day.date.to_string();
    format!(
        "{} · {} · {}",
        long_date(&iso).unwrap_or(iso),
        play_count(day.plays),
        track_count(day.songs)
    )
}

fn chart<'a>(ui: &mut Ui, week: &'a Week) -> &'a Day {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let key = ui.make_id("listening-day");
    let current = selected(week, ui.ctx.get(key));
    let peak = week.days.iter().map(|d| d.plays).max().unwrap_or(0).max(1);
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, 94.0));
    // Give the day buttons the full width on narrow layouts.
    let inset = ((width - 7.0 * 44.0) * 0.5).clamp(0.0, 10.0);
    let step = (width - 2.0 * inset) / 7.0;
    let ink = ui.surface.text_color();
    let accent = crate::song_tone::accent(colors::SYSTEM_BLUE);
    for (i, day) in week.days.iter().enumerate() {
        let cell = rect(
            area.min.x + inset + step * i as f32,
            area.min.y,
            step,
            area.height(),
        );
        if !cell.intersects(&ui.clip) {
            continue;
        }
        let id = key.with(i);
        let response = ui.interact(id, cell, Sense::Click);
        ui.ctx.focusable(id);
        if ui.ctx.shows_focus(id) {
            // Selecting a day must not also toggle playback.
            ui.ctx.input.take_key(rust_glass::input::Key::Space);
        }
        if let Some(node) = ui.access(id, Role::Button, cell) {
            node.label(description(day)).selected(current == i);
        }
        if response.hovered && !ui.ctx.input.touch {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            tooltip(ui.ctx, id, cell, &description(day));
        }
        if response.clicked() {
            ui.ctx.set(key, Some(day.date));
            ui.ctx.request_repaint();
        }
        let hover = ui
            .ctx
            .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
        let active = current == i;
        let base = cell.max.y - 28.0;
        let bar = (step * 0.48).min(34.0);
        let height = if day.plays == 0 {
            2.0
        } else {
            (day.plays as f32 * 56.0 / peak as f32).max(5.0)
        };
        let selected = if ui.ctx.theme.reduce_motion {
            u8::from(active) as f32
        } else {
            ui.ctx
                .animate_bool(id.with("selected"), active, Tuning::SNAP)
        };
        let tint = ink.alpha(0.32 + hover * 0.18).lerp(accent, selected);
        ui.painter().fill(
            cell.shrink(1.5),
            12.0,
            ink.alpha(0.09 * selected + 0.05 * hover * (1.0 - selected)),
        );
        let shape = rect(cell.center().x - bar * 0.5, base - height, bar, height);
        ui.painter().fill(shape, (height * 0.5).min(5.0), tint);
        let weekday = tr(DAYS[day.date.weekday().num_days_from_monday() as usize]);
        let style = TextStyle::new(12.0).weight(if active {
            Weight::Semibold
        } else {
            Weight::Regular
        });
        let mut label = ui.layout_text(weekday, &style);
        if label.size.x > step - 4.0 {
            label = ui.layout_text(&day.date.day().to_string(), &style);
        }
        let at = vec2(cell.center().x - label.size.x * 0.5, base + 5.0);
        ui.painter().text(at, &label, ink);
        ui.focus_ring(id, cell, Corner::Radius(12.0));
    }
    &week.days[current]
}

impl GlassApp {
    pub(super) fn listening_week(&mut self, ui: &mut Ui, app: &App, week: &Week) {
        group(ui, tr("Last 7 Days on This PC"), |ui| {
            let totals = play_count(week.plays());
            let previous = fill("Previous 7 days · {0}", &[&play_count(week.previous)]);
            let ready = week.days.iter().any(|day| {
                day.top
                    .as_deref()
                    .is_some_and(|(track, _)| crate::queue::playable(track))
            });
            row(
                ui,
                &totals,
                &previous,
                if ready { 146.0 } else { 0.0 },
                |ui, width| {
                    if !ready {
                        return;
                    }
                    let play = ui.add(Button::new(tr("Play Highlights")).width(width));
                    if ui.ctx.shows_focus(play.id) {
                        ui.ctx.input.take_key(rust_glass::input::Key::Space);
                    }
                    if play.hovered && !ui.ctx.input.touch {
                        tooltip(
                            ui.ctx,
                            play.id,
                            play.rect,
                            tr("Each day's top song, without repeats."),
                        );
                    }
                    if play.clicked() {
                        self.send(Message::PlayHighlights(app.listening_request));
                    }
                },
            );
            let day = chart(ui, week);
            let width = ui.available_width();
            let text = ui.layout_text(&description(day), &TextStyle::new(13.0).wrap(width - 36.0));
            let area = ui.allocate(vec2(width, text.size.y + 16.0));
            let ink = ui.surface.text_color();
            ui.painter().text(area.min + vec2(18.0, 10.0), &text, ink);
            self.played_songs(ui, app, day.top.as_deref());
            ui.space(6.0);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_sync_tests::track;
    use crate::settings::weekly_highlights;

    fn empty_week() -> Week {
        Week {
            days: std::array::from_fn(|i| Day {
                date: NaiveDate::from_ymd_opt(2026, 2, i as u32 + 1).unwrap(),
                plays: 0,
                songs: 0,
                top: None,
            }),
            previous: 3,
        }
    }

    #[test]
    fn selecting_a_day_consumes_the_playback_shortcut() {
        use rust_glass::input::{Event, Key};
        let week = empty_week();
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let draw = |ctx: &mut Context, time, input: &[Event]| {
            let size = vec2(294., 120.);
            ctx.begin_frame(size, 1.25, time, input);
            let id = Id::new("weekly-chart");
            let layer = ctx.layer(id, Order::Content);
            let mut ui = Ui::new(ctx, layer, id, Rect::from_min_size(Vec2::ZERO, size));
            let date = chart(&mut ui, &week).date;
            ctx.end_frame();
            date
        };
        assert_eq!(draw(&mut ctx, 0., &[]), week.days[6].date);
        let days = ctx.access_nodes();
        assert_eq!(days.len(), 7);
        let first = days[0].id;
        ctx.move_focus_to(first);
        draw(&mut ctx, 0.02, &[Event::Key(Key::Space)]);
        assert!(!ctx.input.key(Key::Space));
        assert_eq!(draw(&mut ctx, 0.04, &[]), week.days[0].date);
    }

    #[test]
    fn daily_picks_keep_order_and_skip_repeats_and_unavailable_songs() {
        let mut week = empty_week();
        assert!(weekly_highlights(&week).is_empty());
        assert_eq!(selected(&week, None), 6);
        for (i, id) in [(0, "b"), (2, "c"), (3, "a"), (5, "b")] {
            let mut song = track(id, id, 60_000);
            song.info.unavailable = id == "c";
            week.days[i].top = Some(Box::new((song, 1)));
            week.days[i].plays = 1;
            week.days[i].songs = 1;
        }
        assert_eq!(selected(&week, None), 5);
        assert_eq!(selected(&week, Some(week.days[1].date)), 1);
        assert_eq!(selected(&week, week.days[0].date.pred_opt()), 5);
        let tracks = weekly_highlights(&week);
        let ids: Vec<_> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
    }
}
