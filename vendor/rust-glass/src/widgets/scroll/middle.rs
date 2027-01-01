//! Middle-click to scroll, or hold the button while dragging vertically.
use super::{Color, Corner, Id, Motion, Rect, State, Ui, Vec2};
use crate::context::Order;
use crate::icon::Icon;
use crate::input::SLOP;

/// A different document can reuse the same area when navigating back.
pub(super) fn cancel(ui: &mut Ui, id: Id) {
    if ui.ctx.input.middle.is_some_and(|m| m.owner == Some(id)) {
        ui.ctx.input.middle = None;
    }
}

pub(super) fn scroll(ui: &mut Ui, area: Rect, state: &mut State, origin: Vec2, max: f32) {
    let dy = ui.ctx.input.pointer.unwrap_or(origin).y - origin.y;
    let speed = ((dy.abs() - SLOP).max(0.0) * 9.0).min(2200.0) * dy.signum();
    let axis = &mut state.axes[1];
    let old = axis.offset.value;
    let next = (old + speed * ui.ctx.dt).clamp(0.0, max);
    // Follow the pointer directly: no glide, overscroll or pull-to-refresh.
    axis.motion = Motion::Wheel;
    axis.target = next;
    axis.offset.set(next);
    if next != old {
        state.last_move = ui.ctx.time;
    }
    // A same-time relayout has dt == 0. Keep moving on the next real frame.
    if (next != old || ui.ctx.dt == 0.0)
        && ((speed > 0.0 && next < max) || (speed < 0.0 && next > 0.0))
    {
        ui.ctx.request_repaint();
    }

    // This layer draws only. It must not become the next hit target.
    let layer = ui.ctx.layer(Id::new("middle-scroll"), Order::Tooltip);
    let disc = Rect::from_center_size(origin, Vec2::splat(24.0)).clamp_inside(area);
    let (paper, ink) = if ui.surface.darkness() >= 0.5 {
        (Color::black(0.90), Color::WHITE)
    } else {
        (Color::white(0.96), Color::BLACK)
    };
    let mut painter = ui.ctx.painter(layer, area);
    painter.fill(disc, Corner::Capsule, paper);
    painter.stroke(disc, Corner::Capsule, 1.0, ink.alpha(0.24));
    painter.icon(disc.center(), 17.0, Icon::ChevronsUpDown, ink);
}

#[cfg(test)]
mod tests {
    use super::super::{ScrollArea, scroll_offset, set_scroll_offset};
    use crate::context::{Context, Id, Order};
    use crate::geometry::{Vec2, rect, vec2};
    use crate::input::{Event, Key, SideButton};
    use crate::widgets::panel::region;

    // A page with a horizontal shelf, and a separately clipped, virtual queue.
    fn frame(ctx: &mut Context, events: &[Event], reset: bool) -> (f32, f32) {
        timed(ctx, events, reset, 1.0 / 60.0)
    }

    fn timed(ctx: &mut Context, events: &[Event], reset: bool, dt: f64) -> (f32, f32) {
        ctx.begin_frame(vec2(400., 200.), 1., ctx.time + dt, events);
        let page = region(ctx, "page", rect(0., 0., 240., 180.), |ui| {
            if reset {
                set_scroll_offset(ui, "songs", Vec2::ZERO);
            }
            ScrollArea::new().id("songs").show(ui, |ui| {
                ScrollArea::horizontal().id("shelf").height(40.).show(ui, |ui| {
                    ui.allocate(vec2(800., 36.));
                });
                assert_eq!(scroll_offset(ui, "shelf").x, 0.);
                ui.space(400.);
            });
            scroll_offset(ui, "songs").y
        });
        let queue = region(ctx, "side", rect(260., 0., 140., 180.), |ui| {
            ui.clip = rect(260., 30., 140., 150.);
            ScrollArea::new().id("queue").show_rows(ui, 44., 1852, |_, rows| {
                assert!(rows.len() < 10);
            });
            scroll_offset(ui, "queue").y
        });
        ctx.end_frame();
        (page, queue)
    }

