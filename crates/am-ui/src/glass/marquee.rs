//! A single line of titles that scrolls slowly when it does not fit, with faded
//! edges, and whose names can be clicked.

use std::time::Duration;

use am_audio::Transport;
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;

/// Points per second the line travels.
const SPEED: f64 = 26.0;
/// Seconds the start of the line rests before moving again.
const REST: f64 = 2.5;
/// Empty space between the end of the line and its next copy.
const GAP: f32 = 48.0;
/// Width of the faded edges.
const FADE: f32 = 20.0;
/// How much a name grows under the pointer.
const GROW: f32 = 0.05;

/// A piece of the line. `link` marks the ones that can be clicked.
pub(super) struct Segment {
    pub text: String,
    pub link: bool,
}

impl Segment {
    pub fn link(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            link: true,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            link: false,
        }
    }
}

#[derive(Default)]
struct Scroll {
    line: String,
    elapsed: f64,
    seen: Option<f64>,
}

impl Scroll {
    fn advance(&mut self, now: f64, travel: f32, held: bool) -> (f32, Option<Duration>) {
        if held {
            // Resume from the same position after the listener leaves a link.
            self.seen = None;
        } else if let Some(last) = self.seen.replace(now) {
            // Sleeping through the rest is intentional. Bound only the
            // moving part of a late frame so the line can't jump ahead.
            let rest = (REST - self.elapsed).max(0.0);
            let cycle = REST + f64::from(travel) / SPEED;
            self.elapsed = (self.elapsed + (now - last).clamp(0.0, rest + 0.1)) % cycle;
        }
        let offset = (self.elapsed - REST).max(0.0) * SPEED;
        let next = (!held).then(|| Duration::from_secs_f64((REST - self.elapsed).max(0.033)));
        (offset as f32, next)
    }
}

