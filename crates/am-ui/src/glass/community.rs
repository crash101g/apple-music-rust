//! The Discord server of the app: where it is offered and how it looks.

use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

use super::GlassApp;
use crate::glyphs::Glyph;
use crate::lang::tr;
use crate::{App, Message, UpdateMessage};

pub(super) const SERVER: &str = "https://discord.gg/cckAG9cT9R";

const BLURPLE: Color = Color::hex(0x5865F2);

/// Discord's own mark.
const MARK: Glyph = Glyph::new(
    "discord",
    (24.0, 24.0),
    "M20.317 4.3698a19.7913 19.7913 0 0 0 -4.8851 -1.5152a.0741 .0741 0 0 0 -.0785 .0371c-.211 .3753 -.4447 .8648 -.6083 1.2495c-1.8447 -.2762 -3.68 -.2762 -5.4868 0c-.1636 -.3933 -.4058 -.8742 -.6177 -1.2495a.077 .077 0 0 0 -.0785 -.037a19.7363 19.7363 0 0 0 -4.8852 1.515a.0699 .0699 0 0 0 -.0321 .0277C.5334 9.0458 -.319 13.5799 .0992 18.0578a.0824 .0824 0 0 0 .0312 .0561c2.0528 1.5076 4.0413 2.4228 5.9929 3.0294a.0777 .0777 0 0 0 .0842 -.0276c.4616 -.6304 .8731 -1.2952 1.226 -1.9942a.076 .076 0 0 0 -.0416 -.1057c-.6528 -.2476 -1.2743 -.5495 -1.8722 -.8923a.077 .077 0 0 1 -.0076 -.1277c.1258 -.0943 .2517 -.1923 .3718 -.2914a.0743 .0743 0 0 1 .0776 -.0105c3.9278 1.7933 8.18 1.7933 12.0614 0a.0739 .0739 0 0 1 .0785 .0095c.1202 .099 .246 .1981 .3728 .2924a.077 .077 0 0 1 -.0066 .1276a12.2986 12.2986 0 0 1 -1.873 .8914a.0766 .0766 0 0 0 -.0407 .1067c.3604 .698 .7719 1.3628 1.225 1.9932a.076 .076 0 0 0 .0842 .0286c1.961 -.6067 3.9495 -1.5219 6.0023 -3.0294a.077 .077 0 0 0 .0313 -.0552c.5004 -5.177 -.8382 -9.6739 -3.5485 -13.6604a.061 .061 0 0 0 -.0312 -.0286zM8.02 15.3312c-1.1825 0 -2.1569 -1.0857 -2.1569 -2.419c0 -1.3332 .9555 -2.4189 2.157 -2.4189c1.2108 0 2.1757 1.0952 2.1568 2.419c0 1.3332 -.9555 2.4189 -2.1569 2.4189zm7.9748 0c-1.1825 0 -2.1569 -1.0857 -2.1569 -2.419c0 -1.3332 .9554 -2.4189 2.1569 -2.4189c1.2108 0 2.1757 1.0952 2.1568 2.419c0 1.3332 -.946 2.4189 -2.1568 2.4189Z",
);

/// A large panel in Discord's colour that leads to the server, with a white
/// button in it. All of it can be pressed.
pub(super) fn card(ui: &mut Ui) -> bool {
    const PAD: f32 = 18.0;
    const MARK_SIDE: f32 = 46.0;
    const BUTTON: f32 = 40.0;
    let width = ui.available_width();
    let words = width - PAD * 3.0 - MARK_SIDE;
    let title = TextStyle::new(20.0).weight(Weight::Bold).wrap(words);
    let title = ui.layout_text(tr("Join our Discord server"), &title);
    let text = TextStyle::new(14.0).wrap(words);
    let text = ui.layout_text(
        tr("News, help and ideas, together with those who make the app."),
        &text,
    );
    let told = (title.size.y + 4.0 + text.size.y).max(MARK_SIDE);
    let height = told + BUTTON + PAD * 3.0;
    let response = ui.allocate_response(vec2(width, height), Sense::Click);
    if let Some(node) = ui.access(response.id, Role::Button, response.rect) {
        node.label = tr("Join our Discord server").into();
    }
    ui.ctx.focusable(response.id);
    let area = response.rect;
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let color = BLURPLE.lerp(Color::WHITE, if response.hovered { 0.12 } else { 0.0 });
    let style = TextStyle::new(16.0).weight(Weight::Bold);
    let join = ui.layout_text(tr("Join"), &style);
    let left = area.min.x + PAD * 2.0 + MARK_SIDE;
    let top = area.min.y + PAD + (told - title.size.y - 4.0 - text.size.y) * 0.5;
    let button = rect(
        area.min.x + PAD,
        area.max.y - PAD - BUTTON,
        width - PAD * 2.0,
        BUTTON,
    );
    let mut p = ui.painter();
    p.fill(area, 22.0, color);
    if response.focused {
        p.stroke(area.shrink(2.0), 20.0, 2.0, Color::WHITE);
    }
    p.text(vec2(left, top), &title, Color::WHITE);
    let under = vec2(left, top + title.size.y + 4.0);
    p.text(under, &text, Color::WHITE.alpha(0.9));
    p.fill(button, Corner::Capsule, Color::WHITE);
    p.text(button.center() - join.size * 0.5, &join, BLURPLE);
    let mark = vec2(
        area.min.x + PAD,
        area.min.y + PAD + (told - MARK_SIDE) * 0.5,
    );
    MARK.draw(ui, mark, MARK_SIDE, Color::WHITE);
    response.clicked()
}

