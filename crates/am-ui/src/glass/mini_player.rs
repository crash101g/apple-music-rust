//! The floating Mini Player window: a card that looks like the Now Playing screen
//! of the iPhone, or a thin strip. This file keeps its state and its window; `card`
//! draws it and `parts` holds its colours and controls.
//!
//! The window only changes size when it opens, closes or passes between the card
//! and the strip. Lyrics, queue and settings open inside the card: resizing the
//! window for them could leave its picture frozen for good (#344).

use std::time::{Duration, Instant};

use am_config::{MiniLayout, MiniLyricsStyle, MiniPlayerConfig};
use rust_glass::prelude::*;
use rust_glass::Painter;

use super::{player, GlassApp};
use crate::chrome;
use crate::lang::tr;
use crate::preferences::Page;
use crate::theme;
use crate::{App, Message, Screen};

mod card;
mod parts;

/// Where this mini player is offered. macOS keeps its own one (see `mini`),
/// and the phones have none.
pub(super) const OFFERED: bool = cfg!(any(windows, target_os = "linux"));

/// The proportions of the iPhone's player, without its status bar.
const BASE_SIZE: Vec2 = vec2(332.0, 650.0);
/// Every size saved by an older version is at least this large.
const BASE_MIN: Vec2 = vec2(280.0, 408.0);
/// Larger ones are not of a card that somebody resized.
const BASE_MAX: Vec2 = vec2(560.0, 920.0);
const STRIP_SIZE: Vec2 = vec2(368.0, 76.0);
const STRIP_MIN: Vec2 = vec2(292.0, 68.0);
const GEOMETRY_DEBOUNCE: Duration = Duration::from_millis(400);

/// What fills the card in place of the large cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Lyrics,
    Queue,
    Settings,
}

/// What a control asks for and only the whole window can do, once all is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    Exit,
    Close,
    Lyrics,
    Settings,
}

/// The colours of the card.
struct Look {
    top: Color,
    middle: Color,
    bottom: Color,
    /// A light shade of the cover, for what is less important than the title.
    tint: Color,
}

#[derive(Debug)]
pub(super) struct MiniPlayer {
    pub(super) open: bool,
    /// Persisted preferences from `config.ui.mini_player`.
    pub(super) config: MiniPlayerConfig,
    /// The panel chosen in this session: looking at one never changes Settings.
    pub(super) panel: Option<Panel>,
    // Keep the listener's choice through an instrumental or a pending lookup.
    lyrics_ready: bool,
    /// Click-through lock mode (`WS_EX_TRANSPARENT`); unlocked with `Ctrl+Shift+L`.
    pub(super) click_through: bool,
    /// Last volume before muting with the small speaker.
    unmuted_volume: f32,
    applied_size: Option<Vec2>,
    applied_mode: Option<(bool, bool)>,
    applied_opacity: Option<u8>,
    applied_click_through: bool,
    last_app_config: Option<MiniPlayerConfig>,
    last_pos: Option<(i32, i32)>,
    /// A size given by hand that is not saved yet.
    resized: Option<Vec2>,
    /// When the window was last moved or resized, until that is saved.
    moved: Option<Instant>,
    active_layout: MiniLayout,
    /// Asked for from a menu of a song; opened by the next frame.
    requested: bool,
    /// The page below: going to another one brings the whole window back.
    behind: Option<Screen>,
    wish: Option<Wish>,
    /// The button with the three dots: its menu also holds what the card doesn't
    /// show.
    pub(super) more: Option<Id>,
}

impl Default for MiniPlayer {
    fn default() -> Self {
        let cfg = MiniPlayerConfig::default();
        Self {
            open: false,
            config: cfg,
            panel: None,
            lyrics_ready: false,
            click_through: false,
            unmuted_volume: 0.8,
            applied_size: None,
            applied_mode: None,
            applied_opacity: None,
            applied_click_through: false,
            last_app_config: None,
            last_pos: None,
            resized: None,
            moved: None,
            active_layout: cfg.layout,
            requested: false,
            behind: None,
            wish: None,
            more: None,
        }
    }
}

