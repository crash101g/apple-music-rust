//! The app on a TV, used with the arrows, OK and Back of a remote. It looks as on a computer;
//! only the bar of the player that fills the screen is its own.
//!
//! The screen is made of parts, see `Context::focus_zone`. Inside one the arrows go to the next
//! widget; at its edge they go to the part beside it, back to where the remote was there.

use am_config::{ImmersiveConfig, ImmersiveLyrics, PlayerButtons};
use rust_glass::input::Key;
use rust_glass::prelude::*;

use super::{icons, GlassApp};
use crate::lang::tr;
use crate::theme::{colors, Metrics};
use crate::{widgets, App, Message, Repeat, Screen};

pub(super) const MENU: u8 = 1;
pub(super) const PAGE: u8 = 2;
pub(super) const BAR: u8 = 3;
const PLAYER: u8 = 4;
/// Account and Settings, at the lower end of the sidebar.
pub(super) const FOOT: u8 = 5;
/// The list of the settings, at the left of the section it shows.
pub(super) const SECTIONS: u8 = 6;

/// The bar of the player that fills the screen, half the width of its middle buttons, and the
/// size of the ones at the right.
pub(super) const BAR_HEIGHT: f32 = 120.0;
const TRANSPORT: f32 = 164.0;
const SMALL: f32 = 38.0;
/// How far one press moves the song, in milliseconds.
const SEEK: f32 = 10_000.0;

#[derive(Default)]
pub(super) struct Tv {
    /// The page the remote was last on.
    page: Option<Screen>,
    /// Which opening of a section of the settings was seen last.
    section: u64,
    /// Where the remote was on the pages before, to go back there.
    places: Vec<(Screen, Id)>,
    /// The last part beside the sidebar the remote was in: the way out of it leads back there.
    beside: Option<u8>,
    /// How many pages Back could go through.
    depth: usize,
    /// The player was open in the last frame.
    player: bool,
}

/// The part of the sidebar with the row of a page.
fn side_of(screen: &Screen) -> u8 {
    match screen {
        Screen::Account | Screen::Settings => FOOT,
        _ => MENU,
    }
}

/// The part of a page the remote starts in: the settings begin with their list.
pub(super) fn start_of(screen: &Screen) -> u8 {
    match screen {
        Screen::Settings => SECTIONS,
        _ => PAGE,
    }
}

/// A page Back leaves for the one before it, and not for the sidebar, which has no row for it.
fn is_inside(screen: &Screen) -> bool {
    matches!(
        screen,
        Screen::Album(_)
            | Screen::Artist(_)
            | Screen::Playlist(_)
            | Screen::DownloadedGroup(_)
            | Screen::Queue
            | Screen::Lyrics
            | Screen::ListeningCalendar
            | Screen::Diagnostics
    )
}

/// The menus only the player of a TV has: of the effects, of the queue and of AirPlay.
pub(super) fn player_menus() -> [Id; 3] {
    [
        Id::new("player-effects").with("tv-player"),
        Id::new("tv-player-queue"),
        Id::new("player-airplay").with("tv-player"),
    ]
}

/// A round button that fills when the remote is on it, readable from across a room.
fn button(
    ui: &mut Ui,
    (key, name): (&str, &str),
    centre: Vec2,
    size: f32,
    strong: bool,
    draw: impl FnOnce(&mut Ui, Vec2, Color),
) -> Response {
    let area = Rect::from_center_size(centre, Vec2::splat(size));
    let id = ui.make_id(("tv-button", key));
    let response = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
        node.label(name);
    }
    ui.focusable(id);
    let ink = ui.surface.text_color();
    let on = ui.ctx.shows_focus(id);
    let paper = if ui.surface.darkness() > 0.5 {
        Color::BLACK
    } else {
        Color::WHITE
    };
    let (fill, ink) = match (on, strong) {
        (true, _) => (ink, paper),
        (false, true) => (ink.alpha(0.16), ink),
        (false, false) => (ink.alpha(0.0), ink),
    };
    let area = if on { area.expand(3.0) } else { area };
    ui.painter().fill(area, Corner::Capsule, fill);
    draw(ui, centre, ink);
    response
}