impl GlassApp {
    /// Tells once that there is a server. Returns true while it is on screen.
    pub(super) fn draw_invite(&mut self, ctx: &mut Context, app: &App) -> bool {
        // Never over the first start, a video or a question.
        // A TV has no browser to open it in.
        if ctx.remote
            || !app.updater.invite
            || app.updater.asking
            || app.data_move.is_some()
            || self.welcome.shown
            || self.video.on_screen()
        {
            return false;
        }
        let mut open = true;
        let mut join = None;
        let width = 380.0_f32.min(ctx.screen.width() - 24.0);
        modal(ctx, Id::new("discord-invite"), &mut open, width, |ui| {
            ui.align = Align::Center;
            ui.subheading(tr("We’re on Discord!"));
            ui.space(6.0);
            if card(ui) {
                join = Some(true);
            }
            ui.space(6.0);
            let width = ui.available_width();
            if ui.add(Button::new(tr("Not Now")).width(width)).clicked() {
                join = Some(false);
            }
        });
        if let Some(join) = join.or((!open).then_some(false)) {
            self.send(Message::Update(UpdateMessage::InviteAnswered));
            if join {
                self.send(Message::OpenLink(SERVER.into()));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::glass::preview_tests::{preview_app, save_preview, services};
    use crate::lang::tr;
    use crate::{Message, UpdateMessage};
    use rust_glass::headless::Headless;
    use rust_glass::input::Event;
    use rust_glass::prelude::*;

    #[tokio::test]
    #[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
    async fn the_server_is_announced_once_and_beside_an_update() {
        for (w, h) in [(1280, 800), (390, 700)] {
            let services = services().await;
            let mut app = preview_app(services.clone());
            let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
            app.input = input;
            let mut host = Headless::new(w, h, 1.0).expect("GPU headless renderer");
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            app.app.lock().updater.invite = true;
            host.settle(&mut app, 0.8);
            save_preview(&host, w, h, &format!("discord-announced-{w}"));
            let nodes = host.ctx.access_nodes();
            let node = nodes
                .iter()
                .find(|node| node.label == tr("Join our Discord server"))
                .expect("the card");
            let at = node.rect.center();
            while sent.try_recv().is_ok() {}
            for event in [
                Event::PointerMoved(at),
                Event::PointerDown,
                Event::PointerUp,
            ] {
                host.step(&mut app, 1.0 / 60.0, &[event]);
            }
            let (mut read, mut opened) = (false, false);
            while let Ok(message) = sent.try_recv() {
                match message {
                    Message::Update(UpdateMessage::InviteAnswered) => read = true,
                    Message::OpenLink(link) => opened = link == super::SERVER,
                    _ => {}
                }
            }
            assert!(read && opened);

            let folder = services.paths.data_dir.clone();
            std::fs::create_dir_all(&folder).expect("the folder of the test");
            let _ = std::fs::remove_file(folder.join("discord-announced"));
            let _ = app.app.lock().update_updater(UpdateMessage::InviteAnswered);
            assert!(!crate::update::invite_due(&folder), "it comes once");
            app.app.lock().updater.offer_for_preview();
            host.settle(&mut app, 0.8);
            save_preview(&host, w, h, &format!("discord-update-{w}"));
            services.engine.shutdown();
        }
    }
}