fn first_panel(cfg: &MiniPlayerConfig) -> Option<Panel> {
    if cfg.show_lyrics {
        Some(Panel::Lyrics)
    } else {
        cfg.show_queue.then_some(Panel::Queue)
    }
}

impl MiniPlayer {
    /// Syncs external changes made in Settings → Mini Player without reverting
    /// in-flight edits made inside the Mini Player before the async backend message
    /// updates `app.config().ui.mini_player`.
    pub(super) fn sync_config(&mut self, app_cfg: MiniPlayerConfig) {
        if self.last_app_config == Some(app_cfg) {
            return;
        }
        let prev = self.last_app_config.replace(app_cfg);
        // Ignore the echo of our own just-sent `SetMiniPlayer` message.
        if app_cfg == self.config {
            return;
        }
        if prev.is_some_and(|prev| first_panel(&prev) != first_panel(&app_cfg)) && self.open {
            self.panel = first_panel(&app_cfg);
        }
        self.config = app_cfg;
    }

    pub(super) fn menu_item(&mut self, ui: &mut Ui, menu: Id) {
        let item = MenuItem::new(tr("Switch to Mini Player")).icon(Icon::Window);
        if ui.add(item).clicked() {
            self.requested = true;
            ui.ctx.set_popup(menu, false);
        }
    }

    pub(super) fn to_config(&self) -> MiniPlayerConfig {
        self.config
    }
    fn read_lyrics(&mut self, app: &App) {
        // User-supplied lines also count, including on a local file.
        self.lyrics_ready = app.now.is_some() && !app.lyrics().is_empty();
    }

    /// The panel on screen. That of the lyrics waits for some to arrive, and with
    /// a single line of them the cover keeps its place.
    fn shown_panel(&self) -> Option<Panel> {
        self.panel.filter(|panel| {
            *panel != Panel::Lyrics
                || (self.lyrics_ready && self.config.lyrics_style == MiniLyricsStyle::Full)
        })
    }

    fn single_line(&self) -> bool {
        self.panel == Some(Panel::Lyrics)
            && self.lyrics_ready
            && self.config.lyrics_style == MiniLyricsStyle::Single
    }