impl GlassApp {
    /// Where the arrows lead from one part of the screen to the next, and which part the remote
    /// starts in when the page changed.
    pub(super) fn follow_remote(&mut self, ctx: &mut Context, app: &App) {
        let side = side_of(&app.screen);
        let start = start_of(&app.screen);
        if let Some(zone @ (PAGE | BAR | SECTIONS)) = ctx.zone_in_use() {
            self.tv.beside = Some(zone);
        }
        // To the right of the sidebar are the bar and the left side of the page.
        let bar = self.tv.beside == Some(BAR) && app.now.is_some();
        let beside = if bar { BAR } else { start };
        ctx.zone_exits = vec![
            (MENU, Key::Right, beside),
            // Short ways to the lower end: to the left from any row, and past both ends.
            (MENU, Key::Left, FOOT),
            (MENU, Key::Up, FOOT),
            (MENU, Key::Down, FOOT),
            (FOOT, Key::Up, MENU),
            (FOOT, Key::Left, MENU),
            (FOOT, Key::Right, beside),
            (FOOT, Key::Down, BAR),
            (PAGE, Key::Left, if start == PAGE { side } else { start }),
            (PAGE, Key::Down, BAR),
            (SECTIONS, Key::Left, side),
            (SECTIONS, Key::Right, PAGE),
            (SECTIONS, Key::Down, BAR),
            (BAR, Key::Up, start),
            (BAR, Key::Left, FOOT),
        ];
        ctx.zone_row = BAR;
        ctx.zone_lines = if start == SECTIONS { PAGE } else { 0 };
        ctx.zone_to_field = app.screen == Screen::Search;
        let player = self.big_player.open && app.now.is_some();
        if player != self.tv.player {
            self.tv.player = player;
            ctx.enter_zone(if player { PLAYER } else { BAR }, None);
        }
        let route = app.preferences;
        let section = std::mem::replace(&mut self.tv.section, route.revision) != route.revision;
        let page = app.screen.clone();
        if self.tv.page.as_ref() == Some(&page) {
            if section && page == Screen::Settings {
                // Another section starts at its top.
                ctx.leave_zone(PAGE);
            }
            return;
        }
        let deep = app.history.len();
        let before = self.tv.page.replace(page.clone());
        let depth = std::mem::replace(&mut self.tv.depth, deep);
        if let (Some(before), Some(at)) = (before, ctx.leave_zone(PAGE)) {
            self.tv.places.retain(|(place, _)| *place != before);
            self.tv.places.push((before, at));
            if self.tv.places.len() > 24 {
                self.tv.places.remove(0);
            }
        }
        // Back on a page, the remote is where it left it. A page opened anew starts at its top.
        let place = self.tv.places.iter().position(|(p, _)| *p == page);
        let place = place.map(|at| self.tv.places.remove(at).1);
        // A link to a section leads into it.
        let linked = page == Screen::Settings && route.page.is_some();
        let start = if linked { PAGE } else { start };
        ctx.enter_zone(start, place.filter(|_| deep < depth));
    }

    /// Everything drawn until [`Self::page_done`] belongs to the page.
    pub(super) fn page_begins(ctx: &mut Context) {
        ctx.focus_zone(PAGE);
    }

    pub(super) fn page_done(ctx: &mut Context) {
        ctx.focus_zone(0);
    }

    /// Back: from a page inside another to that one, from there to the sidebar, from it home.
    pub(super) fn remote_back(&mut self, ctx: &mut Context, app: &App) {
        if !ctx.input.take_key(Key::Escape) {
            return;
        }
        if matches!(ctx.zone_in_use(), Some(MENU | FOOT)) {
            if app.screen != Screen::Home {
                self.send(Message::Navigate(Screen::Home));
            } else {
                // There is nothing to go back to: the way out.
                self.confirm = Some(super::Confirm::Exit);
            }
        } else if ctx.zone_in_use() == Some(PAGE) && app.screen == Screen::Settings {
            ctx.enter_zone(SECTIONS, None);
        } else if is_inside(&app.screen) && app.can_go_back() {
            self.send(Message::Back);
        } else {
            ctx.enter_zone(side_of(&app.screen), None);
        }
    }

    /// The sidebar, the same as on a computer. Its lower end, with Account and Settings, is a
    /// part of its own, so that no playlists are in the way to it.
    pub(super) fn draw_tv_sidebar(&mut self, ctx: &mut Context, app: &App, height: f32) {
        ctx.focus_zone(MENU);
        self.draw_sidebar(ctx, app, height);
        ctx.focus_zone(0);
    }

