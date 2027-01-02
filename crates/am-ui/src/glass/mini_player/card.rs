//! What the Mini Player shows. The places and sizes of the card are those of the
//! Now Playing screen of the iPhone, in points of a window 332 wide.

use am_applemusic::lyrics::active_line;
use am_config::{MiniLayout, MiniLyricsStyle};
use rust_glass::accessibility::Role;
use rust_glass::geometry::lerp;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::widgets::segmented::Segmented;
use rust_glass::widgets::slider::Slider;
use rust_glass::widgets::toggle::Toggle;

use super::parts::{self, button};
use super::{GlassApp, Look, Panel, Wish, BASE_SIZE};
use crate::glass::{collections, icons, marquee, player};
use crate::lang::{fill, tr};
use crate::{widgets, App, Message, Repeat};

/// Above the cover, with the small bar and, under the pointer, the window's own
/// buttons.
const HEADER: f32 = 32.0;
/// From the bottom of the cover to that of the card.
const BELOW: f32 = 340.0;
const OPENING: Tuning = Tuning::new(0.38, 0.92);
/// The letters of a title on the phone, closer than those of small text.
const CUT: &str = "SF Pro Display";
const QUEUE_ROW: f32 = 50.0;
/// Songs of the queue that are drawn.
const QUEUED: usize = 60;

/// Where everything is. `unit` is the size of things, 1 in a window 332 wide.
#[derive(Clone, Copy, Debug)]
struct Places {
    unit: f32,
    cover: Rect,
    corner: f32,
    title: Rect,
    artist: Rect,
    heart: Vec2,
    more: Vec2,
    bar: Rect,
    times: f32,
    transport: f32,
    volume: f32,
    icons: f32,
    /// For the lyrics, the queue or the settings, when they are open.
    panel: Rect,
}

/// `open` goes from 0, with the large cover, to 1, with a panel in its place.
fn places(area: Rect, open: f32) -> Places {
    let unit = (area.width() / BASE_SIZE.x)
        .min(area.height() / BASE_SIZE.y)
        .clamp(0.86, 1.5);
    let width = (area.width() - 54.0 * unit).min(480.0 * unit);
    let left = area.center().x - width * 0.5;
    let room = area.height() - HEADER;
    // A low window first moves the controls closer, then makes the cover smaller.
    let spread = ((room - width) / (BELOW * unit)).clamp(0.74, 1.1);
    let below = BELOW * unit * spread;
    let side = width.min(room - below).max(64.0);
    let top = area.min.y + HEADER + (room - below - side).max(0.0) * 0.5;
    let base = top + side;
    let y = |points: f32| base + points * unit * spread;

    let large = rect(area.center().x - side * 0.5, top, side, side);
    let small = rect(left, area.min.y + HEADER + 2.0, 50.0 * unit, 50.0 * unit);
    let between = |a: f32, b: f32| lerp(a, b, open);
    let cover = Rect {
        min: large.min.lerp(small.min, open),
        max: large.max.lerp(small.max, open),
    };
    let names = between(y(58.0), small.center().y);
    let from = between(left, small.max.x + 11.0 * unit);
    let names_width = (left + width - 70.0 * unit - from).max(20.0);
    let line = |center: f32, height: f32| {
        let top = center - height * unit * 0.5;
        rect(from, top, names_width, height * unit)
    };
    let bar = y(116.5) - 8.5 * unit;
    let panel_top = small.max.y + 10.0 * unit;
    let panel_bottom = bar - 16.0 * unit;
    Places {
        unit,
        cover,
        corner: between(8.5, 5.5) * unit,
        title: line(names - 10.4 * unit, 22.0),
        artist: line(names + 10.2 * unit, 21.0),
        heart: vec2(left + width - 54.0 * unit, names),
        more: vec2(left + width - 14.0 * unit, names),
        bar: rect(left, bar - 11.0 * unit, width, 22.0 * unit),
        times: bar + 17.5 * unit,
        transport: y(181.5),
        volume: y(255.0),
        icons: y(299.0),
        panel: rect(left, panel_top, width, (panel_bottom - panel_top).max(0.0)),
    }
}

/// Words in one line, centred on `center` or from or up to it.
fn words(ui: &mut Ui, center: Vec2, side: f32, text: &str, style: TextStyle, color: Color) {
    let layout = ui.layout_text(text, &style);
    let at = center - vec2(layout.size.x * side, layout.size.y * 0.5);
    ui.painter().text(at, &layout, color);
}

fn square(center: Vec2, side: f32) -> Rect {
    Rect::from_center_size(center, Vec2::splat(side))
}