    fn flip(&mut self, panel: Panel) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
    }

    fn target_size(&self, max_height: Option<f32>) -> (Vec2, Vec2) {
        let (mut size, mut min) = target_size(&self.config);
        if let Some(max_h) = max_height {
            let cap = max_h.max(BASE_MIN.y);
            size.y = size.y.min(cap);
            min.y = min.y.min(cap);
        }
        (size, min)
    }

    pub(super) fn enter(
        &mut self,
        ctx: &mut Context,
        cfg: MiniPlayerConfig,
        window: Option<chrome::WindowHandle>,
    ) {
        if self.open {
            return;
        }
        *self = Self {
            open: true,
            config: cfg,
            panel: first_panel(&cfg),
            lyrics_ready: self.lyrics_ready,
            unmuted_volume: self.unmuted_volume,
            last_app_config: Some(cfg),
            last_pos: cfg.saved_x.zip(cfg.saved_y),
            active_layout: cfg.layout,
            ..Self::default()
        };
        let (size, min) = self.target_size(room(window));
        ctx.enter_mini_window(size, min);
        #[cfg(not(windows))]
        ctx.set_always_on_top(cfg.always_on_top);
        self.applied_size = Some(size);
        self.applied_mode = Some((cfg.always_on_top, cfg.stay_on_desktop));
        self.applied_opacity = Some(alpha(&cfg));

        if let Some(handle) = window {
            handle.set_mini_mode(true, cfg.always_on_top, cfg.stay_on_desktop);
            handle.set_mini_opacity(cfg.window_opacity);
            handle.set_click_through(false);
            if let (Some(x), Some(y)) = (cfg.saved_x, cfg.saved_y) {
                handle.set_outer_position_clamped(x, y, size.x, size.y);
            }
        }
        keep_whole_client_area();
    }

    pub(super) fn exit(
        &mut self,
        ctx: &mut Context,
        window: Option<chrome::WindowHandle>,
    ) -> Option<MiniPlayerConfig> {
        if !self.open {
            return None;
        }
        let before = self.config;
        self.follow_size(ctx.screen.size());
        self.keep_size();
        if let Some(handle) = window {
            if let Some((x, y)) = handle.outer_position() {
                self.config.saved_x = Some(x);
                self.config.saved_y = Some(y);
            }
            handle.set_click_through(false);
            handle.set_mini_opacity(1.0);
            handle.set_mini_mode(false, false, false);
        }
        *self = Self {
            config: self.config,
            last_app_config: self.last_app_config,
            unmuted_volume: self.unmuted_volume,
            lyrics_ready: self.lyrics_ready,
            ..Self::default()
        };
        #[cfg(not(windows))]
        ctx.set_always_on_top(false);
        ctx.exit_mini_window();
        (self.config != before).then_some(self.config)
    }

    pub(super) fn toggle(
        &mut self,
        ctx: &mut Context,
        cfg: MiniPlayerConfig,
        window: Option<chrome::WindowHandle>,
    ) -> Option<MiniPlayerConfig> {
        if self.open {
            self.exit(ctx, window)
        } else {
            self.enter(ctx, cfg, window);
            None
        }
    }

    pub(super) fn unlock_click_through(&mut self, window: Option<chrome::WindowHandle>) {
        if !self.click_through {
            return;
        }
        self.click_through = false;
        self.applied_click_through = false;
        if let Some(handle) = window {
            handle.set_click_through(false);
        }
    }
    /// Notes a size that the user gave the card. The window takes a moment to
    /// become small, and until then still has the one of the whole window.
    fn follow_size(&mut self, size: Vec2) {
        let ours = self
            .applied_size
            .is_none_or(|own| (own - size).length() < 1.5);
        let card = self.active_layout == MiniLayout::Card && self.config.layout == MiniLayout::Card;
        let fits = size.x >= BASE_MIN.x - 1.0
            && size.y >= BASE_MIN.y - 1.0
            && size.x <= BASE_MAX.x + 1.0
            && size.y <= BASE_MAX.y + 1.0;
        if !card || ours || !fits {
            if ours {
                self.resized = None;
            }
            return;
        }
        let size = vec2(size.x.round(), size.y.round());
        if self.resized != Some(size) {
            self.resized = Some(size);
            self.moved = Some(Instant::now());
        }
    }

    fn keep_size(&mut self) {
        if let Some(size) = self.resized.take() {
            // The window has it already: it must not be asked for again.
            self.applied_size = Some(size);
            self.config.saved_width = Some(size.x);
            self.config.saved_height = Some(size.y);
        }
    }

    fn sync_window(&mut self, ctx: &mut Context, window: Option<chrome::WindowHandle>) {
        keep_whole_client_area();
        if self.active_layout != self.config.layout {
            // `resized` belongs to the card that is leaving.
            self.keep_size();
            self.active_layout = self.config.layout;
            let (size, min) = self.target_size(room(window));
            ctx.resize_mini_window(size, min);
            self.applied_size = Some(size);
            // Keep the bottom edge above the taskbar on a small screen.
            if let Some(handle) = window {
                if let Some((x, y)) = handle.outer_position() {
                    handle.set_outer_position_clamped(x, y, size.x, size.y);
                }
            }
        } else {
            self.follow_size(ctx.screen.size());
        }

        let mode = (self.config.always_on_top, self.config.stay_on_desktop);
        if self.applied_mode != Some(mode) {
            #[cfg(not(windows))]
            ctx.set_always_on_top(self.config.always_on_top);
            if let Some(handle) = window {
                handle.set_mini_mode(true, self.config.always_on_top, self.config.stay_on_desktop);
            }
            self.applied_mode = Some(mode);
        } else if let Some(handle) = window {
            handle.enforce_mini_topmost();
        }

        let alpha = alpha(&self.config);
        if self.applied_opacity != Some(alpha) {
            if let Some(handle) = window {
                handle.set_mini_opacity(self.config.window_opacity);
            }
            self.applied_opacity = Some(alpha);
        }

        if self.applied_click_through != self.click_through {
            if let Some(handle) = window {
                handle.set_click_through(self.click_through);
            }
            self.applied_click_through = self.click_through;
        }

        if let Some(pos) = window.and_then(|handle| handle.outer_position()) {
            if self.last_pos != Some(pos) {
                self.last_pos = Some(pos);
                self.moved = Some(Instant::now());
            }
        }
    }

    /// Saves where the window is and how large, a moment after it stopped moving.
    fn flush_geometry(&mut self, ctx: &mut Context) {
        let Some(since) = self.moved else { return };
        let left = GEOMETRY_DEBOUNCE.saturating_sub(since.elapsed());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        self.moved = None;
        self.keep_size();
        if let Some((x, y)) = self.last_pos {
            self.config.saved_x = Some(x);
            self.config.saved_y = Some(y);
        }
    }
}

