//! A month at a time. Choosing a date uses the same local snapshot, so
//! the keyboard and the pointer never start playback or wait on the disk.

use super::{group, play_count, row, track_count, GlassApp};
use crate::glass::playlists::{long_date, month_name};
use crate::lang::{fill, tr};
use crate::theme::{colors, spacing};
use crate::{widgets, App, HistoryMode, Message};
use am_db::listening::calendar::{Counts, Month};
use chrono::{Datelike, Days, Months, NaiveDate};
use rust_glass::{accessibility::Role, input::Key, prelude::*};

fn month_title(date: NaiveDate) -> String {
    let month = month_name(date.month0() as usize).unwrap();
    fill("{0} {1}|calendar month", &[&tr(month), &date.year()])
}

fn date_title(date: NaiveDate) -> String {
    let iso = date.to_string();
    long_date(&iso).unwrap_or(iso)
}

fn totals(counts: &Counts) -> String {
    let mut value = format!(
        "{} · {}",
        play_count(counts.plays),
        track_count(counts.songs)
    );
    let seconds = counts.listened_ms / 1000;
    if seconds > 0 {
        let time = format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        );
        value.push('\n');
        value.push_str(&fill(
            "Listening time {0} · Finished {1}",
            &[&time, &counts.finished],
        ));
    }
    value
}

fn comparison(month: &Month) -> Option<String> {
    let previous = month.previous?;
    let label = if month.first.month() == month.today.month()
        && month.first.year() == month.today.year()
        && (month.today.day() as usize) < month.days.len()
    {
        "Same days last month · {0}"
    } else {
        "Previous month · {0}"
    };
    Some(fill(label, &[&play_count(previous)]))
}

fn month_header(ui: &mut Ui, month: &Month, ready: bool) -> Option<NaiveDate> {
    let width = ui.available_width();
    let top = ui.allocate(vec2(width, 54.));
    let ink = ui.surface.text_color();
    let label = month_title(month.first);
    let style = TextStyle::new(18.)
        .weight(Weight::Bold)
        .truncate((width - 116.).max(1.));
    let text = ui.layout_text(&label, &style);
    ui.painter().text_centered(top, &text, ink, 1.);
    let next = month
        .first
        .checked_add_months(Months::new(1))
        .filter(|d| *d <= month.today);
    let earlier = month
        .first
        .checked_sub_months(Months::new(1))
        .filter(|_| month.earlier);
    for (x, key, icon, date, title) in [
        (
            top.min.x + 10.,
            "prev",
            Icon::ChevronLeft,
            earlier,
            tr("Previous Month"),
        ),
        (
            top.max.x - 50.,
            "next",
            Icon::ChevronRight,
            next,
            tr("Next Month"),
        ),
    ] {
        let area = rect(x, top.center().y - 20., 40., 40.);
        let clicked = ui.in_rect(key, area, |ui| {
            let response =
                ui.add_enabled(ready && date.is_some(), |ui| widgets::plain_icon(ui, icon));
            ui.ctx.access_label(response.id, title);
            if response.hovered && !ui.ctx.input.touch {
                tooltip(ui.ctx, response.id, area, title);
            }
            if ui.ctx.shows_focus(response.id) {
                ui.ctx.input.take_key(Key::Space);
            }
            response.clicked()
        });
        if clicked && ready {
            return date;
        }
    }
    None
}

