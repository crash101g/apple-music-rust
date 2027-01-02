//! A second scroll area, independent of navigation and playlist drags.
use super::{page_key, App, GlassApp, Message, TrackDrag, ROW};
use crate::{chrome::TITLE_BAR, lang::tr, theme::colors};
use rust_glass::prelude::*;
use rust_glass::widgets::{
    scroll::{scroll_offset, set_scroll_offset},
    segmented::Segmented,
};

const SCROLL: &str = "side-queue-rows";
const HISTORY: &str = "side-history-rows";

const MAX_WIDTH: f32 = 360.0;
// Leave 620 points for the bar, including its two 10-point insets.
fn min_page() -> f32 {
    crate::theme::sidebar_width() + 28.0 + crate::theme::spacing::XL + 620.0
}
const MIN_PANE: f32 = 292.0;
// Critical damping keeps the boundary on its side of each layout threshold.
const SETTLE: Tuning = Tuning::new(0.148, 1.0);

#[derive(Default)]
pub(in crate::glass) struct Sidebar {
    available: bool,
    open: bool,
    tab: usize,
    drag: Option<TrackDrag>,
    rows: Vec<(usize, Rect)>,
    reveal: Spring,
    page: Spring,
    narrow_grid: bool,
    trigger: Option<Id>,
    repeat_press: Option<Vec2>,
    following_press: bool,
    focus_tabs: bool,
}

pub(in crate::glass) struct Layout {
    pub reserved: f32,
    pub pane: f32,
    pub grid: f32,
    pub page_offset: f32,
    pub opacity: f32,
}

impl Sidebar {
    /// Lay out the pane at its final width, then reveal it from the right.
    /// Only the visible part is reserved by the page and the player.
    pub(in crate::glass) fn layout(
        &mut self,
        ctx: &mut Context,
        enabled: bool,
        full_page: bool,
        covered: bool,
    ) -> Layout {
        let width = ctx.screen.width();
        let scale = ctx.pixels_per_point.max(0.5);
        let snap = |v: f32| (v * scale).round() / scale;
        let room = width >= min_page() + MIN_PANE && ctx.screen.height() >= 320.0;
        let pane = (width - min_page()).clamp(0.0, MAX_WIDTH);
        self.available = enabled && room && !full_page;
        if !enabled || full_page {
            self.open = false;
        }
        if covered || !self.visible() {
            self.drag = None;
            self.focus_tabs = false;
        }
        let target = if self.visible() { 1.0 } else { 0.0 };
        let queue = if full_page { 1.0 } else { 0.0 };
        let still = ctx.theme.reduce_motion || covered || ctx.is_hidden();
        // A quick second click can land where the Queue button was before
        // the bar moved. Capture only the host's matching double press
        // during the slide so a song underneath doesn't receive it.
        if ctx.input.pressed {
            self.following_press = self.available && !still && self.reveal.value != target;
            if let (Some(id), Some(last)) = (self.trigger, self.repeat_press.take()) {
                if self.following_press
                    && ctx.input.double_clicked
                    && !ctx.input.touch
                    && !ctx.popup_shown()
                    && (last - ctx.input.press_origin).length() < 5.0
                {
                    ctx.grab(id);
                }
            }
        }
        if still || !room || full_page {
            self.reveal = Spring::new(target);
        } else if self
            .reveal
            .step_within(target, SETTLE, ctx.dt, 0.45 / (scale * pane))
        {
            ctx.request_repaint();
        }
        // In the macOS 27 look the page turn moves the page of the queue.
        if still || crate::theme::golden() {
            self.page = Spring::new(queue);
        } else if self.page.step(queue, SETTLE, ctx.dt) {
            ctx.request_repaint();
        }
        let amount = self.reveal.value.clamp(0.0, 1.0);
        let reserved = snap(pane * amount).clamp(0.0, pane);
        // A fast reversal near the middle must not alternate column counts.
        if amount > 0.6 {
            self.narrow_grid = true;
        } else if amount < 0.4 {
            self.narrow_grid = false;
        }
        if !self.open && reserved == 0.0 {
            self.tab = 0;
        }
        let travel = (queue - self.page.value).clamp(-1.0, 1.0);
        Layout {
            reserved,
            pane,
            grid: if self.narrow_grid { pane } else { 0.0 },
            page_offset: snap(18.0 * travel),
            opacity: 1.0 - 0.24 * travel.abs(),
        }
    }

    pub(in crate::glass) fn visible(&self) -> bool {
        self.available && self.open
    }

    pub(in crate::glass) fn carrying(&self) -> bool {
        self.drag.is_some()
    }