impl GlassApp {
    pub(super) fn mini_player_card(&mut self, ui: &mut Ui, app: &App, area: Rect, look: &Look) {
        let shown = self.mini_player.shown_panel();
        let open = ui
            .ctx
            .animate_bool(Id::new("mini-panel"), shown.is_some(), OPENING)
            .clamp(0.0, 1.0);
        let at = places(area, open);
        // Everything that is not a control moves the window.
        let drag = ui.interact(ui.make_id("mini-drag"), area, Sense::Drag);
        if drag.pressed {
            ui.ctx.drag_window();
        }
        self.mini_cover_art(ui, app, at.cover, at.corner);
        self.mini_header(ui, app, area);
        if self.mini_player.single_line() {
            let middle = (at.cover.max.y + at.title.min.y) * 0.5;
            let line = rect(
                at.bar.min.x,
                middle - 10.0 * at.unit,
                at.bar.width(),
                20.0 * at.unit,
            );
            self.mini_one_line(ui, app, line, at.unit, (1.0 - 2.0 * open).max(0.0), look);
        }
        // The names fade out on one place and in on the other: on their way they
        // would cross the cover.
        let old = ui.opacity;
        ui.opacity *= ((open - 0.5).abs() * 3.0 - 0.5).clamp(0.0, 1.0);
        self.mini_names(ui, app, &places(area, open.round()), look);
        ui.opacity = old;
        for panel in [Panel::Lyrics, Panel::Queue, Panel::Settings] {
            let here = shown == Some(panel);
            let id = Id::new(("mini-panel", panel as u8));
            let alpha = ui.ctx.animate_bool(id, here, OPENING).clamp(0.0, 1.0);
            let alpha = (alpha * 3.0 - 2.0).max(0.0) * open;
            if alpha < 0.01 || at.panel.height() < 20.0 {
                continue;
            }
            let old = ui.opacity;
            ui.opacity *= alpha;
            ui.add_enabled(here, |ui| match panel {
                Panel::Lyrics => self.mini_lyrics(ui, app, &at),
                Panel::Queue => self.mini_queue(ui, app, &at, look),
                Panel::Settings => self.mini_settings(ui, at.panel, look),
            });
            ui.opacity = old;
        }
        self.mini_timeline(ui, app, &at, look);
        let size = vec2(46.0, 62.0) * at.unit;
        let step = at.bar.width() * 0.32;
        self.mini_transport(ui, app, vec2(area.center().x, at.transport), step, size);
        self.mini_volume(ui, app, &at, look);
        self.mini_icons(ui, app, &at, look);
    }

    fn mini_cover_art(&mut self, ui: &mut Ui, app: &App, area: Rect, corner: f32) {
        let side = area.width();
        let artwork = app.now.as_ref().and_then(|track| track.artwork.as_ref());
        let still = self.large_artwork(artwork);
        let moving = app
            .now
            .as_ref()
            .and_then(player::motion_key)
            .and_then(|key| self.motion_cover(ui.ctx, &key, side));
        for (drop, soft, dark) in [(0.045, 0.105, 0.36), (0.008, 0.016, 0.16)] {
            ui.painter().shadow(
                area.translate(vec2(0.0, side * drop)),
                Corner::Radius(corner),
                side * soft,
                Color::black(dark),
            );
        }
        widgets::cover(ui, area, moving.or(still), corner, true);
        let response = ui.interact(ui.make_id("mini-art"), area, Sense::Drag);
        if response.double_clicked {
            let layout = &mut self.mini_player.config.layout;
            *layout = match layout {
                MiniLayout::Card => MiniLayout::Strip,
                MiniLayout::Strip => MiniLayout::Card,
            };
        } else if response.held && response.delta != Vec2::ZERO {
            ui.ctx.drag_window();
        }
        if let Some(track) = app.now.clone() {
            if response.secondary_clicked || ui.ctx.popup_open(response.id.with("ctx")) {
                self.track_menu(ui, &response, &track, app);
            }
        }
    }

    /// The small bar at the top. With the pointer on the card the buttons of the
    /// window are beside it.
    fn mini_header(&mut self, ui: &mut Ui, app: &App, area: Rect) {
        let y = area.min.y + 17.0;
        let inside = ui.ctx.input.pointer.is_some_and(|at| area.contains(at));
        let shown = self.mini_shown(ui, inside);
        let old = ui.opacity;
        ui.opacity *= shown;
        let soft = Color::white(0.86);
        let at = |x: f32| square(vec2(x, y), 25.0);
        let pinned = self.mini_player.config.always_on_top;
        let pin = button(
            ui,
            "mini-pin",
            at(area.min.x + 22.0),
            tr("Always on Top"),
            true,
            |ui, c, _| {
                let color = if pinned { soft } else { Color::white(0.42) };
                parts::pin(&mut ui.painter(), c, color);
            },
        );
        if pin.clicked {
            self.mini_player.config.always_on_top = !pinned;
        }
        // Only Windows can let the clicks through.
        if cfg!(windows) {
            let label = tr("Click-Through Lock");
            let place = at(area.min.x + 50.0);
            let lock = button(ui, "mini-lock", place, label, true, |ui, c, _| {
                parts::lock(&mut ui.painter(), c, 12.0, soft);
            });
            if lock.clicked {
                self.mini_player.click_through = !self.mini_player.click_through;
            }
        }
        let strip = button(
            ui,
            "mini-to-strip",
            at(area.max.x - 78.0),
            tr("Compact Strip"),
            true,
            |ui, c, _| parts::strip(&mut ui.painter(), c, soft),
        );
        if strip.clicked {
            self.mini_player.config.layout = MiniLayout::Strip;
        }
        self.mini_window_buttons(ui, at(area.max.x - 50.0), at(area.max.x - 22.0), soft);
        ui.opacity = old;

        if app.sleeps() {
            self.mini_sleep_badge(ui, app, vec2(area.center().x, y));
        } else {
            let pill = Rect::from_center_size(vec2(area.center().x, y - 4.0), vec2(50.0, 3.6));
            ui.painter().fill(pill, Corner::Capsule, Color::white(0.38));
        }
    }

    /// How much the buttons show that are there only with the pointer, or the
    /// keyboard, on the player.
    fn mini_shown(&self, ui: &mut Ui, inside: bool) -> f32 {
        const KEYS: [&str; 5] = [
            "mini-pin",
            "mini-lock",
            "mini-to-strip",
            "mini-restore",
            "mini-close",
        ];
        let reached = KEYS.iter().any(|key| ui.ctx.shows_focus(ui.make_id(key)));
        ui.ctx
            .animate_bool(Id::new("mini-hovered"), inside || reached, Tuning::SNAP)
            .clamp(0.0, 1.0)
    }

