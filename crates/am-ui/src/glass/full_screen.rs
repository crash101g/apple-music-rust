//! The full screen of the Mac, where the window has a space of its own. It is asked
//! for with the green button or the keyboard, and shared with the immersive player.

use std::time::{Duration, Instant};

use rust_glass::input::Key;
use rust_glass::prelude::*;

use super::GlassApp;

/// How long the system takes to bring the window back. Hiding it before leaves an
/// empty black space in its place.
pub(super) const LEAVING: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub(super) struct FullScreen {
    /// Chosen for the whole app, whatever the immersive player wants.
    chosen: bool,
    /// What the window was last told.
    told: bool,
    /// When the window can be hidden, after it was asked while it filled the screen.
    hides_at: Option<Instant>,
}

impl GlassApp {
    /// Whether the window fills the screen, for the app or for the player.
    pub(super) fn fills_screen(&self) -> bool {
        self.full_screen.chosen || self.big_player.fullscreen
    }

    pub(super) fn enter_full_screen(&mut self, ctx: &mut Context) {
        self.close_mini(ctx);
        self.full_screen.chosen = true;
        self.full_screen.hides_at = None;
        ctx.request_repaint();
    }

    /// Brings the window back, whoever made it fill the screen.
    pub(super) fn leave_full_screen(&mut self, ctx: &mut Context) {
        self.full_screen.chosen = false;
        self.big_player.immersive.screen.set(false);
        ctx.request_repaint();
    }

    /// Control, Command and F, as in the other apps of the Mac.
    pub(super) fn full_screen_key(&mut self, ctx: &mut Context) {
        let input = &mut ctx.input;
        let pressed = |(key, held): &(Key, rust_glass::input::Modifiers)| {
            *key == Key::Char('f') && held.command && held.ctrl && !held.alt && !held.shift
        };
        if !cfg!(target_os = "macos") || !input.keys.iter().any(pressed) {
            return;
        }
        let fresh = input.key_once(Key::Char('f'));
        // Taken also while it is held, or it would open the search.
        input.take_key(Key::Char('f'));
        if fresh && self.fills_screen() {
            self.leave_full_screen(ctx);
        } else if fresh {
            self.enter_full_screen(ctx);
        }
    }

    /// Tells the window when what is wanted changed. `player` is what the immersive
    /// player wants.
    pub(super) fn tell_full_screen(&mut self, ctx: &mut Context, player: bool) {
        let wanted = player || self.full_screen.chosen;
        if self.full_screen.told == wanted {
            return;
        }
        self.full_screen.told = wanted;
        if let Some(window) = self.window {
            window.set_fullscreen(wanted);
        }
        ctx.fullscreen_window(wanted);
    }

    /// Whether the window has to come back before it is hidden. It is then hidden by
    /// [`Self::hide_after_full_screen`].
    pub(super) fn leaves_before_hiding(&mut self, ctx: &mut Context) -> bool {
        if !cfg!(target_os = "macos") || !self.fills_screen() {
            return false;
        }
        self.leave_full_screen(ctx);
        self.full_screen.hides_at = Some(Instant::now() + LEAVING);
        true
    }

    /// True once, when the window is back and can be hidden.
    pub(super) fn hide_after_full_screen(&mut self, ctx: &mut Context) -> bool {
        let Some(at) = self.full_screen.hides_at else {
            return false;
        };
        let left = at.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return false;
        }
        self.full_screen.hides_at = None;
        true
    }
}
