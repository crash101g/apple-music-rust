//! A keyboard on the screen, for a remote control as on a TV and for the
//! fingers on a phone.
//!
//! While it is open it takes the arrows, OK, Back and the presses on it. What is chosen reaches
//! the widgets as ordinary typing, so they need to know nothing about it.

use crate::color::Color;
use crate::context::{Context, Id, Order, TypedKind};
use crate::geometry::{Rect, Vec2, rect, vec2};
use crate::input::Key;
use crate::text::{TextStyle, Weight};

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl@", "zxcvbnm._-"];
const SYMBOLS: [&str; 4] = ["1234567890", "!\"#$%&'()*", "+,/:;<=>?@", "[\\]^`{|}~€"];
/// The keys below the characters.
const ACTIONS: [Action; 5] =
    [Action::Shift, Action::Symbols, Action::Space, Action::Delete, Action::Done];
const COLUMNS: usize = 10;
/// The room between two keys.
const GAP: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Shift,
    Symbols,
    Space,
    Delete,
    Done,
}

#[derive(Default)]
pub(crate) struct Keyboard {
    row: usize,
    column: usize,
    shift: bool,
    symbols: bool,
    /// Opened by a text field, so it leaves with the field.
    pub(crate) for_field: bool,
    /// Where it was drawn last, for presses on it.
    panel: Option<Rect>,
}

/// The keyboard of the system, on a TV that has one.
#[derive(Default)]
pub(crate) struct SystemKeyboard {
    pub(crate) open: bool,
    /// The text field it was opened for, so it leaves with the field.
    pub(crate) field: Option<Id>,
    /// It was asked for in this frame, maybe again after Back closed it.
    pub(crate) ask: bool,
    /// What is typed when there is no field.
    kind: TypedKind,
    /// Its "Done" was pressed.
    pub(crate) done: bool,
    /// How much of the bottom of the screen it covers.
    cover: f32,
}

impl Keyboard {
    fn rows(&self) -> &'static [&'static str; 4] {
        if self.symbols { &SYMBOLS } else { &LETTERS }
    }

    fn typed(&self, row: usize, column: usize) -> Option<char> {
        let c = self.rows()[row].chars().nth(column)?;
        Some(if self.shift { c.to_ascii_uppercase() } else { c })
    }

    /// Each action is two columns wide.
    fn action(&self) -> Action {
        ACTIONS[self.column / 2]
    }

    /// The key at `p`, as row and column.
    fn key_at(&self, p: Vec2) -> Option<(usize, usize)> {
        let panel = self.panel.filter(|panel| panel.contains(p))?;
        let step = |length: f32, count: usize| (length - GAP) / count as f32;
        let column = ((p.x - panel.min.x - GAP / 2.0) / step(panel.width(), COLUMNS)).max(0.0);
        let row = ((p.y - panel.min.y - GAP / 2.0) / step(panel.height(), 5)).max(0.0);
        let (row, column) = ((row as usize).min(LETTERS.len()), (column as usize).min(COLUMNS - 1));
        // The keys of the bottom row are two columns wide.
        Some((row, if row == LETTERS.len() { column / 2 * 2 } else { column }))
    }

    fn step(&mut self, dx: isize, dy: isize) {
        let rows = LETTERS.len() + 1;
        self.row = (self.row as isize + dy).rem_euclid(rows as isize) as usize;
        if dx != 0 {
            let width = if self.row == LETTERS.len() { 2 } else { 1 };
            let at = (self.column / width) as isize + dx;
            let count = (COLUMNS / width) as isize;
            self.column = at.rem_euclid(count) as usize * width;
        }
    }
}

impl Context {
    /// Opens the keyboard of [`Self::remote`], for what reads typing without a
    /// text field. A text field opens it by itself when OK is pressed on it.
    pub fn open_remote_keyboard(&mut self) {
        if self.system_keyboard {
            // The Enter of its "Done" is not a press on the field.
            if !self.keyboard_done {
                self.system.open = true;
                self.system.ask = true;
                self.request_repaint();
            }
            return;
        }
        self.keyboard.get_or_insert_with(Keyboard::default);
        self.request_repaint();
    }

