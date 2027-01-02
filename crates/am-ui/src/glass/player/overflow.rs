//! Controls that left the compact bar when the window got narrower.
use super::*;

pub(super) fn menu(
    ui: &mut Ui,
    chosen: PlayerButtons,
    shown: PlayerButtons,
    mut draw: impl FnMut(&mut Ui, Id),
) {
    let menu = ui.make_id("player-overflow");
    let open = ui.ctx.popup_open(menu);
    let button = disclosure(ui, tr("Player Controls"), Icon::Ellipsis, open);
    // A resize must not put a different command under a held pointer.
    let previous = menu.with("layout");
    let layout = (chosen, shown);
    if button.clicked {
        ui.ctx.set(previous, layout);
        ui.ctx.toggle_popup(menu);
    } else if open && ui.ctx.get::<(PlayerButtons, PlayerButtons)>(previous) != layout {
        ui.ctx.set_popup(menu, false);
    }
    let width = (ui.ctx.screen.width() - 32.).min(312.);
    popup(ui.ctx, menu, button.rect, width, |ui| {
        let room = (ui.ctx.screen.height() - 64.).max(120.);
        ScrollArea::new()
            .id("compact-actions")
            .max_height(room)
            .show(ui, |ui| draw(ui, menu));
    });
}

impl GlassApp {
    pub(super) fn other_buttons(
        &mut self,
        ui: &mut Ui,
        app: &App,
        menu: Id,
        chosen: PlayerButtons,
        shown: PlayerButtons,
    ) {
        let mut close = false;
        if chosen.queue && !shown.queue {
            let open = self.queue_sidebar.visible() || app.screen == Screen::Queue;
            if ui
                .add(MenuItem::new(tr("Queue")).icon(Icon::Layers).checked(open))
                .clicked()
            {
                self.toggle_queue(app);
                close = true;
            }
        }
        if chosen.lyrics && !shown.lyrics {
            let enabled = app.lyrics_available();
            let lyrics = MenuItem::new(tr("Lyrics"))
                .icon(Icon::Mic)
                .checked(app.screen == Lyrics);
            if ui.add_enabled(enabled, |ui| ui.add(lyrics)).clicked() && enabled {
                self.toggle_lyrics(app);
                close = true;
            }
        }
        if chosen.favourite && !shown.favourite {
            let (track, _, label) = favourite_action(app);
            let item = MenuItem::new(label).icon(Icon::Heart);
            if ui.add_enabled(track.is_some(), |ui| ui.add(item)).clicked() {
                if let Some(song) = track {
                    self.send(Message::ToggleFavourite(Box::new(song.clone())));
                    close = true;
                }
            }
        }
        if chosen.previous && !shown.previous {
            let previous = MenuItem::new(tr("Previous")).icon(Icon::Backward);
            if ui
                .add_enabled(app.now.is_some(), |ui| ui.add(previous))
                .clicked()
                && app.now.is_some()
            {
                self.send(Message::Previous);
                close = true;
            }
        }
        if chosen.shuffle
            && !shown.shuffle
            && ui
                .add(MenuItem::new(tr("Shuffle")).checked(app.shuffle))
                .clicked()
        {
            self.send(Message::ToggleShuffle);
        }
        if chosen.repeat && !shown.repeat {
            let on = app.repeat != Repeat::Off;
            let label = if on { app.repeat.label() } else { tr("Repeat") };
            if ui.add(MenuItem::new(label).checked(on)).clicked() {
                self.send(Message::CycleRepeat);
            }
        }

        if chosen.volume && !shown.volume {
            let width = ui.available_width() - 44.;
            ui.horizontal_centered(|ui| self.volume_bar(ui, app, width));
            #[cfg(target_os = "android")]
            panel(ui, "AirPlay", Icon::Window, |ui| {
                self.airplay_speakers(ui, app)
            });
        }
        if chosen.quality && !shown.quality {
            ui.add_enabled(app.path.source.is_some(), |ui| {
                panel(ui, tr("Audio Quality"), Icon::Info, |ui| {
                    self.quality_menu(ui, app, menu)
                });
            });
        }
        if chosen.effects && !shown.effects {
            ui.add_enabled(app.now.is_some(), |ui| {
                panel(ui, tr("Audio Effects"), Icon::Sliders, |ui| {
                    self.effects_menu(ui, app, menu)
                });
            });
        }
        if chosen.connect && !shown.connect {
            panel(ui, tr("Other Devices"), Icon::Window, |ui| {
                self.connect_panel(ui, app, menu)
            });
        }
        if close {
            ui.ctx.set_popup(menu, false);
        }
    }
}

fn panel(ui: &mut Ui, label: &'static str, icon: Icon, draw: impl FnOnce(&mut Ui)) {
    let room = (ui.ctx.screen.height() - 112.).max(100.);
    MenuItem::new(label).icon(icon).submenu(ui, |ui| {
        ScrollArea::new().id(label).max_height(room).show(ui, draw);
    });
}

#[test]
fn resizing_cannot_activate_a_different_item() {
    use rust_glass::accessibility::{Action, Role};
    use rust_glass::input::{Event, Key};

    let mut ctx = Context::new();
    ctx.set_accessibility(true);
    ctx.theme.reduce_motion = true;
    let chosen = PlayerButtons::default();
    let draw = |ctx: &mut Context, width, events: &[Event]| {
        ctx.begin_frame(vec2(width, 520.), 1.25, ctx.time + 0.02, events);
        let (shown, _) = controls::narrow(chosen, width - 56.);
        let area = rect(width - 64., 400., CONTROL, CONTROL);
        region(ctx, "test-controls", area, |ui| {
            menu(ui, chosen, shown, |ui, _| {
                let name = if shown.queue { "Effects" } else { "Queue" };
                assert!(!ui.add(MenuItem::new(name)).clicked());
            });
        });
        ctx.end_frame();
    };
    draw(&mut ctx, 390., &[]);
    let button = ctx
        .access_nodes()
        .iter()
        .find(|n| n.role == Role::Button)
        .unwrap()
        .id;
    ctx.move_focus_to(button);
    draw(&mut ctx, 390., &[Event::Key(Key::Enter)]);
    for _ in 0..5 {
        draw(&mut ctx, 390., &[]);
    }
    let item = ctx
        .access_nodes()
        .iter()
        .find(|n| n.label == "Queue" && n.focusable)
        .unwrap()
        .id;
    draw(&mut ctx, 530., &[Event::Access(item, Action::Click)]);
    for _ in 0..8 {
        draw(&mut ctx, 530., &[]);
    }
    assert!(ctx
        .access_nodes()
        .iter()
        .any(|n| n.id == button && n.expanded == Some(false)));
    assert!(!ctx
        .access_nodes()
        .iter()
        .any(|n| n.role == Role::MenuItem && n.focusable));
}