    pub(in crate::glass) fn button_clicked(&mut self, ctx: &Context, button: &Response) -> bool {
        let stayed = button.released
            && button
                .pointer
                .is_some_and(|point| (point - ctx.input.press_origin).length() < 5.0);
        if !button.clicked() && !(self.following_press && stayed) {
            return false;
        }
        self.trigger = Some(button.id);
        self.repeat_press = stayed.then_some(ctx.input.press_origin);
        self.focus_tabs = ctx.shows_focus(button.id) && self.available && !self.open;
        true
    }

    pub(super) fn toggle(&mut self) -> bool {
        self.open = self.available && !self.open;
        self.available
    }

    fn close(&mut self, ctx: &mut Context) {
        self.open = false;
        self.drag = None;
        if let Some(id) = self.trigger {
            ctx.move_focus_to(id);
        }
        ctx.request_repaint();
    }
}

fn header(ui: &mut Ui, tab: &mut usize, focus: bool) -> bool {
    let width = ui.available_width();
    let top = ui.allocate(vec2(width, 34.0));
    let tabs = rect(top.min.x, top.min.y, width - 40.0, 34.0);
    ui.in_rect("queue-tabs", tabs, |ui| {
        let tabs =
            ui.add(Segmented::new(tab, &[tr("Playing Next"), tr("History")]).width(tabs.width()));
        if focus {
            ui.ctx.move_focus_to(tabs.id);
        }
        if ui.ctx.shows_focus(tabs.id) {
            ui.ctx.input.take_key(rust_glass::input::Key::Space);
        }
        ui.focus_ring(tabs.id, tabs.rect, Corner::Capsule);
    });
    let close = rect(top.max.x - 34.0, top.min.y, 34.0, 34.0);
    let id = ui.make_id("close-queue");
    let response = ui.interact(id, close, Sense::Click);
    ui.focusable(id);
    if ui.ctx.shows_focus(id) {
        ui.ctx.input.take_key(rust_glass::input::Key::Space);
    }
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, close) {
        node.label(tr("Close Queue"));
    }
    let ink = ui.surface.text_color();
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        ui.painter().fill(close, Corner::Capsule, ink.alpha(0.08));
        tooltip(ui.ctx, id, close, tr("Close Queue"));
    }
    ui.painter().icon(close.center(), 14.0, Icon::Close, ink);
    ui.focus_ring(id, close, Corner::Capsule);
    response.clicked()
}

fn empty(ui: &mut Ui, text: &str) {
    let area = ui.available();
    let label = ui.layout_text(text, &TextStyle::new(14.0).wrap(area.width()));
    let ink = ui.surface.secondary_color();
    ui.painter().text_centered(area, &label, ink, 1.0);
    if let Some(node) = ui.access(
        ui.make_id("empty-list"),
        rust_glass::accessibility::Role::Label,
        area,
    ) {
        node.label(text);
    }
}

impl GlassApp {
    pub(in crate::glass) fn draw_queue_sidebar(
        &mut self,
        ctx: &mut Context,
        app: &App,
        layout: &Layout,
    ) {
        let height = ctx.screen.height();
        let left = ctx.screen.width() - layout.reserved;
        let (background, separator) = if app.dark {
            (colors::SIDEBAR_DARK, colors::SEPARATOR_DARK)
        } else {
            (colors::SIDEBAR, colors::SEPARATOR)
        };
        let area = rect(left, 0.0, layout.reserved, height);
        region(ctx, "queue-sidebar", area, |ui| {
            ui.clip = area.intersect(ui.ctx.screen);
            ui.painter()
                .fill(area, 0.0, crate::song_tone::surface(background));
            ui.painter().fill(
                rect(left, 0.0, 1.0, height),
                0.0,
                crate::song_tone::surface(separator),
            );
            let body = rect(
                left + 14.0,
                TITLE_BAR + 8.0,
                layout.pane - 28.0,
                height - TITLE_BAR - 16.0,
            );
            ui.enabled = self.queue_sidebar.visible();
            ui.in_rect("queue-content", body, |ui| {
                ui.spacing = 0.0;
                let focus = std::mem::take(&mut self.queue_sidebar.focus_tabs);
                if header(ui, &mut self.queue_sidebar.tab, focus) {
                    self.queue_sidebar.close(ui.ctx);
                    return;
                }
                ui.space(14.0);
                if self.queue_sidebar.tab == 1 {
                    self.queue_sidebar.drag = None;
                    self.side_history(ui, app);
                } else if app.upcoming().is_empty() && app.queue_history.is_empty() {
                    self.queue_sidebar.drag = None;
                    if app.now.is_some() {
                        self.queue_modes(ui, app);
                    } else {
                        self.saved_button(ui, app);
                    }
                    empty(ui, tr("No upcoming songs."));
                } else {
                    // The page under the player may also be a reorderable playlist.
                    std::mem::swap(&mut self.track_drag, &mut self.queue_sidebar.drag);
                    std::mem::swap(&mut self.drag_rows, &mut self.queue_sidebar.rows);
                    self.side_upcoming(ui, app);
                    std::mem::swap(&mut self.drag_rows, &mut self.queue_sidebar.rows);
                    std::mem::swap(&mut self.track_drag, &mut self.queue_sidebar.drag);
                }
            });
        });
    }

