//! The app on a TV, used with the arrows, OK and Back of a remote. It looks as on a computer;
//! only the player that fills the screen is its own.
//!
//! The screen is made of parts, see `Context::focus_zone`. Inside one the arrows go to the next
//! widget; at its edge they go to the part beside it, back to where the remote was there.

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
            | Screen::Diagnostics
    )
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
    ui.focusable(id);
    ui.ctx.access_label(id, name);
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

    /// The player that fills the screen. It stands still while the song plays: a picture that
    /// moves would take all the GPU of a TV has.
    pub(super) fn draw_tv_player(&mut self, ctx: &mut Context, app: &App) {
        let Some(track) = app.now.as_ref() else {
            return;
        };
        let area = ctx.screen;
        let was = std::mem::replace(&mut ctx.theme.dark, true);
        let layer = ctx.layer(Id::new("tv-player"), Order::Window);
        ctx.focus_zone(PLAYER);
        let mut ui = Ui::new(ctx, layer, Id::new("tv-player"), area);
        let ui = &mut ui;
        ui.surface = Surface::Glass { dark: 1.0 };
        ui.interact(ui.make_id("ground"), area, Sense::Click);
        ui.painter().fill(area, 0.0, Color::hex(0x101014));
        let whole = rect(0.0, 0.0, 1.0, 1.0);
        let soft = track.artwork.as_ref().and_then(|art| self.cover(art));
        if let Some(soft) = soft.and_then(|cover| cover.backdrop) {
            let uv = rect(0.0, 0.22, 1.0, 0.56);
            ui.painter().image(area, 0.0, soft, uv, Color::white(0.55));
        }
        let (ink, quiet) = (Color::WHITE, Color::white(0.66));

        let side = (area.height() * 0.60).min(area.width() * 0.36);
        let cover = rect(64.0, (area.height() - side) * 0.5 - 8.0, side, side);
        match self.large_artwork(track.artwork.as_ref()) {
            Some(image) => {
                ui.painter()
                    .image(cover, Corner::Radius(14.0), image, whole, Color::WHITE);
            }
            None => widgets::cover(ui, cover, None, 14.0, true),
        }

        let left = cover.max.x + 48.0;
        let width = area.width() - 64.0 - left;
        let mut y = cover.min.y + 10.0;
        let title = TextStyle::new(32.0).weight(Weight::Bold).truncate(width);
        let title = ui.layout_text(&track.title, &title);
        ui.painter().text(vec2(left, y), &title, ink);
        y += title.size.y + 6.0;
        for (text, size) in [(&track.artist, 20.0), (&track.album, 16.0)] {
            if text.is_empty() {
                continue;
            }
            let text = ui.layout_text(text, &TextStyle::new(size).truncate(width));
            ui.painter().text(vec2(left, y), &text, quiet);
            y += text.size.y + 4.0;
        }

        let line = rect(left, cover.center().y + 26.0, width, 24.0);
        self.tv_timeline(ui, app, line);

        let middle = line.max.y + 52.0;
        let centre = left + width * 0.5;
        let shuffle = button(
            ui,
            ("shuffle", tr("Shuffle")),
            vec2(centre - 152.0, middle),
            46.0,
            app.shuffle,
            |ui, at, ink| icons::SHUFFLE.draw_width(ui, at, ink, 32.0),
        );
        let previous = self.tv_step(ui, vec2(centre - 84.0, middle), 52.0, false);
        let play = self.tv_play(ui, app, vec2(centre, middle), 68.0);
        let next = self.tv_step(ui, vec2(centre + 84.0, middle), 52.0, true);
        let repeat = button(
            ui,
            ("repeat", app.repeat.label()),
            vec2(centre + 152.0, middle),
            46.0,
            app.repeat != Repeat::Off,
            |ui, at, ink| {
                let icon = if app.repeat == Repeat::One {
                    &icons::REPEAT_ONE
                } else {
                    &icons::REPEAT
                };
                icon.draw_width(ui, at, ink, 32.0);
            },
        );
        ui.ctx.zone_home(PLAYER, play.id);

        let low = middle + 68.0;
        let (_, favourite, name) = super::player::favourite_action(app);
        let heart = button(ui, ("heart", name), vec2(centre - 64.0, low), 44.0, true, {
            |ui, at, ink| {
                let ink = if favourite { colors::FAVOURITE } else { ink };
                ui.painter().icon(at, 20.0, Icon::Heart, ink);
            }
        });
        let words = button(
            ui,
            ("lyrics", tr("Lyrics")),
            vec2(centre, low),
            44.0,
            true,
            |ui, at, ink| icons::LYRICS.draw_width(ui, at, ink, 20.0),
        );
        let queue = button(
            ui,
            ("queue", tr("Queue")),
            vec2(centre + 64.0, low),
            44.0,
            true,
            |ui, at, ink| ui.painter().icon(at, 20.0, Icon::Layers, ink),
        );

        if let Some(after) = app.upcoming().first() {
            let text = format!("{}: {} \u{2014} {}", tr("Next"), after.title, after.artist);
            let style = TextStyle::new(14.0).truncate(area.width() - 128.0);
            let text = ui.layout_text(&text, &style);
            let at = vec2(64.0, area.max.y - 40.0);
            ui.painter().text(at, &text, quiet);
        }

        self.tv_controls(app, &previous, &play, &next, &heart);
        if shuffle.clicked {
            self.send(Message::ToggleShuffle);
        }
        if repeat.clicked {
            self.send(Message::CycleRepeat);
        }
        if words.clicked && app.lyrics_available() {
            self.big_player.open = false;
            self.send(Message::Navigate(Screen::Lyrics));
            self.send(Message::LoadLyrics(track.id.0.clone()));
        }
        if queue.clicked {
            self.big_player.open = false;
            self.send(Message::Navigate(Screen::Queue));
        }
        ctx.focus_zone(0);
        ctx.theme.dark = was;
    }

    /// How far the song is. Left and Right move it while the remote is on the line.
    fn tv_timeline(&mut self, ui: &mut Ui, app: &App, area: Rect) {
        let quiet = Color::white(0.66);
        if app.on_air() {
            widgets::text(ui, area.min, tr("LIVE"), 13.0, Weight::Semibold, quiet);
            return;
        }
        let length = app.duration_ms().unwrap_or(0);
        let position = app.position_ms().min(length);
        let id = ui.make_id("tv-timeline");
        ui.interact(id, area, Sense::Click);
        ui.focusable(id);
        ui.ctx.access_label(id, tr("Position"));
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
            Screen::Album("1".into()),
            Screen::Playlist("2".into()),
        ] {
            assert!(is_inside(&screen), "{screen:?}");
        }
    }
}
