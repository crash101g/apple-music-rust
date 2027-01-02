//! The window hidden behind the icon next to the clock, and its settings.

use rust_glass::prelude::*;

use super::settings::{group, switch};
use super::GlassApp;
use crate::lang::tr;
use crate::tray::{self, Order};
use crate::Message;

impl GlassApp {
    /// Runs on the thread of the window, also while it is hidden.
    pub(super) fn follow_tray(&mut self, ctx: &mut Context) {
        let (shown, orders) = tray::take();
        if let Some(shown) = shown {
            let leaving = shown.leaving;
            tray::apply(shown);
            // An update waits for the app to close, and a hidden window draws
            // no frame to do it.
            if leaving && tray::hidden() {
                ctx.close_window();
            }
        }
        for order in orders {
            match order {
                Order::Show => show(ctx),
                Order::Hide => self.hide(ctx),
                Order::Quit => {
                    tray::leave();
                    ctx.close_window();
                }
            }
        }
        // The icon is gone, and with it the way back.
        if tray::hidden() && !tray::there() {
            show(ctx);
        }
        tray::check_missing();
    }

    /// Hides the window in place of closing it, when that was chosen.
    pub(super) fn close_to_tray(&mut self, ctx: &mut Context) -> bool {
        let (chosen, ready) = {
            let app = self.app.lock();
            let ready = app.updater.status == crate::update::Status::Ready;
            (app.config().ui.close_to_tray, ready)
        };
        // Who closes a hidden window wants the app to end.
        let leaving = ready || tray::leaving() || tray::hidden();
        let hides = tray::hides(chosen, leaving, tray::there);
        if hides {
            self.hide(ctx);
        }
        hides
    }

    pub(super) fn minimise_to_tray(&mut self, ctx: &mut Context) {
        let chosen = self.app.lock().config().ui.minimise_to_tray;
        if tray::hides(chosen, tray::leaving(), tray::there) {
            self.hide(ctx);
        }
    }

    fn hide(&mut self, ctx: &mut Context) {
        if !self.leaves_before_hiding(ctx) {
            hide(ctx);
        }
    }

    /// Hides the window that had to leave the full screen first.
    pub(super) fn follow_hiding(&mut self, ctx: &mut Context) {
        // The icon can be gone in the meantime, and with it the way back.
        if self.hide_after_full_screen(ctx) && tray::there() {
            hide(ctx);
        }
    }

    pub(super) fn tray_settings(&mut self, ui: &mut Ui, config: &am_config::Config) {
        let (closed, minimised) = (config.ui.close_to_tray, config.ui.minimise_to_tray);
        group(ui, tr("Window"), |ui| {
            let missing = tray::missing().then(|| {
                tr(
                    "This desktop has no place for the icon next to the clock, so the window \
                    closes and is minimised as usual.",
                )
            });
            let text =
                tr("The music goes on, and the icon next to the clock brings the window back.");
            let text = missing.unwrap_or(text);
            if switch(ui, tr("Keep Running When Closed"), text, closed) {
                self.send(Message::SetTray {
                    closed: !closed,
                    minimised,
                });
            }
            let text = tr("Only the icon next to the clock stays when the window is minimised.");
            let text = missing.unwrap_or(text);
            if switch(ui, tr("Hide When Minimised"), text, minimised) {
                self.send(Message::SetTray {
                    closed,
                    minimised: !minimised,
                });
            }
        });
    }
}

fn hide(ctx: &mut Context) {
    tray::set_hidden(true);
    ctx.hide_window();
}

fn show(ctx: &mut Context) {
    tray::set_hidden(false);
    ctx.show_window();
}
