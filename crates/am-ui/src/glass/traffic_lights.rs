//! Close, minimise and zoom as macOS draws them: flat dots whose marks grow in
//! together, that darken under a press and turn grey behind another window.

use rust_glass::prelude::*;

use super::shell::Pressed;
use crate::glyphs::Glyph;
use crate::lang::tr;

/// Red, yellow and green, measured on the pictures of Apple's Mac User Guide.
pub(super) const COLORS: [u32; 3] = [0xFF5C60, 0xFAC800, 0x35C759];

/// The marks have the hue of their dot, much darker.
const MARKS: [u32; 3] = [0x4D0000, 0x995601, 0x036400];

/// Sides of a dot, and from the middle of one to the middle of the next.
const DOT: f32 = 14.0;
const STEP: f32 = 23.0;

/// The three buttons. The pointer anywhere in here shows every mark.
pub(super) const GROUP: Rect = Rect {
    min: vec2(14.1, 10.0),
    max: vec2(14.1 + 3.0 * STEP, 30.0),
};

const CLOSE: Glyph = mark(
    "window-close",
    "M4.28 5.12A.6 .6 0 0 1 5.12 4.28L9.72 8.88A.6 .6 0 0 1 8.88 9.72Z\
     M8.88 4.28A.6 .6 0 0 1 9.72 5.12L5.12 9.72A.6 .6 0 0 1 4.28 8.88Z",
);
const MINIMISE: Glyph = mark(
    "window-minimise",
    "M3.75 6.25H10.25A.75 .75 0 0 1 10.25 7.75H3.75A.75 .75 0 0 1 3.75 6.25Z",
);
/// Two corners that point outwards, and inwards once the window fills the screen.
const ZOOM: Glyph = mark(
    "window-zoom",
    "M3.8 4.8A1 1 0 0 1 4.8 3.8H8.7L3.8 8.7ZM10.2 9.2A1 1 0 0 1 9.2 10.2H5.3L10.2 5.3Z",
);
const RESTORE: Glyph = mark(
    "window-restore",
    "M2.5 6.85L6.85 2.5V6.85ZM11.5 7.15L7.15 11.5V7.15Z",
);

/// How the marks grow in, how the dots take their color and how they darken.
const MARKS_IN: Tuning = Tuning::new(0.3, 0.72);
const COLOR_IN: Tuning = Tuning::new(0.28, 1.0);
const PRESS: Tuning = Tuning::new(0.14, 1.0);

const fn mark(name: &'static str, path: &'static str) -> Glyph {
    Glyph::new(name, (DOT, DOT), path)
}

/// Draws the buttons and returns the one that was clicked. `ink` is black over
/// something light and white over something dark.
pub(super) fn traffic_lights(
    ui: &mut Ui,
    restore: &str,
    maximized: bool,
    ink: Color,
) -> Option<Pressed> {
    let buttons = [
        (Pressed::Close, tr("Close"), CLOSE),
        (Pressed::Minimise, tr("Minimise"), MINIMISE),
        (
            Pressed::Maximise,
            restore,
            if maximized { RESTORE } else { ZOOM },
        ),
    ];
    let pointer = ui.ctx.input.pointer;
    let under = |area: Rect| pointer.is_some_and(|pointer| area.contains(pointer));
    let awake = under(GROUP);
    let lit = awake || ui.ctx.input.focused;
    let motion = ui.make_id("window-buttons");
    let lit = ui.ctx.animate_bool(motion.with("lit"), lit, COLOR_IN);
    let shown = ui.ctx.animate_bool(motion.with("marks"), awake, MARKS_IN);
    let mut chosen = None;
    for (index, (button, name, glyph)) in buttons.into_iter().enumerate() {
        let left = GROUP.min.x + index as f32 * STEP;
        let area = rect(left, GROUP.min.y, STEP, GROUP.height());
        let id = ui.make_id(("window-button", index));
        let response = ui.interact(id, area, Sense::Click);
        ui.ctx.focusable(response.id);
        ui.ctx.access_label(response.id, name);
        // A press dragged off the button lets go of it.
        let pressed = response.held && under(area);
        let pressed = ui.ctx.animate_bool(id.with("press"), pressed, PRESS);
        let shade =
            |color: u32, amount: f32| Color::hex(color).lerp(Color::BLACK, amount * pressed);
        let dot = Rect::from_center_size(area.center(), Vec2::splat(DOT));
        let color = ink.alpha(0.2).lerp(shade(COLORS[index], 0.25), lit);
        ui.painter().fill(dot, Corner::Capsule, color);
        if shown > 0.01 {
            let color = shade(MARKS[index], 0.5).fade(shown.min(1.0));
            glyph.draw_growing(ui, dot.min, DOT, color, 0.4 + 0.6 * shown);
        }
        ui.focus_ring(response.id, dot, Corner::Capsule);
        if response.clicked {
            chosen = Some(button);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::input::Event;

    #[test]
    fn each_dot_does_its_own_thing_and_a_press_dragged_away_does_nothing() {
        let mut ctx = Context::new();
        let mut time = 0.0;
        let mut frame = |events: &[Event]| {
            time += 1.0 / 60.0;
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, time, events);
            let layer = ctx.layer(Id::new("window-buttons"), Order::Content);
            let mut ui = Ui::new(&mut ctx, layer, Id::new("window-buttons"), GROUP);
            let chosen = traffic_lights(&mut ui, "Maximise", false, Color::BLACK);
            ctx.end_frame();
            chosen
        };
        let dots = [22.0, 45.0, 68.0].map(|x| vec2(x, 20.0));
        let wanted = [Pressed::Close, Pressed::Minimise, Pressed::Maximise];
        for (dot, wanted) in dots.into_iter().zip(wanted) {
            frame(&[Event::PointerMoved(dot)]);
            frame(&[Event::PointerDown]);
            assert_eq!(frame(&[Event::PointerUp]), Some(wanted));
        }
        frame(&[Event::PointerMoved(dots[0])]);
        frame(&[Event::PointerDown]);
        frame(&[Event::PointerMoved(vec2(200.0, 200.0))]);
        assert_eq!(frame(&[Event::PointerUp]), None);
    }

    #[test]
    fn the_window_is_not_dragged_by_its_buttons() {
        let (left, _) = super::super::shell::title_insets(am_config::WindowButtons::Mac);
        assert!(GROUP.max.x <= left && GROUP.max.y <= crate::chrome::TITLE_BAR);
    }
}
