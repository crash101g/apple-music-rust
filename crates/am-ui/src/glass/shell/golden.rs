//! The sidebar of the macOS 27 look: narrower, with blue outline icons and the
//! account beside the settings at the bottom. From the pull request of
//! LinuxAPerte, measured there on Music for macOS 27.2.

use rust_glass::prelude::*;

use super::{disclosure, Entry, GlassApp, INSET};
use crate::chrome::TITLE_BAR;
use crate::lang::tr;
use crate::theme::{colors, sidebar_width};
use crate::widgets;
use crate::{App, Message, Screen, SidebarSection};

pub(super) const ROW: f32 = 32.0;
pub(super) const HEADER: f32 = 32.0;
const FOOTER: f32 = 58.0;
/// Where the first row starts, under the window buttons.
const TOP: f32 = 54.0;
/// From the edge of a row to the middle of its icon, and to its words.
pub(super) const ICON: f32 = 27.5;
const WORDS: f32 = 45.5;

pub(super) fn blue() -> Color {
    crate::song_tone::accent(colors::SYSTEM_BLUE)
}

/// The words, the section names and the row of the page on screen.
pub(super) fn inks(dark: bool) -> (Color, Color, Color) {
    if dark {
        (
            colors::LABEL_DARK,
            colors::LABEL_SECONDARY_DARK,
            Color::white(0.12),
        )
    } else {
        (colors::TEXT, colors::TEXT_SECONDARY, Color::black(0.1))
    }
}

/// Search comes first, and the library is in the order of Music: what is pinned,
/// then the pages.
pub(super) fn arrange<'a>(entries: &mut Vec<Entry<'a>>, app: &'a App) {
    let rank = |entry: &Entry<'_>| match entry {
        Entry::Item { screen, .. } => match screen {
            Screen::Search => 0,
            Screen::Home => 1,
            Screen::Browse => 2,
            Screen::Radio => 3,
            Screen::RecentlyAdded => 10,
            Screen::Artists => 11,
            Screen::Albums => 12,
            Screen::Songs => 13,
            Screen::Favourites => 14,
            Screen::History => 15,
            _ => 16,
        },
        _ => 16,
    };
    // Each run of pages between two section names keeps to itself.
    for group in entries.split_mut(|entry| matches!(entry, Entry::Header(..))) {
        group.sort_by_key(rank);
    }
    let mut pins = pins(app).peekable();
    let library = entries
        .iter()
        .position(|entry| matches!(entry, Entry::Header(SidebarSection::Library, _)));
    if let Some(library) = library.filter(|_| pins.peek().is_some()) {
        let shown = !app.pins_closed;
        let group = std::iter::once(Entry::Pins(shown)).chain(pins.take_while(|_| shown));
        entries.splice(library + 1..library + 1, group);
    }
}

fn pins(app: &App) -> impl Iterator<Item = Entry<'_>> {
    app.pinned().map(|playlist| {
        let screen = Screen::Playlist(playlist.id.0.clone());
        Entry::item(Icon::Pin, &playlist.name, screen)
            .cover(app.listed_playlist_art(playlist))
            .inside(1)
    })
}