    fn start(x: f32, y: f32, latch: bool) -> Context {
        let mut ctx = Context::new();
        frame(&mut ctx, &[], false);
        frame(&mut ctx, &[], false);
        let mut events = vec![Event::PointerMoved(vec2(x, y)), Event::Middle(true)];
        if latch {
            events.push(Event::Middle(false));
        }
        frame(&mut ctx, &events, false);
        ctx
    }

    #[test]
    fn a_nested_vertical_list_owns_the_gesture_until_a_popup_opens() {
        let mut ctx = Context::new();
        let mut run = |events: &[Event], popup| {
            ctx.begin_frame(vec2(240., 240.), 1., ctx.time + 1.0 / 60.0, events);
            let child = region(&mut ctx, "page", rect(0., 0., 240., 240.), |ui| {
                let offset = ScrollArea::new().id("outer").show(ui, |ui| {
                    ScrollArea::new().id("inner").height(80.).show(ui, |ui| ui.space(900.));
                    ui.space(500.);
                    scroll_offset(ui, "inner").y
                });
                assert_eq!(scroll_offset(ui, "outer").y, 0.);
                offset
            });
            if popup {
                ctx.layer(Id::new("popup"), Order::Popup);
            }
            ctx.end_frame();
            child
        };
        run(&[], false);
        run(&[], false);
        run(&[Event::PointerMoved(vec2(30., 30.)), Event::Middle(true), Event::Middle(false)], false);
        assert!(run(&[Event::PointerMoved(vec2(30., 160.))], false) > 0.);
        let at = run(&[], true);
        assert_eq!(run(&[], false), at);
        assert!(ctx.input.middle.is_none());
    }

    #[test]
    fn the_vertical_owner_stays_at_the_click_even_over_a_horizontal_shelf() {
        let mut ctx = start(50., 20., true);
        let (page, queue) = frame(&mut ctx, &[Event::PointerMoved(vec2(320., 120.))], false);
        assert!(page > 0.);
        assert_eq!(queue, 0.);
        assert!(frame(&mut ctx, &[], false).0 > page);
        let stopped = frame(&mut ctx, &[Event::Middle(true)], false);
        assert!(ctx.input.middle.is_none());
        assert_eq!(frame(&mut ctx, &[Event::Middle(false)], false), stopped);
    }

    #[test]
    fn clipping_and_hold_to_scroll_keep_the_other_pane_still() {
        assert!(start(300., 10., true).input.middle.is_none());
        let mut ctx = start(300., 48., false);
        ctx.theme.reduce_motion = true;
        let moved = frame(&mut ctx, &[Event::PointerMoved(vec2(90., 150.))], false);
        assert_eq!(moved.0, 0.);
        assert!(moved.1 > 0.);
        assert_eq!(frame(&mut ctx, &[Event::Middle(false)], false), moved);
        assert!(ctx.input.middle.is_none());
    }

    #[test]
    fn cancellation_does_not_activate_rows_or_steal_other_shortcuts() {
        for event in [
            Event::PointerDown, Event::SecondaryDown, Event::Key(Key::Escape),
            Event::Focus(false), Event::PointerLeft, Event::PointerCancel,
        ] {
            let mut ctx = start(70., 90., true);
            assert!(ctx.input.middle.is_some());
            frame(&mut ctx, &[event], false);
            assert!(ctx.input.middle.is_none());
            assert!(!ctx.input.key(Key::Escape) && !ctx.input.pressed && !ctx.input.secondary_clicked);
        }
        let mut ctx = start(70., 90., true);
        frame(&mut ctx, &[Event::Key(Key::Escape)], false);
        frame(&mut ctx, &[Event::KeyRepeat(Key::Escape)], false);
        assert!(!ctx.input.key(Key::Escape));
        frame(&mut ctx, &[Event::Key(Key::Escape)], false);
        assert!(ctx.input.key_once(Key::Escape));
        let mut ctx = start(70., 90., true);
        frame(&mut ctx, &[Event::Key(Key::Space), Event::SideDown(SideButton::Back)], false);
        assert!(ctx.input.middle.is_none() && ctx.input.key_once(Key::Space));
        assert_eq!(ctx.input.side, Some(SideButton::Back));
        let mut ctx = start(70., 90., true);
        frame(&mut ctx, &[Event::TouchDown], false);
        assert!(ctx.input.middle.is_none() && ctx.input.touch && ctx.input.pressed);
    }