    fn side_upcoming(&mut self, ui: &mut Ui, app: &App) {
        let tracks = app.upcoming();
        self.queue_modes(ui, app);
        ui.space(14.0);
        let line = ui.allocate(vec2(ui.available_width(), 28.0));
        let buttons = self.queue_actions(ui, app, line);
        let ink = ui.surface.secondary_color();
        let count = super::super::playlists::track_count(tracks.len());
        let style = TextStyle::new(13.5)
            .weight(Weight::Semibold)
            .truncate((line.width() - buttons).max(0.0));
        let count = ui.layout_text(&count, &style);
        ui.painter().text(line.min + vec2(0.0, 3.0), &count, ink);
        if tracks.is_empty() {
            self.track_drag = None;
            empty(ui, tr("No upcoming songs."));
            return;
        }
        ui.space(6.0);
        self.drag_rows.clear();
        if let Some(drag) = &mut self.track_drag {
            if drag.playlist != page_key(app, drag.from) || drag.from >= tracks.len() {
                self.track_drag = None;
            } else if let Some(pointer) = ui.ctx.input.pointer {
                let delta = drag.auto_scroll(ui.available(), pointer.y, ui.ctx.dt);
                if delta != 0.0 {
                    let at = scroll_offset(ui, SCROLL);
                    set_scroll_offset(ui, SCROLL, vec2(at.x, (at.y + delta).max(0.0)));
                    ui.ctx.request_repaint();
                }
            }
        }
        let scroll = ScrollArea::new().id(SCROLL).insets(0.0, 12.0);
        scroll.show_rows(ui, ROW, tracks.len(), |ui, range| {
            self.queue_rows(ui, app, range.start, &tracks[range]);
            self.drop_queued(ui, app);
        });
    }

