//! The same play modes on the player bar, in Immersive and in Up Next.
use super::{icons, Repeat};
use rust_glass::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::glass) enum Mode {
    Shuffle(bool),
    Repeat(Repeat),
}

#[derive(Clone, Copy)]
struct Bounce {
    mode: Mode,
    frame: u64,
    start: Option<f64>,
}

/// Keep a hint of the cover in the fill. The glyph and its opaque backing
/// switch together, even while the glass adapts to a new cover.
pub(in crate::glass) fn selected(dark: bool) -> (Color, Color) {
    let (base, glyph) = if dark {
        (Color::WHITE, Color::BLACK)
    } else {
        (Color::BLACK, Color::WHITE)
    };
    (base.lerp(crate::song_tone::text(base), 0.5), glyph)
}

impl Mode {
    pub(in crate::glass) fn active(self) -> bool {
        !matches!(self, Self::Shuffle(false) | Self::Repeat(Repeat::Off))
    }

    pub(in crate::glass) fn icon(self) -> &'static icons::Icon {
        match self {
            Self::Shuffle(_) => &icons::SHUFFLE,
            Self::Repeat(Repeat::One) => &icons::REPEAT_ONE,
            Self::Repeat(_) => &icons::REPEAT,
        }
    }

    /// Move just the symbol. Keeping its pixel size fixed reuses its raster.
    pub(in crate::glass) fn lift(self, ctx: &mut Context, id: Id) -> f32 {
        const DURATION: f64 = 0.18;
        if ctx.is_hidden() {
            return 0.0;
        }
        let frame = ctx.frame;
        let start = ctx
            .try_get::<Bounce>(id)
            .filter(|last| {
                last.frame >= frame.saturating_sub(1) && self.active() && !ctx.theme.reduce_motion
            })
            .and_then(|last| {
                if last.mode == self {
                    last.start
                } else {
                    Some(ctx.time)
                }
            })
            .filter(|at| (0.0..DURATION).contains(&(ctx.time - at)));
        ctx.set(
            id,
            Bounce {
                mode: self,
                frame,
                start,
            },
        );
        let Some(start) = start else { return 0.0 };
        ctx.request_repaint();
        let t = ((ctx.time - start) / DURATION) as f32;
        2.5 * 4.0 * t * (1.0 - t)
    }

    pub(in crate::glass) fn draw(self, ui: &mut Ui, id: Id, plate: Rect, width: f32) {
        let corner = Corner::Radius(plate.height() * 0.28);
        self.draw_on(ui, id, (plate, corner), width, false);
    }

    /// Like [`Self::draw`], on a plate with other corners. `lit` while the
    /// pointer is on it.
    pub(in crate::glass) fn draw_on(
        self,
        ui: &mut Ui,
        id: Id,
        (plate, corner): (Rect, Corner),
        width: f32,
        lit: bool,
    ) {
        let lift = self.lift(ui.ctx, id);
        let color = if self.active() {
            let (fill, glyph) = selected(ui.surface.darkness() >= 0.5);
            ui.painter().fill(plate, corner, fill);
            // Keep the shape visible over a patch of artwork as bright as the fill.
            ui.painter().stroke(plate, corner, 1.0, glyph.alpha(0.24));
            glyph
        } else if lit {
            crate::song_tone::text(ui.surface.text_color())
        } else {
            ui.surface.secondary_color()
        };
        self.icon()
            .draw_width(ui, plate.center() - vec2(0.0, lift), color, width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(ctx: &mut Context, time: f64, mode: Mode) -> (f32, bool) {
        ctx.begin_frame(vec2(320.0, 180.0), 1.0, time, &[]);
        let lift = mode.lift(ctx, Id::new("mode"));
        let redraw = ctx.wants_repaint();
        ctx.end_frame();
        (lift, redraw)
    }

    #[test]
    fn only_the_change_to_an_active_mode_bounces_once() {
        for (before, after) in [
            (Mode::Shuffle(false), Mode::Shuffle(true)),
            (Mode::Repeat(Repeat::Off), Mode::Repeat(Repeat::All)),
            (Mode::Repeat(Repeat::All), Mode::Repeat(Repeat::One)),
        ] {
            let mut ctx = Context::new();
            assert_eq!(draw(&mut ctx, 0.0, before), (0.0, false));
            assert_eq!(draw(&mut ctx, 0.1, after), (0.0, true));
            let (lift, moving) = draw(&mut ctx, 0.19, after);
            assert!(moving && (2.4..=2.5).contains(&lift));
            assert_eq!(draw(&mut ctx, 0.3, after), (0.0, false));
            assert_eq!(draw(&mut ctx, 5.0, after), (0.0, false));
        }
    }

    #[test]
    fn restored_hidden_disabled_and_reduced_motion_controls_stay_still() {
        let mut ctx = Context::new();
        let on = Mode::Shuffle(true);
        let off = Mode::Shuffle(false);
        assert_eq!(draw(&mut ctx, 0.0, on), (0.0, false));
        assert_eq!(draw(&mut ctx, 0.1, off), (0.0, false));
        ctx.begin_frame(vec2(320.0, 180.0), 1.0, 0.2, &[]);
        ctx.hidden(|ctx| on.lift(ctx, Id::new("mode")));
        ctx.end_frame();
        assert_eq!(draw(&mut ctx, 0.3, on), (0.0, false));
        draw(&mut ctx, 0.4, off);
        assert!(draw(&mut ctx, 0.5, on).1);
        ctx.theme.reduce_motion = true;
        assert_eq!(draw(&mut ctx, 0.55, on), (0.0, false));
        draw(&mut ctx, 0.6, off);
        assert_eq!(draw(&mut ctx, 0.7, on), (0.0, false));
    }

    #[test]
    fn active_symbols_keep_their_polarity_on_light_dark_and_vivid_covers() {
        for dark in [false, true] {
            for cover in [Color::gray(0.99), Color::BLACK, Color::hex(0xff0088)] {
                crate::song_tone::set(cover, 1.0, dark);
                let (fill, glyph) = selected(dark);
                assert_eq!((fill.a, glyph.a), (1.0, 1.0));
                assert_eq!(glyph, if dark { Color::BLACK } else { Color::WHITE });
                assert!((fill.luma() - glyph.luma()).abs() > 0.79);
            }
        }
        crate::song_tone::set(Color::WHITE, 0.0, true);
    }
}