const WEEK: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The bar carries the relative count as well as the tint. Today's date
/// and the selected date remain distinguishable without the accent colour.
fn grid(ui: &mut Ui, month: &Month, selection: Id) -> Option<usize> {
    let offset = month.first.weekday().num_days_from_monday() as usize;
    let rows = (offset + month.days.len()).div_ceil(7);
    let peak = month
        .days
        .iter()
        .map(|d| d.plays)
        .max()
        .unwrap_or_default()
        .max(1);
    let width = ui.available_width();
    let step = ((width - 20.) / 7.).max(1.);
    let height = step.clamp(40., 53.);
    let area = ui.allocate(vec2(width, 26. + height * rows as f32 + 10.));
    let ink = ui.surface.text_color();
    let soft = ui.surface.secondary_color();
    let tint = crate::song_tone::accent(colors::SYSTEM_BLUE);
    let left = area.min.x + 10.;
    for (i, name) in WEEK.iter().enumerate() {
        let col = rect(left + i as f32 * step, area.min.y, step, 22.);
        let text = ui.layout_text(
            tr(name),
            &TextStyle::new(12.)
                .weight(Weight::Medium)
                .truncate(step - 2.),
        );
        ui.painter().text_centered(col, &text, soft, 1.);
    }
    let today = month.today;
    let enabled = |date: NaiveDate| date >= month.from && date <= today;
    let mut selected = ui
        .ctx
        .get::<Option<usize>>(selection)
        .filter(|&i| i < month.days.len() && enabled(month.first + Days::new(i as u64)));
    let key = ui.make_id("calendar-days");
    for (i, counts) in month.days.iter().enumerate() {
        let date = month.first + Days::new(i as u64);
        let pos = i + offset;
        let cell = rect(
            left + (pos % 7) as f32 * step,
            area.min.y + 26. + (pos / 7) as f32 * height,
            step,
            height,
        );
        let id = key.with(date);
        let available = enabled(date);
        let response = ui.add_enabled(available, |ui| {
            let response = ui.interact(id, cell, Sense::Click);
            ui.focusable(id);
            response
        });
        if available && response.clicked() {
            selected = if selected == Some(i) { None } else { Some(i) };
        }
        // TV focus already moves spatially and must be free to leave the grid.
        if available && !ui.ctx.remote && ui.ctx.shows_focus(id) {
            ui.ctx.input.take_key(Key::Space);
            for (arrow, delta) in [
                (Key::Left, -1),
                (Key::Right, 1),
                (Key::Up, -7),
                (Key::Down, 7),
            ] {
                if !ui.ctx.input.take_key(arrow) {
                    continue;
                }
                if let Some(next) = i
                    .checked_add_signed(delta)
                    .filter(|&d| d < month.days.len())
                {
                    let target = month.first + Days::new(next as u64);
                    if enabled(target) {
                        selected = Some(next);
                        ui.ctx.move_focus_to(key.with(target));
                    }
                }
                break;
            }
        }
        let active = selected == Some(i);
        let description = || format!("{} · {}", date_title(date), play_count(counts.plays));
        if let Some(node) = ui.access(id, Role::Button, cell) {
            node.label(if available {
                description()
            } else {
                date_title(date)
            })
            .selected(active);
            node.disabled |= !available;
        }
        if response.hovered && available && !ui.ctx.input.touch {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            tooltip(ui.ctx, id, cell, &description());
        }
        if !cell.intersects(&ui.clip) {
            continue;
        }
        let amount = if ui.ctx.theme.reduce_motion {
            u8::from(active) as f32
        } else {
            ui.ctx.animate_bool(id.with("chosen"), active, Tuning::SNAP)
        };
        let strength = counts.plays as f32 / peak as f32;
        let inner = cell.shrink(2.);
        let bg = tint.alpha((0.19 * strength + 0.13 * amount).min(0.32));
        ui.painter().fill(inner, 11., bg);
        if active || response.hovered {
            ui.painter().stroke(
                inner,
                11.,
                if active { 1.8 } else { 1. },
                ink.alpha(if active { 0.88 } else { 0.26 }),
            );
        }
        let day = rect(inner.min.x, inner.min.y, inner.width(), inner.height() - 7.);
        let weight = if active || date == today {
            Weight::Bold
        } else {
            Weight::Medium
        };
        let number = ui.layout_text(&(i + 1).to_string(), &TextStyle::new(14.).weight(weight));
        ui.painter().text_centered(
            day,
            &number,
            if available { ink } else { ink.fade(0.33) },
            1.,
        );
        if counts.plays > 0 {
            let length = ((inner.width() - 14.) * strength).max(4.);
            let mark = rect(
                inner.center().x - length * 0.5,
                inner.max.y - 10.,
                length,
                4.,
            );
            ui.painter().fill(mark, Corner::Capsule, tint);
        }
        ui.focus_ring(id, cell, Corner::Radius(12.));
    }
    if ui.ctx.get::<Option<usize>>(selection) != selected {
        ui.ctx.set(selection, selected);
        ui.ctx.request_repaint();
    }
    selected
}

impl GlassApp {
    pub(in crate::glass) fn draw_listening_calendar(&mut self, ui: &mut Ui, app: &App) {
        ui.horizontal(|ui| {
            let back = widgets::plain_icon(ui, Icon::ChevronLeft);
            ui.ctx.access_label(back.id, tr("Back"));
            if back.clicked() {
                self.send(Message::Back);
            }
            ui.subheading(tr("Listening Calendar"));
        });
        ui.space(spacing::MD);
        let view = &app.calendar;
        if app.history_mode == HistoryMode::Off {
            ui.secondary(tr("Off"));
            return;
        }
        if view.failed {
            ui.secondary(tr("Couldn’t load listening history."));
            if ui.add(Button::new(tr("Try Again"))).clicked() {
                self.send(Message::OpenCalendar(chrono::Local::now().date_naive()));
            }
        }
        let Some(month) = view.month.as_deref() else {
            if view.loading() {
                ui.spinner();
            }
            return;
        };
        let width = ui.available_width().min(1000.);
        let selection = ui.make_id(("listening-calendar", month.first, app.library_cache.login));
        let mut selected = None;
        let calendar = |ui: &mut Ui| {
            group(ui, tr("Only on This PC"), |ui| {
                if let Some(date) = month_header(ui, month, !view.loading()) {
                    self.send(Message::OpenCalendar(date));
                }
                selected = grid(ui, month, selection);
            });
        };
        if width >= 796. {
            let start = ui.next_pos();
            let half = (width - 24.) * 0.5;
            let left = rect(start.x, start.y, half, ui.available_height());
            let right = left.translate(vec2(half + 24., 0.));
            let (_, used) = ui.in_rect_sized("calendar-month", left, calendar);
            let (_, list) = ui.in_rect_sized("calendar-songs", right, |ui| {
                self.calendar_songs(ui, app, month, selection, selected)
            });
            ui.allocate(vec2(width, used.y.max(list.y)));
        } else {
            ui.vertical(width, calendar);
            ui.space(spacing::LG);
            ui.vertical(width, |ui| {
                self.calendar_songs(ui, app, month, selection, selected)
            });
        }
    }

