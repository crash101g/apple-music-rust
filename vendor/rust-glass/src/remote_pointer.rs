//! A pointer moved with the arrows of a remote control, for what is easier to
//! point at than to reach step by step.
//!
//! Holding Back turns it on and off. The window host hands over every key of
//! the remote with [`Context::remote_key`], and asks for what the pointer did
//! at the start of each frame with [`Context::remote_pointer_step`].

use crate::color::Color;
use crate::context::{Context, Id, Order};
use crate::geometry::{Rect, Vec2, vec2};
use crate::input::{Event, Key};
use crate::material::Corner;

/// Seconds Back is held to turn the pointer on or off.
const HOLD: f64 = 0.6;
/// Seconds without use after which the pointer hides.
const REST: f64 = 5.0;
// In widths of the screen, each second.
const START: f32 = 0.12;
const FASTER: f32 = 0.6;
const FASTEST: f32 = 0.8;
/// What a short press moves it by, in widths of the screen.
const STEP: f32 = 0.004;
/// How near to an edge, in heights of the screen, pushing on scrolls.
const EDGE: f32 = 0.06;
const RADIUS: f32 = 9.0;

/// What happened to a key of the remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    Down,
    Repeat,
    Up,
}

#[derive(Default)]
pub(crate) struct RemotePointer {
    pub on: bool,
    /// Where it is, once it was used.
    at: Option<Vec2>,
    /// The arrows held: left, right, up, down.
    held: [bool; 4],
    speed: f32,
    pressed: bool,
    shown: bool,
    used: f64,
    stepped: f64,
    /// When Back went down, until it is let go or was held long enough.
    back: Option<f64>,
    /// The pointer pushes against an edge.
    pub pushing: bool,
    /// What the pointer scrolled last, on both axes.
    pub scrolled: [Option<Id>; 2],
    changed: bool,
}

impl RemotePointer {
    fn direction(&self) -> Vec2 {
        let one = |on: bool| if on { 1.0 } else { 0.0 };
        let [left, right, up, down] = self.held.map(one);
        vec2(right - left, down - up)
    }

    fn show(&mut self, now: f64, screen: Vec2) -> Vec2 {
        self.shown = true;
        self.used = now;
        *self.at.get_or_insert(screen * 0.5)
    }

    fn let_go(&mut self, events: &mut Vec<Event>) {
        self.held = [false; 4];
        self.speed = 0.0;
        self.pushing = false;
        if std::mem::take(&mut self.pressed) {
            events.push(Event::PointerCancel);
        }
    }
}

impl Context {
    /// The arrows of the remote move a pointer.
    pub fn remote_pointer(&self) -> bool {
        self.pointer.on
    }

    /// Turns the pointer of the remote on or off.
    pub fn set_remote_pointer(&mut self, on: bool) {
        if self.pointer.on != on {
            self.pointer.on = on;
            self.pointer.shown = on;
            self.pointer.at.get_or_insert(self.screen.center());
            self.pointer.used = self.time;
            self.pointer.changed = true;
            self.request_repaint();
        }
    }

    /// Whether the pointer is on, if it was turned on or off since the last time.
    pub fn take_remote_pointer_change(&mut self) -> Option<bool> {
        std::mem::take(&mut self.pointer.changed).then_some(self.pointer.on)
    }