/// Playlists have one mark instead of their covers, except the pinned ones.
pub(super) fn plain_playlists(entries: &mut [Entry<'_>]) {
    for entry in entries {
        if let Entry::Item {
            icon,
            screen: Screen::Playlist(_),
            artwork,
            ..
        } = entry
        {
            if *icon != Icon::Pin {
                *icon = Icon::MusicLibrary;
                *artwork = None;
            }
        }
    }
}

/// The name of a section, with its arrow only when `open` is given.
pub(super) fn header(ui: &mut Ui, row: Rect, title: &str, ink: Color, open: Option<f32>) {
    let style = TextStyle::new(11.0).weight(Weight::Semibold);
    let name = ui.layout_text(title, &style.truncate(row.width() - 34.0));
    let middle = row.min.y + 22.0;
    let at = vec2(row.min.x + 7.0, middle - name.size.y * 0.5);
    ui.painter().text(at, &name, ink);
    if let Some(fraction) = open {
        disclosure(ui, vec2(row.max.x - 14.0, middle), fraction, ink);
    }
}

/// The words of a row that starts at `left`, up to `end`.
pub(super) fn name(
    ui: &mut Ui,
    row: Rect,
    left: f32,
    title: &str,
    end: f32,
    selected: bool,
    ink: Color,
) {
    let weight = if selected {
        Weight::Semibold
    } else {
        Weight::Regular
    };
    let x = left + WORDS;
    let style = TextStyle::new(13.0).weight(weight).truncate(end - x);
    let name = ui.layout_text(title, &style);
    ui.painter()
        .text(vec2(x, row.center().y - name.size.y * 0.5), &name, ink);
}

impl GlassApp {
    /// The row that shows or hides what is pinned.
    pub(super) fn pins_row(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        open: bool,
        (label, secondary, selection): (Color, Color, Color),
    ) {
        let id = ui.make_id("sidebar-pins");
        let response = ui.interact(id, row, Sense::Press);
        ui.ctx.focusable(id);
        ui.ctx.access_label(id, tr("Pins"));
        if response.hovered {
            ui.painter()
                .fill(row, Corner::Radius(8.0), selection.fade(0.45));
        }
        let middle = row.center().y;
        let mark = vec2(row.min.x + 8.0, middle);
        disclosure(ui, mark, f32::from(open), secondary);
        let center = vec2(row.min.x + ICON, middle);
        crate::glass::sidebar_icons::draw(ui, center, Icon::Pin, blue());
        let end = row.max.x - 4.0;
        name(ui, row, row.min.x, tr("Pins"), end, false, label);
        ui.focus_ring(id, row, Corner::Radius(8.0));
        if response.clicked {
            self.send(Message::TogglePins);
        }
    }

    pub(super) fn draw_golden_sidebar(&mut self, ctx: &mut Context, app: &App, height: f32) {
        let width = sidebar_width();
        let (background, separator) = if app.dark {
            (colors::SIDEBAR_DARK, colors::SEPARATOR_DARK)
        } else {
            (colors::SIDEBAR, colors::SEPARATOR)
        };
        let separator = crate::song_tone::surface(separator);
        {
            let mut painter = ctx.background();
            painter.fill(
                rect(0.0, 0.0, width, height),
                Corner::Radius(0.0),
                crate::song_tone::surface(background)
                    .fade(1.0 - 0.45 * crate::song_tone::strength()),
            );
            painter.fill(
                rect(width, 0.0, 1.0, height),
                Corner::Radius(0.0),
                separator,
            );
        }
        let entries = super::entries(ctx, app, &self.open_folders);
        let entries = super::without_hidden(entries, &app.services.config.lock().ui.hidden_sidebar);
        // The native drag strip keeps its height even when the app scales down.
        let top = TOP.max(TITLE_BAR / ctx.zoom);
        let list = rect(0.0, top, width, (height - top - FOOTER).max(ROW));
        super::region(ctx, "sidebar-list", list, |ui| {
            ui.spacing = 0.0;
            ScrollArea::new()
                .id("sidebar-scroll")
                .show(ui, |ui| self.draw_entries(ui, app, &entries));
        });
        let footer = rect(0.0, height - FOOTER, width, FOOTER);
        super::region(ctx, "sidebar-footer", footer, |ui| {
            let line = rect(0.0, footer.min.y, width, 1.0);
            ui.painter().fill(line, Corner::Radius(0.0), separator);
            self.draw_account_and_settings(ui, app, footer);
        });
    }

    /// The listener at the bottom of the sidebar, and a gear for the settings.
    fn draw_account_and_settings(&mut self, ui: &mut Ui, app: &App, footer: Rect) {
        const PHOTO: f32 = 28.0;
        let label = crate::song_tone::text(inks(app.dark).0);
        let middle = footer.center().y;
        let row = rect(INSET, middle - 20.0, footer.width() - INSET * 2.0, 40.0);
        let gear = rect(row.max.x - 36.0, row.min.y, 36.0, row.height());
        let account = rect(row.min.x, row.min.y, gear.min.x - row.min.x, row.height());
        for (area, name, screen) in [
            (account, tr("Account"), Screen::Account),
            (gear, tr("Settings"), Screen::Settings),
        ] {
            let id = ui.make_id(("sidebar-footer", name));
            let response = ui.interact(id, area, Sense::Press);
            ui.ctx.focusable(id);
            ui.ctx.access_label(id, name);
            if response.hovered || app.screen == screen {
                let wash = label.alpha(if app.screen == screen { 0.12 } else { 0.06 });
                ui.painter().fill(area, Corner::Radius(8.0), wash);
            }
            ui.focus_ring(id, area, Corner::Radius(8.0));
            if response.clicked && screen != app.screen {
                self.send(Message::Navigate(screen));
            }
        }
        let faint = label.alpha(0.6);
        ui.painter().icon(gear.center(), 17.0, Icon::Gear, faint);
        let photo = Rect::from_center_size(vec2(32.0, middle), Vec2::splat(PHOTO));
        let avatar = app.avatar();
        match self.artwork(avatar) {
            Some(image) => widgets::cover(ui, photo, Some(image), PHOTO * 0.5, app.dark),
            None => {
                ui.painter().fill(photo, Corner::Capsule, label.alpha(0.1));
                ui.painter().icon(photo.center(), 17.0, Icon::User, faint);
            }
        }
        let name = app
            .profile
            .as_ref()
            .and_then(|profile| profile.name.as_deref())
            .unwrap_or(tr("Account"));
        let style = TextStyle::new(13.0).weight(Weight::Medium);
        let name = ui.layout_text(name, &style.truncate(account.max.x - 53.0));
        let at = vec2(53.0, middle - name.size.y * 0.5);
        ui.painter().text(at, &name, label);
    }
}