    /// [`Self::open_remote_keyboard`] for what takes digits only.
    pub fn open_remote_digits(&mut self) {
        self.open_remote_keyboard();
        self.system.kind = TypedKind::Number;
    }

    /// Closes the keyboard opened with [`Self::open_remote_keyboard`].
    pub fn close_remote_keyboard(&mut self) {
        self.keyboard = None;
        self.system.open = false;
        self.request_repaint();
    }

    /// How much of the bottom of the screen the keyboard of a remote covers.
    pub fn keyboard_cover(&self) -> f32 {
        let drawn = self.keyboard.as_ref().and_then(|board| board.panel);
        drawn.map_or(self.system.cover, |panel| self.screen.max.y - panel.min.y)
    }

    /// The system tells how much of the screen its keyboard covers.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn set_system_cover(&mut self, cover: f32) {
        if (cover - self.system.cover).abs() < 0.5 {
            return;
        }
        if cover <= 0.0 {
            // Closed with Back.
            self.system.open = false;
        }
        self.system.cover = cover;
        self.reveal = self.focus.map(|id| (id, 3));
        self.request_repaint();
    }

    /// Whether the keyboard of a remote is on the screen.
    pub fn remote_keyboard_open(&self) -> bool {
        self.keyboard.is_some()
    }

    /// Gives the keys of the remote to the keyboard. Runs before any widget.
    pub(crate) fn keyboard_input(&mut self) {
        self.system.ask = false;
        self.keyboard_done = std::mem::take(&mut self.system.done);
        if self.keyboard_done {
            self.system.open = false;
        }
        let Some(mut board) = self.keyboard.take() else { return };
        if self.input.take_key(Key::Left) {
            board.step(-1, 0);
        }
        if self.input.take_key(Key::Right) {
            board.step(1, 0);
        }
        if self.input.take_key(Key::Up) {
            board.step(0, -1);
        }
        if self.input.take_key(Key::Down) {
            board.step(0, 1);
        }
        let mut close = self.input.take_key(Key::Escape);
        // A held OK types one character only.
        let mut ok = self.input.key_once(Key::Enter);
        self.input.take_key(Key::Enter);
        if self.input.pressed
            && let Some(p) = self.input.pointer
            && board.panel.is_some_and(|panel| panel.contains(p))
        {
            if let Some((row, column)) = board.key_at(p) {
                (board.row, board.column) = (row, column);
                ok = true;
            }
            self.input.swallow_press();
        }
        if ok {
            if board.row < LETTERS.len() {
                if let Some(c) = board.typed(board.row, board.column) {
                    self.input.text.push(c);
                }
            } else {
                match board.action() {
                    Action::Shift => board.shift = !board.shift,
                    Action::Symbols => board.symbols = !board.symbols,
                    Action::Space => self.input.text.push(' '),
                    Action::Delete => self.input.press(Key::Backspace),
                    Action::Done => {
                        // The field and the app see OK as if from a keyboard.
                        self.input.press(Key::Enter);
                        self.keyboard_done = true;
                        close = true;
                    }
                }
            }
        }
        if !close {
            self.keyboard = Some(board);
        }
        self.request_repaint();
    }

    /// Draws the keyboard over everything, at the bottom of the screen.
    pub(crate) fn show_keyboard(&mut self) {
        if self.keyboard.as_ref().is_some_and(|k| k.for_field && self.typing.is_none()) {
            self.keyboard = None;
        }
        if self.system.open {
            if self.system.field.is_some() && self.system.field != self.typing {
                self.system.open = false;
                self.ime_area = None;
            } else if self.ime_area.is_none() {
                // Opened for what reads typing without a text field.
                let bottom = vec2(self.screen.center().x, self.screen.max.y);
                self.ime_area = Some(Rect { min: bottom, max: bottom });
                self.typed_kind = self.system.kind;
            }
        }
        if !self.system.open {
            self.system.field = None;
        }
        let Some(mut board) = self.keyboard.take() else { return };
        if board.panel.is_none() {
            // It may cover the field it was opened for.
            self.reveal = self.focus.map(|id| (id, 3));
        }
        let screen = self.screen;
        // A phone is narrow: the keys take its whole width.
        let narrow = screen.width() < 600.0;
        let share = if narrow { 0.96 } else { 0.6 };
        let width = ((screen.width() * share - GAP * (COLUMNS + 1) as f32) / COLUMNS as f32).clamp(1.0, 64.0);
        let height = if narrow { 46.0 } else { (screen.height() * 0.07).min(46.0) };
        let key = vec2(width, height);
        let gap = GAP;
        let size = vec2(
            key.x * COLUMNS as f32 + gap * (COLUMNS + 1) as f32,
            key.y * 5.0 + gap * 6.0,
        );
        let panel = Rect::from_min_size(
            vec2(screen.center().x - size.x / 2.0, screen.max.y - size.y - 12.0),
            size,
        );
        board.panel = Some(panel);
        let layer = self.layer(Id::new("remote-keyboard"), Order::Toast);
        let (ground, face, ink, chosen) = if self.theme.dark {
            (Color::black(0.94), Color::white(0.14), Color::WHITE, self.theme.accent)
        } else {
            (Color::white(0.96), Color::black(0.08), Color::black(1.0), self.theme.accent)
        };
        self.painter(layer, Rect::EVERYTHING).fill(panel, 18.0, ground);
        let style = TextStyle::new(18.0).weight(Weight::Semibold);
        for row in 0..5 {
            let y = panel.min.y + gap + row as f32 * (key.y + gap);
            let width = if row == 4 { 2 } else { 1 };
            for column in (0..COLUMNS).step_by(width) {
                let x = panel.min.x + gap + column as f32 * (key.x + gap);
                let area = rect(x, y, key.x * width as f32 + gap * (width - 1) as f32, key.y);
                let on = row == board.row && column / width == board.column / width;
                let label = if row < 4 {
                    board.typed(row, column).map(String::from).unwrap_or_default()
                } else {
                    match ACTIONS[column / 2] {
                        Action::Shift => "Shift".into(),
                        Action::Symbols => if board.symbols { "abc" } else { "#+=" }.into(),
                        Action::Space => "Space".into(),
                        Action::Delete => "Delete".into(),
                        Action::Done => "OK".into(),
                    }
                };
                let layout = self.text.layout(&label, &style);
                let mut painter = self.painter(layer, Rect::EVERYTHING);
                painter.fill(area, 9.0, if on { chosen } else { face });
                painter.text_centered(area, &layout, if on { Color::WHITE } else { ink }, 1.0);
            }
        }
        self.keyboard = Some(board);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    #[test]
    fn a_remote_types_with_the_keyboard_on_the_screen() {
        let mut ctx = Context::new();
        ctx.remote = true;
        ctx.open_remote_keyboard();
        let mut time = 0.0;
        let mut press = |ctx: &mut Context, key: Key| {
            time += 1.0 / 60.0;
            ctx.begin_frame(vec2(960.0, 540.0), 2.0, time, &[Event::Key(key)]);
            let typed = ctx.input.text.clone();
            let ok = ctx.input.take_key(Key::Enter);
            ctx.end_frame();
            (typed, ok)
        };
        // Down to the letters, then "q" and, to its right, "W".
        press(&mut ctx, Key::Down);
        assert_eq!(press(&mut ctx, Key::Enter), ("q".into(), false));
        for key in [Key::Down, Key::Down, Key::Down, Key::Enter] {
            press(&mut ctx, key);
        }
        press(&mut ctx, Key::Down);
        press(&mut ctx, Key::Down);
        press(&mut ctx, Key::Right);
        assert_eq!(press(&mut ctx, Key::Enter).0, "W");
        // "OK", the last of the bottom row, sends Enter and closes.
        for key in [Key::Up, Key::Up, Key::Left] {
            press(&mut ctx, key);
        }
        assert_eq!(press(&mut ctx, Key::Enter), (String::new(), true));
        assert!(!ctx.remote_keyboard_open());
    }

    #[test]
    fn the_keyboard_of_the_system_opens_with_ok_and_leaves_with_the_field() {
        use crate::prelude::{TextEdit, Ui};

        let mut ctx = Context::new();
        ctx.remote = true;
        ctx.system_keyboard = true;
        let mut text = String::new();
        let mut time = 0.0;
        let mut frame = |ctx: &mut Context, events: &[Event], password: bool, focus: bool| {
            time += 1.0 / 60.0;
            ctx.begin_frame(vec2(960.0, 540.0), 2.0, time, events);
            let area = ctx.screen;
            let layer = ctx.layer(Id::new("test"), Order::Content);
            let mut ui = Ui::new(ctx, layer, Id::new("root"), area);
            let edit = TextEdit::new(&mut text).width(200.0);
            let field = ui.add(if password { edit.password() } else { edit });
            ctx.set_focus(focus.then_some(field.id));
            ctx.end_frame();
            (ctx.ime_area.is_some(), ctx.system.ask)
        };
        for password in [false, true] {
            frame(&mut ctx, &[], password, true);
            // Arriving on the field with the arrows opens nothing.
            assert_eq!(frame(&mut ctx, &[], password, true), (false, false));
            let enter = [Event::Key(Key::Enter)];
            assert_eq!(frame(&mut ctx, &enter, password, true), (true, true));
            // Only one keyboard, and it stays.
            assert!(!ctx.remote_keyboard_open());
            ctx.set_system_cover(240.0);
            assert_eq!(frame(&mut ctx, &[], password, true), (true, false));
            assert_eq!(ctx.keyboard_cover(), 240.0);
            // Closed with Back, OK brings it up again.
            ctx.set_system_cover(0.0);
            assert_eq!(frame(&mut ctx, &[], password, true), (false, false));
            assert_eq!(frame(&mut ctx, &enter, password, true), (true, true));
            // Its "Done" closes it and does not open it again.
            ctx.system.done = true;
            assert_eq!(frame(&mut ctx, &enter, password, true), (false, false));
            // It leaves with the field.
            assert_eq!(frame(&mut ctx, &enter, password, true), (true, true));
            frame(&mut ctx, &[], password, false);
            assert!(!frame(&mut ctx, &[], password, false).0);
        }
        // Without a field, as for the digits of a code.
        ctx.open_remote_keyboard();
        assert!(frame(&mut ctx, &[], false, false).0);
        ctx.close_remote_keyboard();
        assert!(!frame(&mut ctx, &[], false, false).0);
    }

    #[test]
    fn a_finger_types_on_the_keyboard_on_the_screen() {
        let mut ctx = Context::new();
        ctx.screen_keyboard = true;
        ctx.open_remote_keyboard();
        let mut time = 0.0;
        let mut step = |ctx: &mut Context, events: &[Event]| {
            time += 1.0 / 60.0;
            ctx.begin_frame(vec2(390.0, 800.0), 2.0, time, events);
            let typed = ctx.input.text.clone();
            let pressed = ctx.input.pressed;
            ctx.end_frame();
            (typed, pressed)
        };
        // The first frame puts it on the screen.
        step(&mut ctx, &[]);
        let panel = ctx.keyboard.as_ref().and_then(|board| board.panel).unwrap();
        // The second key of the second row, "w".
        let at = vec2(panel.min.x + panel.width() * 0.15, panel.min.y + panel.height() * 0.3);
        let tap = [Event::PointerMoved(at), Event::TouchDown, Event::PointerUp, Event::PointerLeft];
        // Typed, and the widgets below see no press.
        assert_eq!(step(&mut ctx, &tap), ("w".into(), false));
    }
}