    /// A key of the remote. Returns `true` if it is not for the widgets; what it
    /// does instead is added to `events`.
    pub(crate) fn remote_key(&mut self, key: Key, stroke: Stroke, now: f64, events: &mut Vec<Event>) -> bool {
        if !self.remote {
            return false;
        }
        if key == Key::Escape {
            // It acts when it is let go, since held it means something else.
            match stroke {
                Stroke::Down => self.pointer.back = Some(now),
                Stroke::Repeat => {}
                Stroke::Up => {
                    if self.pointer.back.take().is_some() {
                        events.push(Event::Key(Key::Escape));
                    }
                }
            }
            return true;
        }
        if !self.pointer.on {
            return false;
        }
        let screen = self.screen.size();
        let pointer = &mut self.pointer;
        let arrow = [Key::Left, Key::Right, Key::Up, Key::Down].iter().position(|arrow| *arrow == key);
        if let Some(arrow) = arrow {
            if stroke == Stroke::Down {
                if pointer.direction() == Vec2::ZERO {
                    pointer.stepped = now;
                }
                pointer.held[arrow] = true;
                pointer.speed = START;
                let dir = [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)][arrow];
                let at = pointer.show(now, screen) + dir * (STEP * screen.x);
                let at = vec2(at.x.clamp(0.0, screen.x - 1.0), at.y.clamp(0.0, screen.y - 1.0));
                pointer.at = Some(at);
                events.push(Event::PointerMoved(at));
            } else if stroke == Stroke::Up {
                pointer.held[arrow] = false;
                if pointer.direction() == Vec2::ZERO {
                    pointer.speed = 0.0;
                    pointer.pushing = false;
                }
            }
            return true;
        }
        if key != Key::Enter {
            return false;
        }
        match stroke {
            // A click where nothing is seen would be a guess: it only shows the pointer.
            Stroke::Down if !pointer.shown => {
                let at = pointer.show(now, screen);
                events.push(Event::PointerMoved(at));
            }
            Stroke::Down => {
                let at = pointer.show(now, screen);
                pointer.pressed = true;
                events.extend([Event::PointerMoved(at), Event::PointerDown]);
            }
            Stroke::Repeat => {}
            Stroke::Up => {
                if std::mem::take(&mut pointer.pressed) {
                    pointer.used = now;
                    events.push(Event::PointerUp);
                }
            }
        }
        true
    }

    /// Adds what the pointer did until `now` to `events`. Returns `true` while
    /// it needs another frame.
    pub(crate) fn remote_pointer_step(&mut self, now: f64, screen: Vec2, events: &mut Vec<Event>) -> bool {
        if self.pointer.back.is_some_and(|since| now - since >= HOLD) {
            self.pointer.back = None;
            self.pointer.let_go(events);
            self.set_remote_pointer(!self.pointer.on);
            self.pointer.used = now;
            let pointer = &mut self.pointer;
            if pointer.on {
                let at = pointer.show(now, screen);
                events.push(Event::PointerMoved(at));
            } else {
                events.push(Event::PointerLeft);
            }
        }
        let pointer = &mut self.pointer;
        let waits = pointer.back.is_some();
        let since = ((now - pointer.stepped) as f32).clamp(0.0, 0.1);
        pointer.stepped = now;
        if !pointer.on {
            return waits;
        }
        let dir = pointer.direction();
        if dir == Vec2::ZERO {
            if pointer.shown && !pointer.pressed && now - pointer.used >= REST {
                pointer.shown = false;
                events.push(Event::PointerLeft);
            }
            return waits;
        }
        pointer.speed = (pointer.speed + FASTER * since).min(FASTEST);
        let moved = dir * (pointer.speed * screen.x * since);
        let from = pointer.show(now, screen);
        let to = from + moved;
        let to = vec2(to.x.clamp(0.0, screen.x - 1.0), to.y.clamp(0.0, screen.y - 1.0));
        pointer.at = Some(to);
        events.push(Event::PointerMoved(to));
        let edge = EDGE * screen.y;
        let past = |at: f32, by: f32, end: f32| {
            if (by > 0.0 && at > end - edge) || (by < 0.0 && at < edge) { by } else { 0.0 }
        };
        let scroll = vec2(past(to.x, moved.x, screen.x), past(to.y, moved.y, screen.y));
        pointer.pushing = scroll != Vec2::ZERO && !pointer.pressed;
        if pointer.pushing {
            // The wheel counts the other way around.
            events.push(Event::Scroll(scroll * -1.0));
        }
        true
    }

    /// When the pointer hides, if it is shown.
    pub(crate) fn remote_pointer_rests(&self) -> Option<f64> {
        (self.pointer.on && self.pointer.shown).then_some(self.pointer.used + REST)
    }

    /// The window lost the keys, or a real mouse took over.
    pub(crate) fn rest_remote_pointer(&mut self, events: &mut Vec<Event>) {
        self.pointer.back = None;
        self.pointer.let_go(events);
        self.pointer.shown = false;
    }

    /// Draws the pointer over everything.
    pub(crate) fn show_remote_pointer(&mut self) {
        let Some(at) = self.pointer.at.filter(|_| self.pointer.on && self.pointer.shown) else { return };
        let radius = if self.pointer.pressed { RADIUS * 0.75 } else { RADIUS };
        let layer = self.layer(Id::new("remote-pointer"), Order::Tooltip);
        let accent = self.theme.accent;
        let mut painter = self.painter(layer, Rect::EVERYTHING);
        let circle = |radius: f32| Rect::from_center_size(at, Vec2::splat(radius * 2.0));
        // Seen on white pages and on dark covers.
        painter.fill(circle(radius + 3.5), Corner::Capsule, Color::black(0.35));
        painter.fill(circle(radius + 2.5), Corner::Capsule, Color::WHITE);
        painter.fill(circle(radius), Corner::Capsule, accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Vec2 = vec2(1280.0, 720.0);

    fn tv() -> Context {
        let mut ctx = Context::new();
        ctx.remote = true;
        frame(&mut ctx, 0.0, &[]);
        ctx
    }

    fn frame(ctx: &mut Context, time: f64, events: &[Event]) {
        ctx.begin_frame(SCREEN, 1.0, time, events);
        ctx.end_frame();
    }

    fn hold_back(ctx: &mut Context, from: f64) -> Vec<Event> {
        let mut events = Vec::new();
        assert!(ctx.remote_key(Key::Escape, Stroke::Down, from, &mut events));
        assert!(ctx.remote_pointer_step(from + 0.3, SCREEN, &mut events));
        ctx.remote_pointer_step(from + 0.7, SCREEN, &mut events);
        ctx.remote_key(Key::Escape, Stroke::Up, from + 0.9, &mut events);
        events
    }

    fn goes_back(events: &[Event]) -> bool {
        events.iter().any(|event| matches!(event, Event::Key(Key::Escape)))
    }

    #[test]
    fn back_goes_back_unless_it_is_held() {
        let mut ctx = tv();
        let mut events = Vec::new();
        ctx.remote_key(Key::Escape, Stroke::Down, 1.0, &mut events);
        ctx.remote_pointer_step(1.1, SCREEN, &mut events);
        assert!(events.is_empty());
        ctx.remote_key(Key::Escape, Stroke::Up, 1.2, &mut events);
        assert!(goes_back(&events) && !ctx.remote_pointer());

        assert!(!goes_back(&hold_back(&mut ctx, 2.0)));
        assert!(ctx.remote_pointer());
        assert_eq!(ctx.take_remote_pointer_change(), Some(true));
        assert_eq!(ctx.take_remote_pointer_change(), None);
        assert!(!goes_back(&hold_back(&mut ctx, 4.0)));
        assert!(!ctx.remote_pointer());
    }

    #[test]
    fn without_the_pointer_or_a_remote_the_keys_are_for_the_widgets() {
        let mut ctx = tv();
        let mut events = Vec::new();
        for key in [Key::Left, Key::Enter] {
            assert!(!ctx.remote_key(key, Stroke::Down, 1.0, &mut events));
        }
        ctx.remote = false;
        assert!(!ctx.remote_key(Key::Escape, Stroke::Down, 1.0, &mut events));
        assert!(events.is_empty());
    }

    fn last_place(events: &[Event]) -> Vec2 {
        let place = events.iter().rev().find_map(|event| match event {
            Event::PointerMoved(at) => Some(*at),
            _ => None,
        });
        place.expect("it moved")
    }

    /// Holds an arrow for `seconds` and returns where the pointer got.
    fn hold(ctx: &mut Context, key: Key, from: f64, seconds: f64) -> (Vec2, Vec<Event>) {
        let mut events = Vec::new();
        assert!(ctx.remote_key(key, Stroke::Down, from, &mut events));
        for step in 1..=(seconds * 60.0) as usize {
            ctx.remote_pointer_step(from + step as f64 / 60.0, SCREEN, &mut events);
        }
        ctx.remote_key(key, Stroke::Up, from + seconds, &mut events);
        assert!(!ctx.remote_pointer_step(from + seconds + 0.1, SCREEN, &mut events));
        (last_place(&events), events)
    }

    #[test]
    fn it_gets_faster_stops_at_once_and_scrolls_at_the_edge() {
        let mut ctx = tv();
        hold_back(&mut ctx, 1.0);
        let middle = SCREEN * 0.5;
        let (short, _) = hold(&mut ctx, Key::Right, 3.0, 0.05);
        assert!((1.0..20.0).contains(&(short.x - middle.x)), "{short:?}");
        let (long, events) = hold(&mut ctx, Key::Right, 4.0, 0.5);
        assert!(long.x - short.x > 100.0 && long.y == middle.y, "{long:?}");
        assert!(!events.iter().any(|event| matches!(event, Event::Scroll(_))));
        let (low, events) = hold(&mut ctx, Key::Down, 5.0, 3.0);
        assert_eq!(low.y, SCREEN.y - 1.0);
        let down = |event: &Event| matches!(event, Event::Scroll(by) if by.y < 0.0);
        assert!(events.iter().any(down));
    }

    #[test]
    fn ok_clicks_what_is_seen_and_shows_what_is_not() {
        let mut ctx = tv();
        hold_back(&mut ctx, 1.0);
        let mut events = Vec::new();
        ctx.remote_key(Key::Enter, Stroke::Down, 2.0, &mut events);
        ctx.remote_key(Key::Enter, Stroke::Up, 2.1, &mut events);
        assert!(matches!(events[..], [Event::PointerMoved(_), Event::PointerDown, Event::PointerUp]));

        events.clear();
        ctx.remote_pointer_step(8.0, SCREEN, &mut events);
        assert!(matches!(events[..], [Event::PointerLeft]));
        assert_eq!(ctx.remote_pointer_rests(), None);
        events.clear();
        ctx.remote_key(Key::Enter, Stroke::Down, 9.0, &mut events);
        ctx.remote_key(Key::Enter, Stroke::Up, 9.1, &mut events);
        assert!(matches!(events[..], [Event::PointerMoved(_)]));
        assert!(ctx.remote_pointer_rests().is_some());
    }

    #[test]
    fn ok_held_still_is_a_secondary_click() {
        let mut ctx = tv();
        hold_back(&mut ctx, 1.0);
        let mut events = Vec::new();
        ctx.remote_key(Key::Enter, Stroke::Down, 2.0, &mut events);
        frame(&mut ctx, 2.0, &events);
        assert!(!ctx.input.secondary_clicked);
        frame(&mut ctx, 3.5, &[]);
        assert!(ctx.input.secondary_clicked);
    }

    #[test]
    fn losing_the_window_clicks_nothing() {
        let mut ctx = tv();
        hold_back(&mut ctx, 1.0);
        let mut events = Vec::new();
        ctx.remote_key(Key::Enter, Stroke::Down, 2.0, &mut events);
        events.clear();
        ctx.rest_remote_pointer(&mut events);
        ctx.remote_key(Key::Enter, Stroke::Up, 2.1, &mut events);
        assert!(matches!(events[..], [Event::PointerCancel]));
    }
}