    #[test]
    fn scrolling_stops_on_navigation_owner_loss_or_a_wheel_step() {
        let mut ctx = start(70., 90., true);
        assert_eq!(frame(&mut ctx, &[Event::PointerMoved(vec2(70., 160.))], true), (0., 0.));
        assert!(ctx.input.middle.is_none());
        let mut ctx = start(70., 90., true);
        ctx.begin_frame(vec2(400., 200.), 1., 0.1, &[]);
        ctx.end_frame();
        assert!(ctx.input.middle.is_none());
        let mut ctx = start(70., 90., true);
        assert_eq!(frame(&mut ctx, &[Event::Scroll(vec2(0., -36.))], false).0, 36.);
        assert!(ctx.input.middle.is_none());
    }

    #[test]
    fn a_wheel_control_or_short_page_does_not_arm_scrolling() {
        let mut ctx = Context::new();
        let click = [Event::PointerMoved(vec2(20., 40.)), Event::Middle(true), Event::Middle(false)];
        for long in [true, false] {
            for pressed in [false, true] {
                ctx.begin_frame(vec2(200., 200.), 1., ctx.time + 0.1, if pressed { &click } else { &[] });
                region(&mut ctx, "page", rect(0., 0., 200., 200.), |ui| {
                    ScrollArea::new().show(ui, |ui| {
                        if long {
                            let control = rect(0., 0., 80., 80.);
                            let wheel = ui.scroll_wheel(Id::new("control"), control, false, true);
                            assert_eq!(wheel, Vec2::ZERO);
                        }
                        ui.space(if long { 800. } else { 80. });
                    });
                });
                ctx.end_frame();
                assert!(ctx.input.middle.is_none());
            }
        }
    }

    #[test]
    fn speed_follows_elapsed_time_and_relayout_adds_no_distance() {
        let distance = |hz| {
            let mut ctx = start(300., 48., true);
            let moved = [Event::PointerMoved(vec2(300., 120.))];
            let mut y = 0.;
            for step in 0..hz {
                let pointer: &[Event] = if step == 0 { &moved } else { &[] };
                y = timed(&mut ctx, pointer, false, 1.0 / f64::from(hz)).1;
            }
            assert_eq!(timed(&mut ctx, &[], false, 0.).1, y);
            y
        };
        let slow = distance(30);
        assert!(slow > 0. && (slow - distance(144)).abs() < 1.);
    }

    #[test]
    fn changing_window_size_or_display_scale_dismisses_the_marker() {
        for (size, scale) in [(vec2(460., 200.), 1.), (vec2(400., 200.), 1.5)] {
            let mut ctx = start(300., 48., true);
            assert!(ctx.input.middle.is_some());
            ctx.begin_frame(size, scale, ctx.time + 0.02, &[]);
            assert!(ctx.input.middle.is_none());
            ctx.end_frame();
        }
    }

    #[test]
    fn resting_and_reaching_an_edge_do_not_keep_the_window_awake() {
        let mut ctx = start(70., 90., true);
        for y in [92., 175., 12.] {
            frame(&mut ctx, &[Event::PointerMoved(vec2(70., y))], false);
            for _ in 0..240 {
                frame(&mut ctx, &[], false);
            }
            assert!(ctx.input.middle.is_some());
            assert!(!ctx.wants_repaint() && ctx.repaint_deadline().is_none());
        }
        frame(&mut ctx, &[Event::Key(Key::Escape)], false);
        frame(&mut ctx, &[], false);
        assert!(!ctx.wants_repaint() && ctx.repaint_deadline().is_none());
    }
}
