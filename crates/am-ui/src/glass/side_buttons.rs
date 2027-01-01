//! What the back and forward buttons on the side of the mouse do.

use am_config::{MouseButtons, WheelSpeed};
use rust_glass::input::SideButton;
use rust_glass::prelude::*;

use super::settings::{choice, group, switch};
use super::GlassApp;
use crate::lang::tr;
use crate::video::VideoMsg;
use crate::Message;

/// What is on screen when a button is pressed.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scene {
    Page,
    /// The immersive player hides the page.
    Player,
    Video,
    /// A question, a menu or something being dragged comes first.
    Busy,
}

#[derive(Debug, PartialEq)]
enum Act {
    Back,
    Forward,
    ClosePlayer,
    CloseVideo,
    Previous,
    Next,
}

fn act(button: SideButton, setting: MouseButtons, scene: Scene) -> Option<Act> {
    use SideButton::{Back, Forward};
    match (setting, scene, button) {
        (MouseButtons::Off, ..) | (_, Scene::Busy, _) => None,
        (MouseButtons::Page, Scene::Page, Back) => Some(Act::Back),
        (MouseButtons::Page, Scene::Page, Forward) => Some(Act::Forward),
        (MouseButtons::Page, Scene::Player, Back) => Some(Act::ClosePlayer),
        (MouseButtons::Page, Scene::Video, Back) => Some(Act::CloseVideo),
        // The page behind them stays as it is.
        (MouseButtons::Page, Scene::Player | Scene::Video, Forward) => None,
        // A song would play over the video.
        (MouseButtons::Song, Scene::Video, _) => None,
        (MouseButtons::Song, _, Back) => Some(Act::Previous),
        (MouseButtons::Song, _, Forward) => Some(Act::Next),
    }
}

impl GlassApp {
    pub(super) fn follow_side_buttons(&mut self, ctx: &mut Context, scene: Scene) {
        let Some(button) = ctx.input.side else {
            return;
        };
        let busy = self.track_drag.is_some() || ctx.input.down || ctx.popup_shown();
        let scene = if busy { Scene::Busy } else { scene };
        let setting = self.app.lock().config().ui.mouse_buttons;
        match act(button, setting, scene) {
            Some(Act::Back) => self.send(Message::Back),
            Some(Act::Forward) => self.send(Message::Forward),
            Some(Act::ClosePlayer) => {
                self.big_player.open = false;
                ctx.request_repaint();
            }
            Some(Act::CloseVideo) => self.send(Message::Video(VideoMsg::Close)),
            Some(Act::Previous) => self.send(Message::Previous),
            Some(Act::Next) => self.send(Message::Next),
            None => {}
        }
    }