    fn mini_window_buttons(&mut self, ui: &mut Ui, restore: Rect, close: Rect, color: Color) {
        let label = tr("Exit Mini Player");
        let back = button(ui, "mini-restore", restore, label, true, |ui, c, _| {
            parts::expand(&mut ui.painter(), c, color);
        });
        if back.clicked {
            self.mini_player.wish = Some(Wish::Exit);
        }
        let shut = button(ui, "mini-close", close, tr("Close"), true, |ui, c, _| {
            ui.painter().icon(c, 13.0, Icon::Close, color);
        });
        if shut.clicked {
            self.mini_player.wish = Some(Wish::Close);
        }
    }

    /// The minutes left of the sleep timer, in place of the small bar.
    fn mini_sleep_badge(&mut self, ui: &mut Ui, app: &App, center: Vec2) {
        let text = match app.sleeps_in() {
            Some(minutes) => format!("{minutes}m"),
            None => tr("End|sleep timer").to_string(),
        };
        let layout = ui.layout_text(&text, &TextStyle::new(10.5).weight(Weight::Semibold));
        let pill = Rect::from_center_size(center, vec2(layout.size.x + 27.0, 20.0));
        let badge = button(
            ui,
            "mini-sleep",
            pill,
            tr("Sleep Timer"),
            true,
            |ui, _, _| {
                let mut painter = ui.painter();
                painter.fill(pill, Corner::Capsule, Color::white(0.14));
                let icon = vec2(pill.min.x + 12.0, pill.center().y);
                painter.icon(icon, 11.0, Icon::Clock, Color::WHITE);
                let at = vec2(pill.min.x + 20.0, pill.center().y - layout.size.y * 0.5);
                painter.text(at, &layout, Color::WHITE);
            },
        );
        self.mini_timer_menu(ui, app, "mini-header-sleep", &badge);
    }

    fn mini_timer_menu(&mut self, ui: &mut Ui, app: &App, key: &str, from: &Response) {
        let menu = Id::new(key);
        if from.clicked {
            ui.ctx.toggle_popup(menu);
        }
        popup(ui.ctx, menu, from.rect, 220.0, |ui| {
            self.timer_menu(ui, app, menu);
        });
    }

    fn mini_names(&mut self, ui: &mut Ui, app: &App, at: &Places, look: &Look) {
        let unit = at.unit;
        let title = app
            .now
            .as_ref()
            .map_or("Apple Music", |track| track.title.as_str());
        marquee::line(
            ui,
            "mini-title",
            at.title,
            &[marquee::Segment::plain(title)],
            (
                &TextStyle::new(16.8 * unit)
                    .weight(Weight::Semibold)
                    .family(CUT),
                Color::WHITE,
            ),
            false,
            app.transport,
        );
        let style = TextStyle::new(16.6 * unit).family(CUT);
        let ink = (&style, look.tint);
        self.credits(ui, app, "mini-credits", at.artist, ink, false, false);

        let (track, favourite, label) = player::favourite_action(app);
        let place = square(at.heart, 32.0 * unit);
        let known = track.is_some();
        let heart = button(ui, "mini-favourite", place, label, known, |ui, c, scale| {
            let old = ui.opacity;
            ui.opacity *= if known { 1.0 } else { 0.4 };
            parts::heart(ui, c, 22.0 * unit * scale, favourite);
            ui.opacity = old;
        });
        if let Some(track) = track.filter(|_| heart.clicked) {
            self.send(Message::ToggleFavourite(Box::new(track.clone())));
        }

        let place = square(at.more, 32.0 * unit);
        let label = tr("More Options");
        let mut more = button(ui, "mini-more", place, label, true, |ui, c, scale| {
            parts::dots(ui, c, 17.0 * unit * scale, Color::WHITE);
        });
        self.mini_player.more = Some(more.id);
        more.secondary_clicked |= more.clicked;
        let menu = more.id.with("ctx");
        match app.now.clone().filter(|_| !app.on_radio()) {
            Some(track) => {
                if more.secondary_clicked || ui.ctx.popup_open(menu) {
                    self.track_menu(ui, &more, &track, app);
                }
            }
            None => context_menu(ui.ctx, &more, 260.0, |ui| {
                self.mini_choices(ui, app, menu, None);
            }),
        }
    }

    /// What the card has no place for, in the menu with the three dots.
    pub(in crate::glass) fn mini_choices(
        &mut self,
        ui: &mut Ui,
        app: &App,
        menu: Id,
        face: Option<Id>,
    ) {
        if let Some(face) = face {
            collections::back_item(ui, face);
        }
        let config = self.mini_player.config;
        let mut close = false;
        let item = MenuItem::new(tr("Always on Top")).checked(config.always_on_top);
        if ui.add(item).clicked() {
            self.mini_player.config.always_on_top = !config.always_on_top;
            close = true;
        }
        if cfg!(windows) {
            let on = self.mini_player.click_through;
            let item = MenuItem::new(tr("Click-Through Lock")).checked(on);
            if ui.add(item).clicked() {
                self.mini_player.click_through = !on;
                close = true;
            }
        }
        for (label, icon, action) in [
            (tr("Compact Strip"), Icon::Minus, 0),
            (tr("Settings"), Icon::Sliders, 1),
            (tr("Exit Mini Player"), Icon::Window, 2),
        ] {
            if ui.add(MenuItem::new(label).icon(icon)).clicked() {
                match action {
                    0 => self.mini_player.config.layout = MiniLayout::Strip,
                    1 => self.mini_player.panel = Some(Panel::Settings),
                    _ => self.mini_player.wish = Some(Wish::Exit),
                }
                close = true;
            }
        }
        MenuItem::new(tr("Sleep Timer"))
            .icon(Icon::Clock)
            .submenu(ui, |ui| self.timer_menu(ui, app, menu));
        if close {
            ui.ctx.set_popup(menu, false);
        }
    }