/// The height the screen has for the window.
fn room(window: Option<chrome::WindowHandle>) -> Option<f32> {
    let height = window?.work_area_height_pts()?;
    Some((height - 16.0).max(BASE_MIN.y))
}

fn alpha(cfg: &MiniPlayerConfig) -> u8 {
    (cfg.window_opacity.clamp(0.60, 1.0) * 255.0).round() as u8
}

/// No part of the window is a title bar for the system: that would take the clicks
/// from what is drawn there, and a double click would fill the screen.
fn keep_whole_client_area() {
    chrome::set_title_bar_insets(10_000.0, 10_000.0);
}

fn target_size(cfg: &MiniPlayerConfig) -> (Vec2, Vec2) {
    if cfg.layout == MiniLayout::Strip {
        return (STRIP_SIZE, STRIP_MIN);
    }
    let size = vec2(
        cfg.saved_width
            .unwrap_or(BASE_SIZE.x)
            .clamp(BASE_MIN.x, BASE_MAX.x),
        cfg.saved_height
            .unwrap_or(BASE_SIZE.y)
            .clamp(BASE_MIN.y, BASE_MAX.y),
    );
    (size, BASE_MIN)
}

impl GlassApp {
    /// Player bar button that enters the floating Mini Player.
    pub(super) fn mini_player_button(&mut self, ui: &mut Ui, app: &App) {
        let label = tr("Mini Player");
        let (area, color, clicked) = player::bare_button(ui, label, true);
        draw_pip_icon(&mut ui.painter(), area.center(), color);
        if ui.ctx.input.pointer.is_some_and(|p| area.contains(p)) {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        if clicked {
            let cfg = app.config().ui.mini_player;
            if let Some(saved) = self.mini_player.toggle(ui.ctx, cfg, self.window) {
                self.send(Message::SetMiniPlayer(saved));
            }
        }
    }

    /// Processes system-wide `Ctrl+Shift+M` / `Ctrl+Shift+L` events received via Win32 `WM_HOTKEY`.
    pub(super) fn poll_global_hotkeys(&mut self, ctx: &mut Context, app: &App) {
        if chrome::take_hotkey_unlock_click() {
            self.mini_player.unlock_click_through(self.window);
            ctx.request_repaint();
        }
        if chrome::take_hotkey_toggle_mini() {
            self.mini_player.read_lyrics(app);
            let cfg = app.config().ui.mini_player;
            if let Some(saved) = self.mini_player.toggle(ctx, cfg, self.window) {
                self.send(Message::SetMiniPlayer(saved));
            }
            ctx.request_repaint();
        }
    }

    /// Draws the Mini Player when active. Returns `true` when it consumed the frame.
    pub(super) fn draw_mini_player(&mut self, ctx: &mut Context, app: &App) -> bool {
        self.mini_player.read_lyrics(app);
        if std::mem::take(&mut self.mini_player.requested) && !self.mini_player.open {
            let cfg = app.config().ui.mini_player;
            self.mini_player.enter(ctx, cfg, self.window);
        }
        if !self.mini_player.open {
            return false;
        }
        // A page asked for from here, a video or settings would open unseen.
        let behind = self.mini_player.behind.get_or_insert(app.screen.clone());
        if *behind != app.screen || app.video.open.is_some() {
            if let Some(saved) = self.mini_player.exit(ctx, self.window) {
                self.send(Message::SetMiniPlayer(saved));
            }
            ctx.request_repaint();
            return false;
        }
        // Keep preferences in sync with live edits made in Settings → Mini Player.
        let cfg = app.config().ui.mini_player;
        self.mini_player.sync_config(cfg);

        // Escape closes the open panel first, without closing the Mini Player.
        if self.mini_player.shown_panel().is_some()
            && !ctx.popup_shown()
            && ctx.input.take_key(rust_glass::input::Key::Escape)
        {
            self.mini_player.panel = None;
        }

        // As on the iPhone the card is dark whatever the theme, and so are the
        // menus that open over it.
        ctx.theme.dark = true;
        ctx.theme.regular = theme::button(true);
        ctx.theme.thick = theme::raised(true);
        ctx.theme.clear = theme::control(true);
        crate::song_tone::set_dark(true);

        let prev_cfg = self.mini_player.to_config();
        self.mini_player.sync_window(ctx, self.window);

        let full = rect(0.0, 0.0, ctx.screen.width(), ctx.screen.height());
        region(ctx, "mini-player-root", full, |ui| {
            ui.surface = Surface::Content { dark: true };
            let look = self.mini_look();
            parts::backdrop(ui, full, &look);
            if self.mini_player.active_layout == MiniLayout::Strip {
                self.mini_player_strip(ui, app, full, &look);
            } else {
                self.mini_player_card(ui, app, full, &look);
            }
            if self.mini_player.click_through {
                self.mini_lock_banner(ui, full);
            }
        });

        self.mini_player.flush_geometry(ctx);
        let new_cfg = self.mini_player.to_config();
        if new_cfg != prev_cfg {
            self.send(Message::SetMiniPlayer(new_cfg));
        }
        if let Some(wish) = self.mini_player.wish.take() {
            self.grant(ctx, app, wish);
        }
        true
    }

    fn grant(&mut self, ctx: &mut Context, app: &App, wish: Wish) {
        if wish == Wish::Close {
            ctx.close_window();
            return;
        }
        if let Some(saved) = self.mini_player.exit(ctx, self.window) {
            self.send(Message::SetMiniPlayer(saved));
        }
        match wish {
            Wish::Settings => self.send(Message::OpenSettings(Page::MiniPlayer, None)),
            Wish::Lyrics => {
                self.send(Message::Navigate(Screen::Lyrics));
                if let Some(track) = app.now.as_ref() {
                    self.send(Message::LoadLyrics(track.id.0.clone()));
                }
            }
            _ => {}
        }
    }
}

/// Picture-in-picture style rectangle glyph for the Mini Player button.
fn draw_pip_icon(painter: &mut Painter, center: Vec2, color: Color) {
    let outer = Rect::from_center_size(center, vec2(16.0, 12.0));
    painter.stroke(outer, Corner::Radius(2.5), 1.4, color);
    let inset = rect(outer.max.x - 7.5, outer.max.y - 6.0, 5.5, 4.0);
    painter.fill(inset, Corner::Radius(1.0), color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::preview_tests::{preview_app, services, track};
    use am_applemusic::lyrics::LyricLine;
    use rust_glass::accessibility::Action;
    use rust_glass::context::HostCommand;
    use rust_glass::input::Event;

    fn resizes(ctx: &mut Context) -> usize {
        let commands = std::mem::take(&mut ctx.host_commands);
        let resizes = commands.iter().filter(|command| {
            matches!(
                command,
                HostCommand::ResizeMini { .. }
                    | HostCommand::EnterMini { .. }
                    | HostCommand::ExitMini
            )
        });
        resizes.count()
    }

    fn line(text: &str, begin: f64) -> LyricLine {
        LyricLine {
            begin,
            end: Some(begin + 3.0),
            text: text.into(),
            ..Default::default()
        }
    }

    /// One frame of the Mini Player in a window of `size`, without a GPU.
    fn frame(app: &mut GlassApp, ctx: &mut Context, size: Vec2, events: &[Event]) {
        ctx.begin_frame(size, 1.25, ctx.time + 1.0 / 60.0, events);
        let shared = app.app.clone();
        assert!(app.draw_mini_player(ctx, &shared.lock()));
        ctx.end_frame();
    }

    fn click(app: &mut GlassApp, ctx: &mut Context, size: Vec2, label: &str) {
        let node = ctx.access_nodes().iter().find(|node| node.label == label);
        let id = node.unwrap_or_else(|| panic!("no {label}")).id;
        frame(app, ctx, size, &[Event::Access(id, Action::Click)]);
        for _ in 0..40 {
            frame(app, ctx, size, &[]);
        }
    }

    #[test]
    fn sizes_saved_by_older_versions_still_open() {
        let card = MiniPlayerConfig::default();
        assert_eq!(target_size(&card), (BASE_SIZE, BASE_MIN));
        let sized = |width, height| MiniPlayerConfig {
            saved_width: Some(width),
            saved_height: Some(height),
            ..card
        };
        // The smallest card of 0.3.0, one made larger, one with a drawer open.
        for (width, height) in [(304.0, 408.0), (420.0, 540.0), (332.0, 666.0)] {
            assert_eq!(target_size(&sized(width, height)).0, vec2(width, height));
        }
        assert_eq!(target_size(&sized(10.0, 10.0)).0, BASE_MIN);
        assert_eq!(target_size(&sized(4000.0, 3000.0)).0, BASE_MAX);
        let strip = MiniPlayerConfig {
            layout: MiniLayout::Strip,
            ..sized(420.0, 540.0)
        };
        assert_eq!(target_size(&strip), (STRIP_SIZE, STRIP_MIN));
        let mini = MiniPlayer {
            config: sized(332.0, 900.0),
            ..Default::default()
        };
        let (size, min) = mini.target_size(Some(700.0));
        assert_eq!(size.y, 700.0);
        assert!(min.y <= 700.0);
    }

    /// #344: the lyrics of a song that has none made the window larger, and its
    /// picture then stayed frozen.
    #[tokio::test]
    async fn no_panel_ever_resizes_the_window() {
        let services = services().await;
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.lyrics.clear();
            state.lyrics_missing = true;
        }
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        app.mini_player
            .enter(&mut ctx, MiniPlayerConfig::default(), None);
        assert_eq!(resizes(&mut ctx), 1);
        let size = BASE_SIZE;
        frame(&mut app, &mut ctx, size, &[]);

        let node = ctx
            .access_nodes()
            .iter()
            .find(|node| node.label == tr("No synced lyrics"));
        assert!(node.expect("the button of the lyrics").disabled);
        click(&mut app, &mut ctx, size, tr("No synced lyrics"));
        assert_eq!(app.mini_player.panel, None);

        // Asked for while they are on their way, they open when they arrive.
        app.app.lock().lyrics_missing = false;
        frame(&mut app, &mut ctx, size, &[]);
        click(&mut app, &mut ctx, size, tr("Lyrics"));
        assert_eq!(app.mini_player.shown_panel(), None);
        app.app.lock().lyrics = vec![line("One", 0.0), line("Two", 4.0)];
        frame(&mut app, &mut ctx, size, &[]);
        assert_eq!(app.mini_player.shown_panel(), Some(Panel::Lyrics));
        // The next song has none: the cover comes back, and so do they later.
        for lines in [vec![], vec![line("Three", 1.0)], vec![]] {
            let shown = (!lines.is_empty()).then_some(Panel::Lyrics);
            app.app.lock().lyrics_missing = lines.is_empty();
            app.app.lock().lyrics = lines;
            for _ in 0..7 {
                frame(&mut app, &mut ctx, size, &[]);
            }
            assert_eq!(app.mini_player.shown_panel(), shown);
        }
        for _ in 0..2 {
            click(&mut app, &mut ctx, size, tr("Queue"));
        }
        assert_eq!(app.mini_player.panel, None);
        app.mini_player.panel = Some(Panel::Settings);
        app.mini_player.config.lyrics_style = MiniLyricsStyle::Single;
        for _ in 0..30 {
            frame(&mut app, &mut ctx, size, &[]);
        }
        assert_eq!(resizes(&mut ctx), 0);

        // Only the strip has another window, asked for once on each way.
        click(&mut app, &mut ctx, size, tr("Compact Strip"));
        assert_eq!(resizes(&mut ctx), 1);
        for _ in 0..20 {
            frame(&mut app, &mut ctx, STRIP_SIZE, &[]);
        }
        click(&mut app, &mut ctx, STRIP_SIZE, tr("Card"));
        assert_eq!(resizes(&mut ctx), 1);
        assert_eq!(app.mini_player.applied_size, Some(BASE_SIZE));
        assert_eq!(app.mini_player.config.saved_height, None);
        services.engine.shutdown();
    }

    /// What the older card had in its drawers is still there, in the card, over its
    /// queue or in the menu with the three dots.
    #[tokio::test]
    async fn everything_the_mini_player_did_can_still_be_reached() {
        let services = services().await;
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.lyrics = vec![line("One", 0.0)];
            state.queue = (0..3).map(track).collect();
        }
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        app.mini_player
            .enter(&mut ctx, MiniPlayerConfig::default(), None);
        let size = BASE_SIZE;
        for _ in 0..3 {
            frame(&mut app, &mut ctx, size, &[]);
        }
        let has = |ctx: &Context, labels: &[&'static str]| {
            for label in labels {
                let mut nodes = ctx.access_nodes().iter();
                assert!(nodes.any(|node| node.label == tr(label)), "no {label}");
            }
        };
        has(
            &ctx,
            &[
                "Always on Top",
                "Compact Strip",
                "Exit Mini Player",
                "Close",
                "Add to Favourites",
                "More Options",
                "Position",
                "Previous",
                "Play",
                "Next",
                "Mute",
                "Volume",
                "Lyrics",
                "Audio Output",
                "Queue",
            ],
        );
        click(&mut app, &mut ctx, size, tr("Queue"));
        has(&ctx, &["Shuffle", "Don’t Repeat", "Sleep Timer"]);
        click(&mut app, &mut ctx, size, tr("Queue"));

        click(&mut app, &mut ctx, size, tr("More Options"));
        click(&mut app, &mut ctx, size, tr("Mini Player"));
        has(
            &ctx,
            &[
                "Always on Top",
                "Compact Strip",
                "Settings",
                "Exit Mini Player",
                "Sleep Timer",
            ],
        );
        if cfg!(windows) {
            has(&ctx, &["Click-Through Lock"]);
        }
        click(&mut app, &mut ctx, size, tr("Settings"));
        assert_eq!(app.mini_player.panel, Some(Panel::Settings));
        has(&ctx, &["Artwork Glow Backdrop"]);
        // Nothing moves while the song is paused: no frames are asked for (#364).
        app.mini_player.panel = None;
        app.app.lock().now.as_mut().unwrap().title = "A title far too long ".repeat(6);
        let mut moves = true;
        for _ in 0..200 {
            frame(&mut app, &mut ctx, size, &[]);
            moves = ctx.repaint_deadline().is_some();
        }
        assert!(!moves, "{:?}", ctx.repaint_deadline());
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn only_lyrics_for_the_current_song_open_the_panel() {
        let services = services().await;
        let (mut app, _) = App::new(services.clone());
        let mut local = track(0);
        local.id = am_core::Id::new("local:1");
        app.now = Some(local);
        let mut mini = MiniPlayer::default();
        let cfg = MiniPlayerConfig {
            show_lyrics: true,
            ..Default::default()
        };
        mini.read_lyrics(&app);
        mini.enter(&mut Context::new(), cfg, None);
        for (id, lines, visible) in [
            ("previous", vec![line("Line", 0.0)], false),
            ("local:1", vec![], false),
            ("local:1", vec![line("Line", 0.0)], true),
            ("previous", vec![], true),
        ] {
            drop(app.dispatch(Message::LyricsLoaded {
                id: id.into(),
                result: Ok(lines),
            }));
            mini.read_lyrics(&app);
            assert_eq!(mini.shown_panel().is_some(), visible);
            assert!(mini.to_config().show_lyrics);
        }
        services.engine.shutdown();
    }

    #[test]
    fn a_size_given_by_hand_is_kept_and_not_asked_for_again() {
        let mut mini = MiniPlayer::default();
        let mut ctx = Context::new();
        mini.enter(&mut ctx, MiniPlayerConfig::default(), None);
        ctx.host_commands.clear();
        let mut step = |mini: &mut MiniPlayer, size: Vec2| {
            ctx.begin_frame(size, 1.0, ctx.time + 0.02, &[]);
            mini.sync_window(&mut ctx, None);
            if let Some(since) = &mut mini.moved {
                *since -= GEOMETRY_DEBOUNCE;
            }
            mini.flush_geometry(&mut ctx);
            ctx.end_frame();
            resizes(&mut ctx)
        };
        // The window still has its old size for some frames.
        assert_eq!(step(&mut mini, vec2(1400.0, 900.0)), 0);
        assert_eq!(step(&mut mini, BASE_SIZE), 0);
        assert_eq!(mini.config.saved_width, None);
        assert_eq!(step(&mut mini, vec2(400.0, 700.0)), 0);
        assert_eq!(mini.config.saved_width, Some(400.0));
        assert_eq!(mini.config.saved_height, Some(700.0));
        assert_eq!(step(&mut mini, vec2(400.0, 700.0)), 0);
        mini.config.layout = MiniLayout::Strip;
        assert_eq!(step(&mut mini, vec2(400.0, 700.0)), 1);
        assert_eq!(step(&mut mini, STRIP_SIZE), 0);
        mini.config.layout = MiniLayout::Card;
        assert_eq!(step(&mut mini, STRIP_SIZE), 1);
        assert_eq!(mini.applied_size, Some(vec2(400.0, 700.0)));
    }

    #[test]
    fn settings_updates_reapply_after_first_open_without_mutating_defaults() {
        let mut mini = MiniPlayer::default();
        let mut ctx = Context::new();
        let cfg1 = MiniPlayerConfig::default();
        mini.enter(&mut ctx, cfg1, None);
        assert!(mini.open);
        assert_eq!(mini.panel, None);

        // Looking at a panel does not change what opens by default.
        mini.flip(Panel::Lyrics);
        assert!(!mini.to_config().show_lyrics);
        mini.exit(&mut ctx, None);
        assert!(!mini.open);

        // What is changed in Settings after closing counts the next time.
        let cfg2 = MiniPlayerConfig {
            always_on_top: false,
            show_lyrics: true,
            lyrics_style: MiniLyricsStyle::Single,
            window_opacity: 0.78,
            layout: MiniLayout::Strip,
            ..cfg1
        };
        mini.enter(&mut ctx, cfg2, None);
        assert_eq!(mini.config, cfg2);
        assert_eq!(mini.panel, Some(Panel::Lyrics));

        // An in-flight edit inside Mini Player must NOT be reverted by the stale
        // `app_cfg` before the async `SetMiniPlayer` message lands.
        mini.config.layout = MiniLayout::Card;
        mini.sync_config(cfg2);
        assert_eq!(mini.config.layout, MiniLayout::Card);
    }
}