    pub(super) fn mouse_settings(
        &mut self,
        ui: &mut Ui,
        chosen: MouseButtons,
        speed: WheelSpeed,
        double_click: bool,
    ) {
        const CHOICES: [MouseButtons; 3] =
            [MouseButtons::Page, MouseButtons::Song, MouseButtons::Off];
        group(ui, "", |ui| {
            let labels = [tr("Change Page"), tr("Change Song"), tr("Off")];
            let on = CHOICES.iter().position(|choice| *choice == chosen);
            let text = tr("The buttons on the side of the mouse, for back and forward.");
            let on = on.unwrap_or(0);
            if let Some(index) = choice(ui, tr("Mouse Side Buttons"), text, on, &labels) {
                self.send(Message::SetMouseButtons(CHOICES[index]));
            }
            let speeds = [
                WheelSpeed::Half,
                WheelSpeed::Normal,
                WheelSpeed::Faster,
                WheelSpeed::Double,
            ];
            let picked = speeds.iter().position(|s| *s == speed).unwrap_or(1);
            if let Some(index) = choice(
                ui,
                tr("Mouse Wheel Speed"),
                tr("How far a single step of the wheel scrolls."),
                picked,
                &["50%", "100%", "150%", "200%"],
            ) {
                self.send(Message::SetWheelSpeed(speeds[index]));
            }
            if switch(
                ui,
                tr("Double-Click to Play Songs"),
                tr("Click once to select a song. You can still tap or use the Play button."),
                double_click,
            ) {
                self.send(Message::SetDoubleClickSongs(!double_click));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SideButton::{Back, Forward};

    #[test]
    fn the_buttons_turn_pages_or_songs() {
        let page = |button, scene| act(button, MouseButtons::Page, scene);
        assert_eq!(page(Back, Scene::Page), Some(Act::Back));
        assert_eq!(page(Forward, Scene::Page), Some(Act::Forward));
        assert_eq!(page(Back, Scene::Player), Some(Act::ClosePlayer));
        assert_eq!(page(Forward, Scene::Player), None);
        assert_eq!(page(Back, Scene::Video), Some(Act::CloseVideo));
        assert_eq!(page(Forward, Scene::Video), None);
        for scene in [Scene::Page, Scene::Player] {
            let song = |button| act(button, MouseButtons::Song, scene);
            assert_eq!(song(Back), Some(Act::Previous));
            assert_eq!(song(Forward), Some(Act::Next));
        }
    }

    #[tokio::test]
    #[ignore = "requires a GPU; checks the setting and per-window scale"]
    async fn wheel_speed_changes_on_the_next_frame_and_resets() {
        use crate::glass::{
            preview_tests::{preview_app, save_preview, services},
            AppTrait,
        };
        use crate::preferences::Page;
        use rust_glass::{headless::Headless, input::Event};
        let services = services().await;
        for (w, h) in [(390, 844), (1280, 800)] {
            let mut app = preview_app(services.clone());
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            app.input = tx;
            {
                let mut state = app.app.lock();
                state.screen = crate::Screen::Settings;
                state.preferences.page = Some(Page::Shortcuts);
                state.dark = w > 400;
            }
            let mut host = Headless::new(w, h, 1.).unwrap();
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            host.settle(&mut app, 0.7);
            assert_eq!(host.ctx.wheel_multiplier, 1.);
            let volume = app.app.lock().volume;
            for (name, factor) in [("200%", 2.), ("50%", 0.5), ("150%", 1.5)] {
                let target = host
                    .ctx
                    .access_nodes()
                    .iter()
                    .find(|n| n.label == name)
                    .unwrap()
                    .rect
                    .center();
                assert!(host.ctx.screen.contains(target));
                for event in [
                    Event::PointerMoved(target),
                    Event::PointerDown,
                    Event::PointerUp,
                ] {
                    host.step(&mut app, 1. / 60., &[event]);
                    while let Ok(message) = rx.try_recv() {
                        if let Message::SetWheelSpeed(_) = message {
                            drop(app.app.lock().dispatch(message));
                        }
                    }
                }
                host.settle(&mut app, 0.4);
                assert_eq!(host.ctx.wheel_multiplier, factor);
            }
            save_preview(&host, w, h, &format!("wheel-speed-{w}"));
            drop(
                app.app
                    .lock()
                    .dispatch(Message::ResetSettings(Page::Shortcuts)),
            );
            host.settle(&mut app, 0.4);
            assert_eq!(host.ctx.wheel_multiplier, 1.);
            assert_eq!(app.app.lock().volume, volume);
        }
        services.engine.shutdown();
    }

    #[test]
    fn nothing_happens_when_off_or_behind_a_question() {
        for button in [Back, Forward] {
            for scene in [Scene::Page, Scene::Player, Scene::Video, Scene::Busy] {
                assert_eq!(act(button, MouseButtons::Off, scene), None);
            }
            for setting in [MouseButtons::Page, MouseButtons::Song] {
                assert_eq!(act(button, setting, Scene::Busy), None);
            }
            assert_eq!(act(button, MouseButtons::Song, Scene::Video), None);
        }
    }
}
