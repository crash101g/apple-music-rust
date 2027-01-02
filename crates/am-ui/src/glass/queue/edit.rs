//! Undo and Redo stay in fixed places until the queue changes.
use super::{queue_focus, GlassApp, Message};
use crate::{lang::tr, queue::EditCommand};
use rust_glass::{accessibility::Role, input::Key, prelude::*, Tilt};

const VISIBLE: &str = "visible-queue-edit";

impl GlassApp {
    pub(in crate::glass) fn queue_edit_button(
        &self,
        ui: &mut Ui,
        command: Option<EditCommand>,
        redo: bool,
        area: Rect,
        tilt: Option<Tilt>,
        shown: f32,
    ) {
        let id = ui.make_id(("queue-edit", redo));
        let hit = tilt.map_or(area, |plane| plane.bounds(area));
        // Ignore the page behind the immersive player and an outgoing pane.
        let active = command.is_some() && self.big_player.open == tilt.is_some() && shown > 0.5;
        let response = ui.add_enabled(active, |ui| {
            let response = ui.interact(id, hit, Sense::Click);
            queue_focus(ui, id);
            response
        });
        let label = if redo {
            tr("Redo Queue Edit")
        } else {
            tr("Undo Queue Edit")
        };
        if let Some(node) = ui.access(id, Role::Button, hit) {
            node.label(label);
            node.disabled |= !active;
        }
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            tooltip(ui.ctx, id, hit, label);
        }
        if let Some(command) = command.filter(|_| active) {
            // A previous frame or a hidden tab must never claim an editor's shortcuts.
            if ui.enabled && !ui.ctx.is_hidden() {
                ui.ctx
                    .set(Id::new(VISIBLE).with(redo), (ui.ctx.frame, command));
            }
            let press = id.with("pressed");
            if response.pressed {
                ui.ctx.set(press, command);
            }
            if response.clicked() && (!response.released || ui.ctx.try_get(press) == Some(command))
            {
                self.send(Message::QueueEdit(command));
            }
        }
        let ink = if tilt.is_some() {
            Color::WHITE
        } else {
            crate::song_tone::text(ui.surface.text_color())
        };
        let wash = if response.held {
            0.24
        } else if response.hovered {
            0.16
        } else {
            0.1
        };
        let mut painter = ui.painter();
        if tilt.is_some() {
            painter.tilt = tilt;
            painter.clip = Rect::EVERYTHING;
            painter.fill(area, Corner::Capsule, Color::black(0.3 * shown));
        }
        painter.fill(area, Corner::Capsule, ink.alpha(wash * shown));
        // Mirror a return arrow about the centre without moving its hit area.
        let scale = area.height() / 26.0;
        let direction = if redo { -1.0 } else { 1.0 };
        let point = |x, y| area.center() + vec2(x * direction, y) * scale;
        let ink = ink.fade(if command.is_some() {
            shown
        } else {
            0.32 * shown
        });
        let weight = scale * 1.8;
        let tip = point(-6.0, -3.0);
        for end in [point(-2.5, -6.5), point(-2.5, 0.5), point(1.5, -3.0)] {
            painter.line(tip, end, weight, ink);
        }
        painter.arc(
            point(1.5, 1.5),
            4.5 * scale,
            weight,
            -direction * std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
            ink,
            ink,
        );
        painter.line(point(1.5, 6.0), point(-1.0, 6.0), weight, ink);
        ui.focus_ring(id, hit, Corner::Capsule);
    }

    pub(in crate::glass) fn queue_edit_shortcut(&self, ctx: &mut Context) {
        if ctx.input.keys.is_empty()
            || self.text_editing
            || ctx.popup_shown()
            || self.track_drag.is_some()
            || self.queue_sidebar.carrying()
            || ctx.dragged_id().is_some()
        {
            return;
        }
        for redo in [false, true] {
            if let Some((_, command)) = ctx
                .try_get::<(u64, EditCommand)>(Id::new(VISIBLE).with(redo))
                .filter(|(frame, _)| *frame == ctx.frame)
            {
                if take_shortcut(ctx, redo) {
                    self.send(Message::QueueEdit(command));
                    break;
                }
            }
        }
    }
}

fn take_shortcut(ctx: &mut Context, redo: bool) -> bool {
    if ctx.input.preedit.is_some() {
        return false;
    }
    let Some(&(key, _)) = ctx.input.keys.iter().find(|(key, held)| {
        held.command
            && !held.alt
            && match key {
                Key::Char('z') => held.shift == redo,
                Key::Char('y') => !cfg!(target_os = "macos") && !held.shift && redo,
                _ => false,
            }
    }) else {
        return false;
    };
    let fresh = ctx.input.key_once(key);
    ctx.input.take_key(key);
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::input::{Event, Modifiers};

    #[test]
    fn queue_edit_uses_key_down_modifiers_and_never_repeats() {
        let mut ctx = Context::new();
        let z = Key::Char('z');
        let command = Modifiers {
            command: true,
            ..Default::default()
        };
        let size = vec2(320.0, 200.0);
        ctx.begin_frame(
            size,
            1.0,
            0.0,
            &[
                Event::Modifiers(command),
                Event::Key(z),
                Event::Modifiers(Modifiers::default()),
            ],
        );
        assert!(!take_shortcut(&mut ctx, true));
        assert!(take_shortcut(&mut ctx, false));
        assert!(!ctx.input.key(z));
        ctx.end_frame();
        ctx.begin_frame(
            size,
            1.0,
            0.1,
            &[Event::Modifiers(command), Event::KeyRepeat(z)],
        );
        assert!(!take_shortcut(&mut ctx, false));
        ctx.end_frame();
        ctx.begin_frame(
            size,
            1.0,
            0.2,
            &[
                Event::Modifiers(Modifiers {
                    shift: true,
                    ..command
                }),
                Event::Key(z),
            ],
        );
        assert!(take_shortcut(&mut ctx, true));
        ctx.end_frame();
        ctx.begin_frame(
            size,
            1.0,
            0.3,
            &[
                Event::Modifiers(command),
                Event::Preedit("a".into(), None),
                Event::Key(z),
            ],
        );
        assert!(!take_shortcut(&mut ctx, false));
        assert!(ctx.input.key(z));
        ctx.end_frame();
    }
}