    fn mini_timeline(&mut self, ui: &mut Ui, app: &App, at: &Places, look: &Look) {
        let style = || TextStyle::new(10.4 * at.unit).weight(Weight::Medium);
        let soft = look.tint.alpha(0.62);
        let duration = app.duration_ms().unwrap_or(0);
        if app.on_air() || app.now.is_none() || duration == 0 {
            self.seeking = false;
            ui.add_enabled(false, |ui| {
                parts::bar(ui, "mini-bar", at.bar, 0.0, parts::BAR * at.unit, look)
            });
            if app.on_air() {
                let middle = vec2(at.bar.center().x, at.times);
                words(ui, middle, 0.5, tr("LIVE"), style(), soft);
            }
            return;
        }
        let position = app.position_ms();
        let total = duration as f32;
        let share = position as f32 / total;
        let (held, value) = parts::bar(ui, "mini-bar", at.bar, share, parts::BAR * at.unit, look);
        let id = ui.make_id("mini-bar");
        if let Some(node) = ui.access(id, Role::Slider, at.bar) {
            let total = f64::from(total) / 1000.0;
            let now = (position as f64 / 1000.0).min(total);
            node.label(tr("Position"))
                .value(am_platform::format_duration(Some(position)))
                .numeric(now, 0.0, total, None);
        }
        ui.focusable(id);
        ui.focus_ring(id, at.bar, Corner::Capsule);
        if let Some(seconds) = ui.ctx.take_access_number(id).filter(|s| s.is_finite()) {
            let target = (seconds as f32 * 1000.0).clamp(0.0, (total - 1.0).max(0.0));
            self.send(Message::Seek(target));
        }
        if let Some(begins) = app.mix_begins() {
            // Where AutoMix is going to pass to the next song.
            let x = at.bar.min.x + at.bar.width() * (begins as f32 / total).min(1.0);
            let size = vec2(2.5, parts::BAR * 1.7) * at.unit;
            let mark = Rect::from_center_size(vec2(x, at.bar.center().y), size);
            ui.painter().fill(mark, Corner::Capsule, Color::WHITE);
        }
        if let Some(value) = value {
            self.seeking = true;
            self.send(Message::ScrubberMoved(value * total));
        } else if self.seeking && !held {
            self.seeking = false;
            self.send(Message::SeekReleased);
        }
        let elapsed = am_platform::format_duration(Some(position));
        let left = player::time_left(duration, position);
        let (from, to) = (at.bar.min.x, at.bar.max.x);
        words(ui, vec2(from, at.times), 0.0, &elapsed, style(), soft);
        words(ui, vec2(to, at.times), 1.0, &left, style(), soft);
    }

    /// Previous, play and next, `step` apart. `size` is the width of the first
    /// icon and of the one in the middle.
    fn mini_transport(&mut self, ui: &mut Ui, app: &App, center: Vec2, step: f32, size: Vec2) {
        let enabled = app.now.is_some();
        let ink = Color::white(if enabled { 1.0 } else { 0.4 });
        let playing = app.transport == am_audio::Transport::Playing;
        let (icon, label) = if playing {
            (&icons::PAUSE, tr("Pause"))
        } else {
            (&icons::PLAY, tr("Play"))
        };
        let area = (size.y * 0.88).min(step * 0.98);
        for (key, x, icon, label, width, message) in [
            (
                "mini-prev",
                -step,
                &icons::PREVIOUS,
                tr("Previous"),
                size.x,
                Message::Previous,
            ),
            ("mini-play", 0.0, icon, label, size.y, Message::TogglePlay),
            (
                "mini-next",
                step,
                &icons::NEXT,
                tr("Next"),
                size.x,
                Message::Next,
            ),
        ] {
            let place = square(center + vec2(x, 0.0), area);
            let pressed = button(ui, key, place, label, enabled, |ui, c, scale| {
                icon.draw_width(ui, c, ink, width * scale);
            });
            if pressed.clicked {
                self.send(message);
            }
        }
    }

    fn mini_volume(&mut self, ui: &mut Ui, app: &App, at: &Places, look: &Look) {
        let (unit, y) = (at.unit, at.volume);
        let (left, right) = (at.bar.min.x, at.bar.max.x);
        let soft = look.tint.alpha(0.85);
        let place = square(vec2(left + 8.0 * unit, y), 26.0 * unit);
        let silent = app.volume < 0.01;
        let label = if silent { tr("Volume") } else { tr("Mute") };
        let mute = button(ui, "mini-mute", place, label, true, |ui, c, _| {
            ui.painter().icon(c, 17.5 * unit, Icon::Speaker, soft);
        });
        if mute.clicked {
            let volume = if silent {
                // Remembered from this device, it may be too loud for a speaker.
                let most = app.speaker.as_ref().map_or(1.0, |_| app.unmuted.max(0.1));
                self.mini_player.unmuted_volume.clamp(0.1, most)
            } else {
                self.mini_player.unmuted_volume = app.volume;
                0.0
            };
            self.send(Message::SetVolume(volume));
        }
        let loud = vec2(right - 9.8 * unit, y);
        ui.painter().icon(loud, 20.0 * unit, Icon::Volume, soft);

        let from = left + 21.5 * unit;
        let area = rect(
            from,
            y - 11.0 * unit,
            right - 28.5 * unit - from,
            22.0 * unit,
        );
        let (_, value) = parts::bar(ui, "mini-volume", area, app.volume, parts::BAR * unit, look);
        let id = ui.make_id("mini-volume");
        if let Some(node) = ui.access(id, Role::Slider, area) {
            node.label(tr("Volume"))
                .numeric(f64::from(app.volume), 0.0, 1.0, None);
        }
        ui.focusable(id);
        ui.focus_ring(id, area, Corner::Capsule);
        let mut wheel = ui.scroll_wheel(id.with("wheel"), area, false, true).y;
        if ui.ctx.shows_focus(id) {
            use rust_glass::input::Key;
            for (key, way) in [(Key::Right, 1.0), (Key::Left, -1.0)] {
                if ui.ctx.input.take_key(key) {
                    wheel = way;
                }
            }
        }
        let value = value.or_else(|| {
            let step = app.services.config.lock().audio.volume_step;
            (wheel != 0.0).then(|| (app.volume + wheel.signum() * step).clamp(0.0, 1.0))
        });
        let value = value.or(ui.ctx.take_access_number(id).map(|v| v as f32));
        if let Some(volume) = value.filter(|volume| (volume - app.volume).abs() > 0.001) {
            self.send(Message::SetVolume(volume.clamp(0.0, 1.0)));
        }
    }