/// Draws the segments on one line inside `area`, centred when they fit and
/// `centred` is set. Returns the index of the clicked segment.
pub(super) fn line(
    ui: &mut Ui,
    key: &str,
    area: Rect,
    segments: &[Segment],
    (style, color): (&TextStyle, Color),
    centred: bool,
    transport: Transport,
) -> Option<usize> {
    let layouts: Vec<_> = segments
        .iter()
        .map(|segment| ui.layout_text(&segment.text, style))
        .collect();
    let width: f32 = layouts.iter().map(|layout| layout.size.x).sum();
    let overflows = width > area.width();
    let id = ui.make_id(key);

    let travel = width + GAP;
    let moving = overflows
        && transport == Transport::Playing
        && !ui.ctx.theme.reduce_motion
        && ui.ctx.zone_drawn() != super::tv::BAR
        && ui.opacity > 0.0
        && color.a > 0.0
        && area.intersects(&ui.clip);
    // Taking the value reuses its string during motion and drops the old
    // offset when the line stops. A paused title reads from the beginning.
    let mut scroll: Scroll = ui.ctx.take(id);
    let offset = if moving {
        if !scroll
            .line
            .bytes()
            .eq(segments.iter().flat_map(|s| s.text.bytes()))
        {
            scroll.line = segments.iter().map(|s| s.text.as_str()).collect();
            scroll.elapsed = 0.0;
            scroll.seen = None;
        }
        // A clickable name takes the hover hit from the line underneath.
        // Hold both copies in place while pointing at or tabbing to a link.
        let pointed = ui
            .ctx
            .input
            .pointer
            .is_some_and(|p| area.contains(p) && ui.clip.contains(p));
        let focused = ui.ctx.focused().is_some_and(|focus| {
            segments.iter().enumerate().any(|(i, s)| {
                s.link && (focus == id.with((i, false)) || focus == id.with((i, true)))
            })
        });
        let (offset, next) = scroll.advance(ui.ctx.time, travel, pointed || focused);
        ui.ctx.set(id, scroll);
        if let Some(delay) = next {
            ui.ctx.request_repaint_after(delay);
        }
        offset
    } else {
        0.0
    };

    // Room above and below for the glow and the growth.
    let visible = rect(
        area.min.x,
        area.min.y - 6.0,
        area.width(),
        area.height() + 12.0,
    );
    let old_mask = ui.mask;
    if overflows {
        // The left edge fades in only once the line has started to move.
        let feather = Feather {
            left: FADE
                * (offset / FADE)
                    .min((travel - offset) / FADE)
                    .clamp(0.0, 1.0),
            top: 0.0,
            right: FADE,
            bottom: 0.0,
        };
        ui.mask = ui.painter().add_mask(visible, 0.0, false, feather);
    }

    let start = if overflows {
        area.min.x - offset
    } else if centred {
        area.center().x - width * 0.5
    } else {
        area.min.x
    };
    let copies: &[f32] = if moving { &[0.0, 1.0] } else { &[0.0] };
    let mut clicked = None;
    for &copy in copies {
        let mut x = start + copy * travel;
        for (index, (segment, layout)) in segments.iter().zip(&layouts).enumerate() {
            let position = vec2(x, area.min.y);
            x += layout.size.x;
            let bounds = rect(position.x, position.y, layout.size.x, layout.size.y);
            let shown = bounds.intersect(visible);
            if shown.width() <= 0.0 {
                continue;
            }
            let mut grow = 0.0;
            if segment.link {
                let link = id.with((index, copy > 0.0));
                let response = ui.interact(link, shown, Sense::Click);
                // On the bar of a TV the cover leads to the song, and the names would only be
                // in the way of the buttons.
                if ui.ctx.zone_drawn() != super::tv::BAR {
                    if let Some(node) = ui.access(response.id, Role::Link, shown) {
                        node.label(&segment.text);
                    }
                    ui.focusable(response.id);
                }
                if response.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if response.clicked {
                    clicked = Some(index);
                }
                grow = ui
                    .ctx
                    .animate_bool(response.id, response.hovered, Tuning::SNAP);
                ui.focus_ring(response.id, shown, Corner::Radius(4.0));
            }
            let scale = 1.0 + GROW * grow;
            let origin = bounds.center();
            let bright = crate::song_tone::text(ui.surface.text_color());
            let mut painter = ui.painter();
            painter.clip = painter.clip.intersect(visible);
            if grow > 0.01 {
                // A halo made of faint copies of the letters themselves.
                for (radius, alpha) in [(1.0, 0.16), (2.4, 0.07)] {
                    for step in 0..8 {
                        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                        let shift = vec2(angle.cos(), angle.sin()) * radius;
                        painter.text_scaled(
                            position + shift,
                            layout,
                            bright.alpha(alpha * grow),
                            scale,
                            origin + shift,
                        );
                    }
                }
            }
            let ink = if grow > 0.5 { bright } else { color };
            painter.text_scaled(position, layout, ink, scale, origin);
        }
    }
    ui.mask = old_mask;
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::input::{Event, Key};

    #[test]
    fn rest_and_hover_do_not_spend_frames_or_skip_ahead() {
        let mut scroll = Scroll::default();
        let step = |s: &mut Scroll, now, held| s.advance(now, 340., held);
        assert_eq!(
            step(&mut scroll, 0., false),
            (0., Some(Duration::from_millis(2500)))
        );
        assert_eq!(
            step(&mut scroll, 1., false),
            (0., Some(Duration::from_millis(1500)))
        );
        let (x, wait) = step(&mut scroll, 2.55, false);
        assert!((x - 1.3).abs() < 0.001);
        assert_eq!(wait, Some(Duration::from_millis(33)));
        assert_eq!(step(&mut scroll, 3., true), (x, None));
        assert_eq!(step(&mut scroll, 45., false).0, x);
    }

    #[test]
    fn paused_and_focused_credits_keep_working_without_a_timer() {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let long = "A long artist name that cannot fit on this line";
        let draw = |ctx: &mut Context, title: &str, transport, events: &[Event]| {
            ctx.begin_frame(vec2(390., 600.), 1.25, ctx.time + 0.05, events);
            let area = rect(20., 100., 110., 20.);
            let clicked = region(ctx, "bar", area, |ui| {
                line(
                    ui,
                    "title",
                    area,
                    &[Segment::link(title)],
                    (&TextStyle::new(14.), Color::WHITE),
                    false,
                    transport,
                )
            });
            ctx.end_frame();
            clicked
        };
        ctx.theme.reduce_motion = false;
        assert!(draw(&mut ctx, "Short", Transport::Playing, &[]).is_none());
        assert!(ctx.repaint_deadline().is_none());
        assert!(draw(&mut ctx, long, Transport::Playing, &[]).is_none());
        assert_eq!(ctx.repaint_deadline(), Some(ctx.time + REST));
        assert!(draw(&mut ctx, long, Transport::Paused, &[]).is_none());
        assert!(ctx.repaint_deadline().is_none());
        let link = ctx
            .access_nodes()
            .iter()
            .find(|n| n.role == Role::Link && n.label == long)
            .unwrap()
            .id;
        ctx.move_focus_to(link);
        assert_eq!(
            draw(
                &mut ctx,
                long,
                Transport::Playing,
                &[Event::Key(Key::Enter)]
            ),
            Some(0)
        );
        assert!(ctx.repaint_deadline().is_none());
        ctx.set_focus(None);
        ctx.theme.reduce_motion = true;
        assert!(draw(&mut ctx, long, Transport::Playing, &[]).is_none());
        assert!(ctx.repaint_deadline().is_none());
    }
}