    fn side_history(&mut self, ui: &mut Ui, app: &App) {
        if app.played.is_empty() {
            if app.history_mode == crate::HistoryMode::Off {
                empty(ui, &format!("{} · {}", tr("Listening History"), tr("Off")));
            } else {
                empty(ui, tr("You Haven’t Listened to Anything Yet"));
            }
            return;
        }
        if app.history_mode == crate::HistoryMode::Off {
            ui.label(&format!("{} · {}", tr("Listening History"), tr("Off")));
            ui.space(8.0);
        }
        ScrollArea::new().id(HISTORY).insets(0.0, 12.0).show_rows(
            ui,
            54.0,
            app.played.len(),
            |ui, range| {
                for track in &app.played[range] {
                    let row = self.song_line(ui, track, |ui, area| {
                        if track.duration_ms.is_some() {
                            let time = am_platform::format_duration(track.duration_ms);
                            let soft = ui.surface.secondary_color();
                            let layout = ui.layout_text(&time, &TextStyle::new(13.0));
                            ui.painter().text(
                                vec2(
                                    area.max.x - layout.size.x,
                                    area.center().y - layout.size.y * 0.5,
                                ),
                                &layout,
                                soft,
                            );
                        }
                    });
                    if let Some(node) =
                        ui.access(row.id, rust_glass::accessibility::Role::Button, row.rect)
                    {
                        node.label(&track.title).value(&track.artist);
                        node.disabled |= track.info.unavailable;
                    }
                    if ui.ctx.shows_focus(row.id) {
                        ui.ctx.input.take_key(rust_glass::input::Key::Space);
                    }
                    self.request_visible_artwork(
                        row.rect.intersects(&ui.clip),
                        track.artwork.as_ref(),
                    );
                    if !track.info.unavailable
                        && super::super::song_click::play(ui, app, &row, track, false)
                    {
                        self.send(Message::PlayTrack(Box::new(track.clone())));
                    }
                    self.track_menu(ui, &row, track, app);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Metrics;
    use rust_glass::input::{Event, Key};

    fn step(ctx: &mut Context, panel: &mut Sidebar, width: f32, queue: bool) -> Layout {
        ctx.begin_frame(vec2(width, 720.0), 1.0, ctx.time + 1.0 / 60.0, &[]);
        let layout = panel.layout(ctx, true, queue, false);
        ctx.end_frame();
        layout
    }

    #[test]
    fn opt_in_leaves_the_page_and_desktop_player_room() {
        let mut ctx = Context::new();
        ctx.theme.reduce_motion = true;
        let mut panel = Sidebar::default();
        ctx.begin_frame(vec2(1920., 720.), 1., 0., &[]);
        assert_eq!(panel.layout(&mut ctx, false, false, false).reserved, 0.);
        assert!(!panel.toggle());
        ctx.end_frame();
        assert_eq!(step(&mut ctx, &mut panel, 1280., false).reserved, 0.);
        assert!(panel.toggle());
        for (w, side) in [(1200., 292.), (1240., 332.), (1280., 360.), (5120., 360.)] {
            assert_eq!(step(&mut ctx, &mut panel, w, false).reserved, side);
            let m = Metrics::new(w - side, 720.);
            assert!(m.sidebar && m.player_width >= 620. && m.player_x + m.player_width < w - side);
        }
        assert_eq!(step(&mut ctx, &mut panel, 390., false).reserved, 0.);
        assert!(!panel.visible());
        assert_eq!(step(&mut ctx, &mut panel, 1440., false).reserved, 360.);
        assert!(panel.toggle());
        assert_eq!(step(&mut ctx, &mut panel, 1440., false).reserved, 0.);
        assert!(panel.toggle());
        assert_eq!(step(&mut ctx, &mut panel, 1440., true).reserved, 0.);
        assert_eq!(step(&mut ctx, &mut panel, 1440., false).reserved, 0.);
    }

    #[test]
    fn opening_can_reverse_and_stops_requesting_frames() {
        let mut ctx = Context::new();
        let mut panel = Sidebar::default();
        let frame =
            |ctx: &mut Context, panel: &mut Sidebar| step(ctx, panel, 1440., false).reserved;
        assert_eq!(frame(&mut ctx, &mut panel), 0.);
        assert!(panel.toggle());
        let first = frame(&mut ctx, &mut panel);
        let second = frame(&mut ctx, &mut panel);
        assert!(first > 0. && second > first && second < 360.);
        assert!(panel.toggle());
        let reversed = frame(&mut ctx, &mut panel);
        assert!(reversed > 0. && reversed < 360.);
        assert!(frame(&mut ctx, &mut panel) < reversed);
        for open in [true, false] {
            assert!(panel.toggle());
            let mut last = frame(&mut ctx, &mut panel);
            for _ in 0..20 {
                let value = frame(&mut ctx, &mut panel);
                assert!(if open { value >= last } else { value <= last });
                last = value;
            }
            assert_eq!(last, if open { 360. } else { 0. });
            assert!(!ctx.wants_repaint());
        }
        let page = step(&mut ctx, &mut panel, 390., true);
        assert!(page.page_offset > 0. && page.opacity < 1.);
        crate::theme::set_interface(am_config::InterfaceStyle::Golden);
        let page = step(&mut ctx, &mut panel, 390., true);
        assert_eq!((page.page_offset, page.opacity), (0., 1.));
        crate::theme::set_interface(am_config::InterfaceStyle::Classic);
        ctx.theme.reduce_motion = true;
        assert_eq!(step(&mut ctx, &mut panel, 390., false).page_offset, 0.);
    }

    #[test]
    fn tabs_follow_keyboard_focus_and_report_the_selection() {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let mut tab = 0;
        let mut draw = |ctx: &mut Context, events: &[Event], focus| {
            ctx.begin_frame(vec2(300., 600.), 1.25, ctx.time + 0.02, events);
            let area = ctx.screen;
            region(ctx, "tabs", area, |ui| header(ui, &mut tab, focus));
            ctx.end_frame();
        };
        draw(&mut ctx, &[], true);
        for (key, name) in [(Key::Right, tr("History")), (Key::Left, tr("Playing Next"))] {
            draw(&mut ctx, &[Event::Key(key)], false);
            assert!(ctx
                .access_nodes()
                .iter()
                .any(|n| n.label == name && n.selected == Some(true)));
        }
    }

    #[test]
    fn dragging_across_pages_matches_the_full_queue() {
        let all: Vec<_> = (0..1852)
            .map(|i| (i, rect(0., i as f32 * ROW, 270., ROW)))
            .collect();
        for first in [0, 19, 900, 1838] {
            let visible = &all[first..first + 14];
            for from in [0, first, first + 4, first + 13, 1851] {
                for target in [first, first + 5, first + 13] {
                    let pointer = all[target].1.center();
                    assert_eq!(
                        super::super::queue_insertion(visible, from, pointer, all.len()),
                        super::super::insertion(&all, from, pointer, all.len())
                    );
                }
            }
        }
    }
}