    /// Lyrics, output and queue.
    fn mini_icons(&mut self, ui: &mut Ui, app: &App, at: &Places, look: &Look) {
        let unit = at.unit;
        let step = at.bar.width() * 0.347;
        let place = |x: f32| square(vec2(at.bar.center().x + x, at.icons), 34.0 * unit);
        // The one in use has its colours the other way round, as on the iPhone.
        let show = |ui: &mut Ui, c: Vec2, icon: &icons::Icon, width: f32, on: bool, faint: bool| {
            let color = if on {
                let plate = Rect::from_center_size(c, vec2(32.0, 27.0) * unit);
                ui.painter()
                    .fill(plate, Corner::Radius(7.0 * unit), look.tint);
                look.bottom
            } else {
                look.tint.alpha(if faint { 0.3 } else { 0.86 })
            };
            icon.draw_width(ui, c, color, width * unit);
        };

        let missing = (app.now.is_none() || app.lyrics_missing) && !self.mini_player.lyrics_ready;
        let on = self.mini_player.panel == Some(Panel::Lyrics) && self.mini_player.lyrics_ready;
        let label = if missing {
            tr("No synced lyrics")
        } else {
            tr("Lyrics")
        };
        let lyrics = button(
            ui,
            "mini-lyrics",
            place(-step),
            label,
            !missing,
            |ui, c, s| {
                show(ui, c, &icons::LYRICS, 18.0 * s, on, missing);
            },
        );
        if lyrics.clicked {
            self.mini_player.flip(Panel::Lyrics);
        }

        let menu = Id::new("mini-output");
        let opened = ui.ctx.popup_open(menu);
        let label = tr("Audio Output");
        let output = button(ui, "mini-output", place(0.0), label, true, |ui, c, s| {
            show(ui, c, &icons::OUTPUT, 18.6 * s, opened, false);
        });
        if output.clicked {
            self.send(Message::LoadDevices);
            ui.ctx.toggle_popup(menu);
        }
        let width = (ui.ctx.screen.width() - 28.0).min(300.0);
        popup(ui.ctx, menu, output.rect, width, |ui| {
            self.mini_outputs(ui, app, menu);
        });

        let on = self.mini_player.panel == Some(Panel::Queue);
        let queue = button(
            ui,
            "mini-queue",
            place(step),
            tr("Queue"),
            true,
            |ui, c, s| {
                show(ui, c, &icons::QUEUE, 17.6 * s, on, false);
            },
        );
        if queue.clicked {
            self.mini_player.flip(Panel::Queue);
        }
    }

    /// The outputs of this computer, and the other ones with the app.
    fn mini_outputs(&mut self, ui: &mut Ui, app: &App, menu: Id) {
        let saved = app.services.config.lock().audio.device.clone();
        let devices = app.devices();
        let current = saved
            .as_deref()
            .and_then(|key| am_output::chosen(devices, key));
        let height = (ui.ctx.screen.height() * 0.5).min(320.0);
        ScrollArea::new()
            .id("mini-outputs")
            .max_height(height)
            .show(ui, |ui| {
                let item = MenuItem::new(tr("System Default")).checked(saved.is_none());
                if ui.add(item).clicked() {
                    self.send(Message::SelectDevice(None));
                    ui.ctx.set_popup(menu, false);
                }
                // Backends that use names as keys can list one route twice.
                let mut seen = std::collections::HashSet::new();
                let usable = devices.iter().filter(|d| !am_output::is_out_of_reach(d));
                for device in usable.filter(|device| seen.insert(&device.key)) {
                    let checked = current.is_some_and(|current| current.key == device.key);
                    let id = ui.make_id(&device.key);
                    let item = MenuItem::new(&device.name).checked(checked);
                    let (item, _) = ui.scope_id(id, |ui| ui.add(item));
                    if item.clicked() {
                        ui.ctx.set_popup(menu, false);
                        if !checked {
                            self.send(Message::SelectDevice(Some(device.key.clone())));
                        }
                    }
                }
                if super::super::connect::buttons(app).connect {
                    MenuItem::new(tr("Other Devices"))
                        .icon(Icon::Window)
                        .submenu(ui, |ui| self.connect_panel(ui, app, menu));
                }
            });
    }