    /// The last row of the sidebar. The app would stay in memory, and go on playing, if it was
    /// only left with Home.
    pub(super) fn tv_exit(&mut self, ui: &mut Ui) {
        use super::shell::{INSET, ROW};
        let area = ui.allocate(vec2(ui.available_width(), ROW));
        let row = rect(
            area.min.x + INSET,
            area.min.y,
            area.width() - INSET * 2.0,
            ROW,
        );
        let id = ui.make_id("tv-exit");
        let response = ui.interact(id, row, Sense::Click);
        let name = tr("Exit");
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, row) {
            node.label(name);
        }
        ui.focusable(id);
        let (ink, soft) = (ui.surface.text_color(), ui.surface.secondary_color());
        if response.hovered {
            ui.painter().fill(row, Corner::Radius(8.0), ink.alpha(0.06));
        }
        let middle = row.center().y;
        ui.painter()
            .icon(vec2(row.min.x + 18.0, middle), 16.0, Icon::Close, soft);
        let at = vec2(row.min.x + 36.0, middle - 9.0);
        widgets::text(ui, at, name, 14.0, Weight::Regular, ink);
        ui.focus_ring(id, row.shrink(3.0), Corner::Radius(8.0));
        if response.clicked {
            self.confirm = Some(super::Confirm::Exit);
        }
    }

    /// Settings at the end of the title of the main pages: one press up from their first row.
    pub(super) fn tv_settings(&mut self, ui: &mut Ui, app: &App) {
        if !matches!(app.screen, Screen::Home | Screen::Browse | Screen::Radio) {
            return;
        }
        const SIZE: f32 = 42.0;
        let at = ui.next_pos();
        let centre = at + vec2(ui.available_width() - SIZE * 0.5 - 4.0, SIZE * 0.5);
        let name = ("settings", tr("Settings"));
        let pressed = button(ui, name, centre, SIZE, true, |ui, at, ink| {
            ui.painter().icon(at, 21.0, Icon::Gear, ink);
        });
        if pressed.clicked {
            self.send(Message::Navigate(Screen::Settings));
        }
    }

    /// The bar of the song, the same as on a computer, below the page.
    pub(super) fn draw_tv_bar(&mut self, ctx: &mut Context, app: &App, metrics: Metrics) {
        if app.now.is_none() {
            return;
        }
        ctx.focus_zone(BAR);
        self.draw_player(ctx, app, metrics);
        ctx.focus_zone(0);
    }

    fn tv_controls(
        &mut self,
        app: &App,
        previous: &Response,
        play: &Response,
        next: &Response,
        heart: &Response,
    ) {
        if previous.clicked {
            self.send(Message::Previous);
        }
        if play.clicked {
            self.send(Message::TogglePlay);
        }
        if next.clicked {
            self.send(Message::Next);
        }
        if heart.clicked {
            if let (Some(track), ..) = super::player::favourite_action(app) {
                self.send(Message::ToggleFavourite(Box::new(track.clone())));
            }
        }
    }

    fn tv_play(&self, ui: &mut Ui, app: &App, at: Vec2, size: f32) -> Response {
        let (icon, name) = if app.transport == am_audio::Transport::Playing {
            (&icons::PAUSE, tr("Pause"))
        } else {
            (&icons::PLAY, tr("Play"))
        };
        button(ui, ("play", name), at, size, true, |ui, at, ink| {
            icon.draw_width(ui, at, ink, size * 0.42);
        })
    }

    fn tv_step(&self, ui: &mut Ui, at: Vec2, size: f32, next: bool) -> Response {
        let (key, icon, name) = if next {
            ("next", &icons::NEXT, tr("Next"))
        } else {
            ("previous", &icons::PREVIOUS, tr("Previous"))
        };
        button(ui, (key, name), at, size, false, |ui, at, ink| {
            icon.draw_width(ui, at, ink, size * 0.52);
        })
    }

    /// The bar of the player that fills the screen. What is above it is the same as on a
    /// computer; the bar has larger buttons, and a line the remote can move the song on.
    pub(super) fn tv_player_bar(
        &mut self,
        ui: &mut Ui,
        app: &App,
        bar: Rect,
        look: ImmersiveConfig,
        show: PlayerButtons,
    ) {
        let Some(track) = app.now.as_ref() else {
            return;
        };
        ui.ctx.focus_zone(PLAYER);
        ui.painter()
            .fill(bar, Corner::Radius(22.0), Color::black(0.5));
        let (ink, quiet) = (Color::WHITE, Color::white(0.66));
        let inner = bar.shrink(14.0);

        let cover = rect(inner.min.x, inner.min.y, 52.0, 52.0);
        let image = self.artwork(track.artwork.as_ref());
        widgets::cover(ui, cover, image, 8.0, true);
        let middle = cover.center().y;
        let centre = bar.center().x;
        let left = cover.max.x + 12.0;
        let width = centre - TRANSPORT - left;
        let mixing = app.is_mixing();
        if mixing {
            let area = rect(left, cover.min.y + 28.0, width, 18.0);
            let playing = app.transport == am_audio::Transport::Playing;
            super::player::mixing(ui, area, 13.0, false, app.mix_bpm(), playing);
        }
        for (text, size, weight, color, y) in [
            (&track.title, 16.0, Weight::Bold, ink, 6.0),
            (&track.artist, 13.0, Weight::Regular, quiet, 28.0),
        ]
        .into_iter()
        .take(if mixing { 1 } else { 2 })
        {
            let style = TextStyle::new(size).weight(weight).truncate(width);
            let text = ui.layout_text(text, &style);
            ui.painter().text(vec2(left, cover.min.y + y), &text, color);
        }

        let at = |x: f32| vec2(centre + x, middle);
        if show.shuffle {
            let name = ("shuffle", tr("Shuffle"));
            let shuffle = button(ui, name, at(-132.0), 40.0, app.shuffle, |ui, at, ink| {
                icons::SHUFFLE.draw_width(ui, at, ink, 28.0);
            });
            if shuffle.clicked {
                self.send(Message::ToggleShuffle);
            }
        }
        let previous = self.tv_step(ui, at(-74.0), 46.0, false);
        let play = self.tv_play(ui, app, at(0.0), 58.0);
        let next = self.tv_step(ui, at(74.0), 46.0, true);
        ui.ctx.zone_home(PLAYER, play.id);
        if show.repeat {
            let name = ("repeat", app.repeat.label());
            let on = app.repeat != Repeat::Off;
            let repeat = button(ui, name, at(132.0), 40.0, on, |ui, at, ink| {
                let icon = if app.repeat == Repeat::One {
                    &icons::REPEAT_ONE
                } else {
                    &icons::REPEAT
                };
                icon.draw_width(ui, at, ink, 28.0);
            });
            if repeat.clicked {
                self.send(Message::CycleRepeat);
            }
        }

        // From the right end inwards.
        let mut x = inner.max.x - 20.0;
        let mut place = || {
            let at = vec2(x, middle);
            x -= 39.0;
            at
        };
        let lounge_name = if look.lounge {
            tr("Exit Lounge Mode")
        } else {
            tr("Lounge Mode")
        };
        let name = ("lounge", lounge_name);
        let lounge = button(ui, name, place(), SMALL, look.lounge, |ui, at, ink| {
            icons::SPARKLES.draw(ui, at, ink);
        });
        let name = ("options", tr("Customize the Player"));
        let options = button(ui, name, place(), SMALL, false, |ui, at, ink| {
            ui.painter().icon(at, 19.0, Icon::Gear, ink);
        });
        let effects = show.effects.then(|| {
            let on = !app.effect().is_plain();
            let name = ("effects", tr("Effects"));
            button(ui, name, place(), SMALL, on, |ui, at, ink| {
                ui.painter().icon(at, 19.0, Icon::Sliders, ink);
            })
        });
        let on = super::airplay::chosen(app);
        let name = ("airplay", "AirPlay");
        let airplay = button(ui, name, place(), SMALL, on, |ui, at, ink| {
            icons::OUTPUT.draw_width(ui, at, ink, 19.0);
        });
        let queue = show.queue.then(|| {
            let name = ("queue", tr("Queue"));
            button(ui, name, place(), SMALL, false, |ui, at, ink| {
                ui.painter().icon(at, 19.0, Icon::Layers, ink);
            })
        });
        let words = (show.lyrics && app.lyrics_available()).then(|| {
            let name = ("lyrics", tr("Lyrics"));
            button(ui, name, place(), SMALL, false, |ui, at, ink| {
                icons::LYRICS.draw_width(ui, at, ink, 19.0);
            })
        });
        let (_, favourite, name) = super::player::favourite_action(app);
        let heart = button(ui, ("heart", name), place(), SMALL, false, |ui, at, ink| {
            let ink = if favourite { colors::FAVOURITE } else { ink };
            ui.painter().icon(at, 19.0, Icon::Heart, ink);
        });

        let line = rect(inner.min.x, cover.max.y + 10.0, inner.width(), 30.0);
        self.tv_timeline(ui, app, line);

        self.tv_controls(app, &previous, &play, &next, &heart);
        if lounge.clicked {
            self.send(Message::SetTvPlayer(ImmersiveConfig {
                lounge: !look.lounge,
                ..look
            }));
        }
        let room = (bar.min.y - 40.0).max(200.0);
        // As dark as the bar: the words are white.
        let mut glass = crate::theme::regular(true);
        glass.tint = glass.tint.map(|tint| crate::song_tone::glass(tint, true));
        let usual = std::mem::replace(&mut ui.ctx.theme.thick, glass);
        let menu = super::immersive::options_id();
        if options.clicked {
            ui.ctx.toggle_popup(menu);
        }
        popup(ui.ctx, menu, options.rect, 372.0, |ui| {
            let list = ScrollArea::new().id("tv-player-options").max_height(room);
            list.show(ui, |ui| self.immersive_settings(ui, look));
        });
        let menu = player_menus()[2];
        if airplay.clicked {
            self.send(Message::LoadDevices);
            ui.ctx.toggle_popup(menu);
        }
        let width = super::airplay::WIDTH;
        popup(ui.ctx, menu, airplay.rect, width, |ui| {
            let list = ScrollArea::new().id("tv-player-airplay").max_height(room);
            list.show(ui, |ui| self.airplay_panel(ui, app));
        });
        if let Some(effects) = effects {
            let menu = player_menus()[0];
            if effects.clicked {
                ui.ctx.toggle_popup(menu);
            }
            popup(ui.ctx, menu, effects.rect, super::effects::WIDTH, |ui| {
                let list = ScrollArea::new().id("tv-player-effects").max_height(room);
                list.show(ui, |ui| self.effects_menu(ui, app, menu));
            });
        }
        if let Some(queue) = queue {
            let menu = player_menus()[1];
            if queue.clicked {
                ui.ctx.toggle_popup(menu);
            }
            popup(ui.ctx, menu, queue.rect, 250.0, |ui| {
                let side = MenuItem::new(tr("Queue at the Side")).checked(look.queue);
                if ui.add(side).clicked() {
                    self.send(Message::SetTvPlayer(ImmersiveConfig {
                        queue: !look.queue,
                        lounge: false,
                        ..look
                    }));
                    ui.ctx.set_popup(menu, false);
                }
                if ui.add(MenuItem::new(tr("Open Queue"))).clicked() {
                    ui.ctx.set_popup(menu, false);
                    self.big_player.open = false;
                    self.send(Message::Navigate(Screen::Queue));
                }
            });
        }
        if let Some(words) = words {
            let menu = super::immersive::lyrics_id();
            if words.clicked {
                ui.ctx.toggle_popup(menu);
            }
            popup(ui.ctx, menu, words.rect, 250.0, |ui| {
                for (name, choice) in [
                    (tr("Full Lyrics"), ImmersiveLyrics::Full),
                    (tr("Lyrics in the Middle"), ImmersiveLyrics::Words),
                    (tr("Hide Lyrics"), ImmersiveLyrics::Hidden),
                ] {
                    let on = look.shown_lyrics() == choice;
                    if ui.add(MenuItem::new(name).checked(on)).clicked() {
                        let mut new = look;
                        new.show_lyrics(choice);
                        self.send(Message::SetTvPlayer(new));
                        ui.ctx.set_popup(menu, false);
                    }
                }
            });
        }
        ui.ctx.theme.thick = usual;
        ui.ctx.focus_zone(0);
    }

    /// How far the song is, and where AutoMix passes to the next. Left and Right move it while the
    /// remote is on the line, and the pointer by a press or a drag.
    fn tv_timeline(&mut self, ui: &mut Ui, app: &App, area: Rect) {
        let quiet = Color::white(0.66);
        if app.on_air() {
            self.seeking = false;
            widgets::text(ui, area.min, tr("LIVE"), 13.0, Weight::Semibold, quiet);
            return;
        }
        let length = app.duration_ms().unwrap_or(0);
        let mut position = app.position_ms().min(length);
        let id = ui.make_id("tv-timeline");
        // A little above the line too, which is thin for a pointer moved by a remote.
        let reach = rect(
            area.min.x,
            area.min.y - 6.0,
            area.width(),
            area.height() + 6.0,
        );
        let response = ui.interact(id, reach, Sense::Drag);
        // A quick press can begin and end in the same frame.
        let down = response.held || response.pressed;
        if let Some(pointer) = response.pointer.filter(|_| down && length > 0) {
            let part = ((pointer.x - area.min.x) / area.width().max(1.0)).clamp(0.0, 1.0);
            let to = part * length as f32;
            position = to as u64;
            self.seeking = true;
            self.send(Message::ScrubberMoved(to));
        } else if self.seeking && !down {
            self.seeking = false;
            self.send(Message::SeekReleased);
        }
        ui.focusable(id);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Slider, reach) {
            node.label(tr("Position"))
                .value(am_platform::format_duration(Some(position)))
                .numeric(position as f64 / 1000.0, 0.0, length as f64 / 1000.0, None);
        }
        if let Some(seconds) = ui.ctx.take_access_number(id).filter(|s| s.is_finite()) {
            let last = (length as f32 - 1000.0).max(0.0);
            self.send(Message::Seek((seconds as f32 * 1000.0).clamp(0.0, last)));
        }
        let on = ui.ctx.shows_focus(id);
        if on && length > 0 {
            let mut to = None;
            if ui.ctx.input.take_key(Key::Left) {
                to = Some((position as f32 - SEEK).max(0.0));
            }
            if ui.ctx.input.take_key(Key::Right) {
                to = Some(
                    (position as f32 + SEEK)
                        .min(length as f32 - 1000.0)
                        .max(0.0),
                );
            }
            if let Some(to) = to {
                self.send(Message::Seek(to));
            }
        }
        let on = on || response.hovered || down;
        let thick = if on { 8.0 } else { 4.0 };
        let line = rect(
            area.min.x,
            area.min.y + 6.0 - thick * 0.5,
            area.width(),
            thick,
        );
        ui.painter().fill(
            line,
            Corner::Capsule,
            Color::white(if on { 0.34 } else { 0.22 }),
        );
        let part = position as f32 / length.max(1) as f32;
        let done = rect(line.min.x, line.min.y, line.width() * part, thick);
        ui.painter().fill(done, Corner::Capsule, Color::WHITE);
        if let Some(begins) = app.mix_begins().filter(|_| length > 0) {
            let at = line.min.x + line.width() * (begins as f32 / length as f32).min(1.0);
            let mark = Rect::from_center_size(vec2(at, line.center().y), vec2(5.0, 16.0));
            let color = crate::song_tone::accent(colors::SYSTEM_BLUE);
            ui.painter().fill(mark, Corner::Capsule, color);
        }
        if on {
            let knob = Rect::from_center_size(vec2(done.max.x, line.center().y), Vec2::splat(16.0));
            ui.painter().fill(knob, Corner::Capsule, Color::WHITE);
        }
        let style = TextStyle::new(13.0);
        let low = area.min.y + 16.0;
        let time = ui.layout_text(&am_platform::format_duration(Some(position)), &style);
        ui.painter().text(vec2(area.min.x, low), &time, quiet);
        let time = ui.layout_text(&am_platform::format_duration(Some(length)), &style);
        let at = vec2(area.max.x - time.size.x, low);
        ui.painter().text(at, &time, quiet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_goes_to_the_page_before_only_from_inside_another() {
        for screen in [
            Screen::Home,
            Screen::Search,
            Screen::Albums,
            Screen::Settings,
            Screen::Account,
        ] {
            assert!(!is_inside(&screen), "{screen:?}");
        }
        for screen in [
            Screen::Queue,
            Screen::Lyrics,
            Screen::ListeningCalendar,
            Screen::Album("1".into()),
            Screen::Playlist("2".into()),
        ] {
            assert!(is_inside(&screen), "{screen:?}");
        }
    }
}