    fn calendar_songs(
        &mut self,
        ui: &mut Ui,
        app: &App,
        month: &Month,
        key: Id,
        selected: Option<usize>,
    ) {
        let counts = selected.map_or(&month.total, |i| &month.days[i]);
        let title = selected.map_or_else(
            || month_title(month.first),
            |i| date_title(month.first + Days::new(i as u64)),
        );
        group(ui, tr("Top Songs"), |ui| {
            let mut detail = totals(counts);
            if selected.is_none() {
                if let Some(previous) = comparison(month) {
                    detail.push('\n');
                    detail.push_str(&previous);
                }
            }
            let past = month.first.month() != month.today.month()
                || month.first.year() != month.today.year();
            let action = if selected.is_some() {
                Some(tr("All Days"))
            } else if past {
                Some(tr("This Month"))
            } else {
                None
            };
            row(
                ui,
                &title,
                &detail,
                if action.is_some() { 128. } else { 0. },
                |ui, width| {
                    if let Some(label) = action {
                        if ui.add(Button::new(label).width(width)).clicked() {
                            if selected.is_some() {
                                ui.ctx.set(key, None::<usize>);
                                ui.ctx.request_repaint();
                            } else {
                                self.send(Message::OpenCalendar(chrono::Local::now().date_naive()));
                            }
                        }
                    }
                },
            );
            self.played_songs(ui, app, &counts.most_played);
            ui.space(6.);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::input::Event;

    #[test]
    fn leap_day_is_selectable_and_arrows_stay_inside_the_retained_period() {
        let date = |day| NaiveDate::from_ymd_opt(2024, 2, day).unwrap();
        let month = Month {
            first: date(1),
            from: date(8),
            today: date(29),
            earlier: false,
            previous: None,
            total: Counts::default(),
            days: (1..=29)
                .map(|day| Counts {
                    plays: day * 2,
                    ..Default::default()
                })
                .collect(),
        };
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        ctx.theme.reduce_motion = true;
        let draw = |ctx: &mut Context, events: &[Event]| {
            ctx.begin_frame(vec2(304., 360.), 1.25, ctx.time + 0.02, events);
            let area = ctx.screen;
            let selected = region(ctx, "calendar", area, |ui| {
                grid(ui, &month, Id::new("selected-date"))
            });
            ctx.end_frame();
            selected
        };
        assert_eq!(draw(&mut ctx, &[]), None);
        let cells = ctx.access_nodes();
        assert_eq!(cells.len(), 29);
        assert!(cells[..7].iter().all(|c| c.disabled));
        assert!(cells[7..].iter().all(|c| c.focusable && !c.disabled));
        assert!(cells
            .iter()
            .all(|c| c.rect.min.x >= 0. && c.rect.max.x <= 304.5 && c.rect.max.y < 360.));
        let last = cells[28].id;
        ctx.move_focus_to(last);
        assert_eq!(draw(&mut ctx, &[Event::Key(Key::Space)]), Some(28));
        assert!(!ctx.input.key(Key::Space));
        assert_eq!(draw(&mut ctx, &[Event::Key(Key::Right)]), Some(28));
        assert!(!ctx.input.key(Key::Right));
        assert_eq!(draw(&mut ctx, &[Event::Key(Key::Up)]), Some(21));
        assert_eq!(draw(&mut ctx, &[Event::Key(Key::Enter)]), None);
    }

    #[test]
    fn translated_six_week_month_fits_the_pane_and_stops_at_today() {
        let date = |d| NaiveDate::from_ymd_opt(2025, 3, d).unwrap();
        let month = Month {
            first: date(1),
            from: date(1),
            today: date(23),
            earlier: true,
            previous: Some(20),
            total: Counts::default(),
            days: (1..=31).map(|_| Counts::default()).collect(),
        };
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        ctx.theme.reduce_motion = true;
        for lang in crate::glass::LANGUAGES {
            crate::lang::tests::only_here(lang.tag);
            for (width, scale) in [(294., 1.25), (342., 2.), (488., 1.), (760., 1.5)] {
                ctx.begin_frame(vec2(width, 440.), scale, ctx.time + 0.02, &[]);
                let area = ctx.screen;
                region(&mut ctx, "activity", area, |ui| {
                    assert!(month_header(ui, &month, true).is_none());
                    assert!(grid(ui, &month, Id::new("no-selection")).is_none());
                });
                ctx.end_frame();
                let nodes = ctx.access_nodes();
                let dates: Vec<_> = nodes.iter().filter(|n| n.rect.min.y > 60.).collect();
                assert_eq!(dates.len(), 31);
                assert!(dates[22].focusable && dates[23].disabled);
                for node in dates {
                    assert!(node.rect.min.x >= 0. && node.rect.max.x <= width + 0.5);
                    assert!(node.rect.max.y <= 440.);
                }
            }
        }
    }
}