    fn mini_lyrics(&mut self, ui: &mut Ui, app: &App, at: &Places) {
        let size = (19.5 * at.unit).round();
        let column = (at.panel.min.x, at.panel.width());
        let clip = ui.clip;
        ui.clip = ui.clip.intersect(at.panel.expand2(vec2(20.0, 0.0)));
        self.lyrics_column(ui, app, at.panel, column, size);
        ui.clip = clip;
        let inside = ui
            .ctx
            .input
            .pointer
            .is_some_and(|pointer| at.panel.contains(pointer));
        let id = Id::new("mini-lyrics-large");
        let shown = ui
            .ctx
            .animate_bool(id, inside, Tuning::SNAP)
            .clamp(0.0, 1.0);
        if shown > 0.01 {
            let old = ui.opacity;
            ui.opacity *= shown;
            let place = square(vec2(at.panel.max.x - 12.0, at.panel.min.y + 12.0), 26.0);
            let large = button(
                ui,
                "mini-lyrics-large",
                place,
                tr("Lyrics"),
                true,
                |ui, c, _| {
                    ui.painter().fill(place, Corner::Capsule, Color::black(0.3));
                    parts::expand(&mut ui.painter(), c, Color::WHITE);
                },
            );
            if large.clicked {
                self.mini_player.wish = Some(Wish::Lyrics);
            }
            ui.opacity = old;
        }
    }

    /// The line being sung, between the cover and the title.
    fn mini_one_line(
        &mut self,
        ui: &mut Ui,
        app: &App,
        area: Rect,
        unit: f32,
        alpha: f32,
        look: &Look,
    ) {
        let lines = app.lyrics();
        let now = self.lyrics_position(app);
        let Some(line) = active_line(lines, now).and_then(|index| lines.get(index)) else {
            return;
        };
        let text = line.text.replace('\n', " ");
        if text.trim().is_empty() || alpha <= 0.0 {
            return;
        }
        let response = ui.interact(ui.make_id("mini-line"), area, Sense::Click);
        ui.ctx.access_label(response.id, tr("Lyrics"));
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        if response.clicked {
            self.mini_player.wish = Some(Wish::Lyrics);
        }
        let style = TextStyle::new(12.5 * unit).weight(Weight::Semibold);
        let color = look.tint.lerp(Color::WHITE, 0.5).fade(alpha);
        marquee::line(
            ui,
            "mini-lyric-line",
            area,
            &[marquee::Segment::plain(&text)],
            (&style, color),
            true,
            app.transport,
        );
    }

    /// The play modes, the timer and what comes next.
    fn mini_queue(&mut self, ui: &mut Ui, app: &App, at: &Places, look: &Look) {
        let unit = at.unit;
        let area = at.panel;
        let gap = 8.0 * unit;
        let wide = (area.width() - gap * 2.0) / 3.0;
        let place = |index: f32| {
            let x = area.min.x + index * (wide + gap);
            rect(x, area.min.y, wide, 30.0 * unit)
        };
        let label = if app.shuffle {
            tr("Shuffle On")
        } else {
            tr("Shuffle")
        };
        let shuffle = parts::pill(
            ui,
            "mini-shuffle",
            place(0.0),
            label,
            app.shuffle,
            look,
            |ui, c, color| icons::SHUFFLE.draw(ui, c, color),
        );
        if shuffle.clicked {
            self.send(Message::ToggleShuffle);
        }
        let icon = if app.repeat == Repeat::One {
            &icons::REPEAT_ONE
        } else {
            &icons::REPEAT
        };
        let repeat = parts::pill(
            ui,
            "mini-repeat",
            place(1.0),
            app.repeat.label(),
            app.repeat != Repeat::Off,
            look,
            |ui, c, color| icon.draw(ui, c, color),
        );
        if repeat.clicked {
            self.send(Message::CycleRepeat);
        }
        let label = match app.sleeps_in() {
            Some(minutes) => fill("Music stops in {0} minutes", &[&minutes]),
            None if app.sleeps() => tr("Music stops at the end of this song").into(),
            None => tr("Sleep Timer").to_string(),
        };
        let timer = parts::pill(
            ui,
            "mini-timer",
            place(2.0),
            &label,
            app.sleeps(),
            look,
            |ui, c, color| ui.painter().icon(c, 15.0, Icon::Clock, color),
        );
        self.mini_timer_menu(ui, app, "mini-queue-sleep", &timer);

        let heading = vec2(area.min.x, area.min.y + 47.0 * unit);
        let style = TextStyle::new(13.5 * unit).weight(Weight::Semibold);
        words(ui, heading, 0.0, tr("Up Next"), style, Color::WHITE);
        let top = area.min.y + 60.0 * unit;
        let list = rect(area.min.x - 8.0, top, area.width() + 16.0, area.max.y - top);
        let upcoming = app.upcoming();
        if list.height() < 20.0 {
            return;
        }
        if upcoming.is_empty() {
            let style = TextStyle::new(12.5 * unit);
            let text = tr("No upcoming songs");
            words(ui, list.center(), 0.5, text, style, look.tint.alpha(0.7));
            return;
        }
        let old = ui.mask;
        let soft = Feather {
            left: 0.0,
            top: 6.0,
            right: 0.0,
            bottom: 20.0,
        };
        ui.mask = ui
            .painter()
            .add_mask(list, Corner::Radius(0.0), false, soft);
        ui.in_rect("mini-queue-list", list, |ui| {
            ScrollArea::new()
                .id("mini-queue-scroll")
                .max_height(list.height())
                .show(ui, |ui| {
                    ui.spacing = 0.0;
                    for (place, track) in upcoming.iter().take(QUEUED).enumerate() {
                        self.mini_queued(ui, app, place, track, unit, look);
                    }
                    ui.space(12.0);
                });
        });
        ui.mask = old;
    }

    fn mini_queued(
        &mut self,
        ui: &mut Ui,
        app: &App,
        place: usize,
        track: &am_core::Track,
        unit: f32,
        look: &Look,
    ) {
        let row = ui.allocate(vec2(ui.available_width(), QUEUE_ROW * unit));
        let id = ui.make_id(("mini-queued", place, &track.id.0));
        let response = ui.interact(id, row, Sense::Click);
        ui.ctx.access_label(id, &track.title);
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            ui.painter()
                .fill(row, Corner::Radius(9.0), Color::white(0.1));
        }
        let side = 40.0 * unit;
        let art = rect(row.min.x + 8.0, row.center().y - side * 0.5, side, side);
        let cover = self.artwork(track.artwork.as_ref());
        widgets::cover(ui, art, cover, 5.0 * unit, true);
        let x = art.max.x + 11.0 * unit;
        let room = (row.max.x - x - 10.0).max(24.0);
        for (text, size, y, color) in [
            (&track.title, 13.5, -8.5, Color::WHITE),
            (&track.artist, 12.5, 8.5, look.tint.alpha(0.8)),
        ] {
            let size = size * unit;
            let text = widgets::fitted(text, room, size);
            let at = vec2(x, row.center().y + y * unit);
            words(ui, at, 0.0, &text, TextStyle::new(size), color);
        }
        if response.clicked {
            self.send(Message::PlayQueued(app.queue_index + 1 + place));
        }
    }

    fn mini_settings(&mut self, ui: &mut Ui, area: Rect, look: &Look) {
        let mut new = self.mini_player.config;
        let body = std::mem::replace(&mut ui.ctx.theme.body_size, 13.0);
        let control = std::mem::replace(&mut ui.ctx.theme.control_height, 28.0);
        let percent = |ui: &mut Ui, label: &str, value: &mut f32, least: f32| {
            let line = ui.allocate(vec2(ui.available_width(), 18.0));
            let y = line.center().y;
            let style = TextStyle::new(12.5);
            let text = format!("{}%", (*value * 100.0).round() as u32);
            let soft = look.tint.alpha(0.8);
            words(ui, vec2(line.min.x, y), 0.0, label, style, Color::WHITE);
            words(ui, vec2(line.max.x, y), 1.0, &text, style, soft);
            let mut chosen = value.clamp(least, 1.0);
            let width = ui.available_width();
            ui.add(
                Slider::new(&mut chosen, least..=1.0)
                    .width(width)
                    .scale(0.84),
            );
            *value = (chosen * 100.0).round() / 100.0;
        };
        ui.in_rect("mini-settings", area, |ui| {
            ScrollArea::new()
                .id("mini-settings-scroll")
                .max_height(area.height())
                .show(ui, |ui| {
                    ui.spacing = 5.0;
                    for (label, on, here) in [
                        (tr("Always on Top"), &mut new.always_on_top, true),
                        (
                            tr("Stay Visible on Show Desktop"),
                            &mut new.stay_on_desktop,
                            cfg!(windows),
                        ),
                        (tr("Artwork Glow Backdrop"), &mut new.artwork_backdrop, true),
                        (
                            tr("Global Hotkey (Ctrl+Shift+M)"),
                            &mut new.global_hotkey,
                            cfg!(windows),
                        ),
                    ] {
                        if here {
                            ui.add(Toggle::new(on).label(label).scale(0.8));
                        }
                    }
                    let mut style = usize::from(new.lyrics_style == MiniLyricsStyle::Single);
                    let styles = [tr("Synced Lyrics"), tr("Single-Line Lyrics")];
                    let width = ui.available_width();
                    ui.add(Segmented::new(&mut style, &styles).width(width).scale(0.84));
                    new.lyrics_style = [MiniLyricsStyle::Full, MiniLyricsStyle::Single][style];
                    percent(ui, tr("Backdrop Strength"), &mut new.backdrop_opacity, 0.25);
                    if cfg!(windows) {
                        percent(ui, tr("Window Opacity"), &mut new.window_opacity, 0.6);
                    }
                    let all = Button::new(tr("Settings"))
                        .size(ButtonSize::Small)
                        .width(width);
                    if ui.add(all).clicked() {
                        self.mini_player.wish = Some(Wish::Settings);
                    }
                    ui.space(4.0);
                });
        });
        ui.ctx.theme.body_size = body;
        ui.ctx.theme.control_height = control;
        self.mini_player.config = new;
    }

    /// The card in one line: cover, names and the three transport buttons.
    pub(super) fn mini_player_strip(&mut self, ui: &mut Ui, app: &App, area: Rect, look: &Look) {
        let drag = ui.interact(ui.make_id("mini-drag"), area, Sense::Drag);
        if drag.pressed {
            ui.ctx.drag_window();
        }
        let y = area.center().y;
        let art = square(vec2(area.min.x + 38.0, y), 52.0);
        self.mini_cover_art(ui, app, art, 6.0);

        let inside = ui.ctx.input.pointer.is_some_and(|at| area.contains(at));
        let shown = self.mini_shown(ui, inside);
        let old = ui.opacity;
        ui.opacity *= shown;
        let x = area.max.x - 16.0;
        let close = square(vec2(x, area.min.y + 17.0), 22.0);
        let back = square(vec2(x, area.max.y - 17.0), 22.0);
        let soft = Color::white(0.86);
        let card = button(ui, "mini-restore", back, tr("Card"), true, |ui, c, _| {
            parts::expand(&mut ui.painter(), c, soft);
        });
        if card.clicked {
            self.mini_player.config.layout = MiniLayout::Card;
        }
        let label = tr("Exit Mini Player");
        let exit = button(ui, "mini-close", close, label, true, |ui, c, _| {
            ui.painter().icon(c, 12.5, Icon::Close, soft);
        });
        if exit.clicked {
            self.mini_player.wish = Some(Wish::Exit);
        }
        ui.opacity = old;

        let step = 38.0;
        let center = vec2(area.max.x - 32.0 - step * 1.45, y);
        self.mini_transport(ui, app, center, step, vec2(29.0, 40.0));

        let from = art.max.x + 12.0;
        let width = (center.x - step * 1.5 - 8.0 - from).max(30.0);
        let title = rect(from, y - 19.0, width, 19.0);
        let name = app
            .now
            .as_ref()
            .map_or("Apple Music", |track| track.title.as_str());
        let strong = TextStyle::new(14.0).weight(Weight::Semibold);
        marquee::line(
            ui,
            "mini-title",
            title,
            &[marquee::Segment::plain(name)],
            (&strong, Color::WHITE),
            false,
            app.transport,
        );
        let artist = rect(from, y - 0.5, width, 18.0);
        let style = TextStyle::new(13.0);
        let ink = (&style, look.tint);
        self.credits(ui, app, "mini-credits", artist, ink, false, false);

        // How far the song is, along the bottom edge.
        if let Some(duration) = app.duration_ms().filter(|ms| *ms > 0 && !app.on_air()) {
            let share = (app.position_ms() as f32 / duration as f32).clamp(0.0, 1.0);
            let line = rect(area.min.x, area.max.y - 3.0, area.width(), 3.0);
            let played = rect(line.min.x, line.min.y, line.width() * share, 3.0);
            let mut painter = ui.painter();
            painter.fill(line, Corner::Radius(0.0), look.tint.alpha(0.3));
            painter.fill(played, Corner::Radius(0.0), look.tint);
        }
    }

    /// How to get the clicks back, while they go to what is below.
    pub(super) fn mini_lock_banner(&self, ui: &mut Ui, area: Rect) {
        let style = TextStyle::new(10.0).weight(Weight::Semibold);
        let layout = ui.layout_text("Ctrl+Shift+L", &style);
        let width = layout.size.x + 24.0;
        let pill = rect(area.max.x - width - 8.0, area.max.y - 26.0, width, 18.0);
        let mut painter = ui.painter();
        painter.fill(pill, Corner::Capsule, Color::black(0.6));
        let icon = vec2(pill.min.x + 10.0, pill.center().y);
        parts::lock(&mut painter, icon, 9.0, Color::WHITE);
        let at = vec2(pill.min.x + 17.0, pill.center().y - layout.size.y * 0.5);
        painter.text(at, &layout, Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_fits_at_every_size_it_can_have() {
        for width in (280..=560).step_by(20) {
            for height in (408..=920).step_by(16) {
                let area = rect(0.0, 0.0, width as f32, height as f32);
                for open in [0.0, 1.0] {
                    let at = places(area, open);
                    let why = format!("{width}x{height}, {open}: {at:?}");
                    assert!(at.cover.width() >= 42.0, "{why}");
                    assert!((at.cover.width() - at.cover.height()).abs() < 0.1, "{why}");
                    assert!(at.cover.min.x >= 20.0 && at.cover.min.y >= HEADER, "{why}");
                    assert!(at.title.max.y <= at.artist.min.y + 1.5 * at.unit, "{why}");
                    assert!(at.artist.max.x < at.heart.x, "{why}");
                    if open == 0.0 {
                        assert!(at.cover.max.y + 6.0 <= at.title.min.y, "{why}");
                        assert!(at.artist.max.y <= at.bar.center().y - 6.0, "{why}");
                    } else {
                        assert!(at.cover.max.y < at.panel.min.y, "{why}");
                        assert!(at.panel.height() > 60.0, "{why}");
                        assert!(at.panel.max.y < at.bar.center().y, "{why}");
                    }
                    let button = 27.0 * at.unit;
                    assert!(
                        at.times + 7.0 * at.unit <= at.transport - button + 6.0,
                        "{why}"
                    );
                    assert!(at.transport + button * 0.7 < at.volume - 8.0, "{why}");
                    assert!(at.volume + 10.0 < at.icons, "{why}");
                    assert!(at.icons + 15.0 * at.unit <= area.max.y, "{why}");
                }
            }
        }
    }

    #[test]
    fn words_can_be_read_over_every_cover() {
        let light = |c: Color| {
            let part = |v: f32| {
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
        };
        let contrast = |a: Color, b: Color| (light(a) + 0.05) / (light(b) + 0.05);
        for hue in 0..24 {
            for saturation in [0.0, 0.3, 0.7, 1.0] {
                for value in [0.05, 0.4, 1.0] {
                    let cover = hue_color(hue, saturation, value);
                    for amount in [0.3, 1.0, 1.25] {
                        let look = Look::new(cover, amount);
                        for behind in [look.top, look.middle, look.bottom] {
                            let why = format!("{cover:?} {amount} on {behind:?}");
                            assert!(contrast(Color::WHITE, behind) >= 5.5, "{why}");
                            assert!(contrast(look.tint, behind) >= 3.0, "{why}");
                        }
                    }
                }
            }
        }
    }

    /// The hue of a [`Color`] is taken from one that has it.
    fn hue_color(step: i32, saturation: f32, value: f32) -> Color {
        let turn = step as f32 / 24.0 * std::f32::consts::TAU;
        let channel = |shift: f32| 0.5 + 0.5 * (turn + shift).cos();
        let pure = Color::rgb(channel(0.0), channel(2.1), channel(4.2));
        let (hue, _, _) = pure.to_hsv();
        Color::from_hsv(hue, saturation, value)
    }
}
