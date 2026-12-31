//! Keep the transport and song information readable on narrow windows.
use super::*;
use crate::glass::icons;
use crate::theme::colors;
use crate::Repeat;
use rust_glass::accessibility::Role;

const HIT: f32 = 44.0;

impl GlassApp {
    pub(super) fn narrow_immersive_controls(
        &mut self,
        ui: &mut Ui,
        app: &App,
        inner: Rect,
        show: am_config::PlayerButtons,
    ) {
        // Use the panel itself. A second inset and another cover would squeeze
        // the title to a few characters on a phone-sized window.
        let left = inner.min.x + 10.0;
        let y = inner.min.y + 2.0;
        let favourite = show.favourite && !app.on_radio();
        let margin = if favourite { HIT } else { 10.0 };
        let heart = rect(inner.max.x - margin, inner.min.y, HIT, HIT);
        let badge = if !show.quality {
            0.0
        } else if inner.width() >= 420.0 {
            76.0
        } else {
            32.0
        };
        let quality = rect(heart.min.x - badge, y + 4.0, badge, 32.0);
        let width = (quality.min.x - left - 6.0).max(1.0);
        let title = rect(left, y, width, 21.0);
        let credits = rect(left, y + 22.0, width, 18.0);
        // Read the full caption once, even as the visible text scrolls or
        // the cover gives way to lyrics.
        if ui.ctx.accessibility() {
            let id = ui.make_id("immersive-caption");
            let area = rect(left, y, width, credits.max.y - y);
            if let (Some(song), Some(node)) = (&app.now, ui.access(id, Role::Label, area)) {
                let label = [&song.title, &song.artist, &song.album]
                    .into_iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                node.label(label);
            }
        }
        let turn = self.follow_turn(ui.ctx, app);
        self.turning_titles(
            ui,
            [(title, 17.0), (credits, 14.0)],
            false,
            turn,
            |me, ui, [title, credits]| {
                me.title_line(ui, app, title, 17.0, false);
                me.credits_line(ui, app, "immersive-credits", credits, 14.0, false);
            },
        );
        if show.quality {
            self.sound_badge(ui, app, quality);
        }
        if favourite {
            self.favourite_button(ui, app, heart);
        }

        let right = inner.max.x - 10.0;
        self.timeline(ui, app, rect(left, inner.min.y + HIT, right - left, 28.0));

        let playing = app.transport == am_audio::Transport::Playing;
        let play = if playing {
            (&icons::PAUSE, tr("Pause"))
        } else {
            (&icons::PLAY, tr("Play"))
        };
        let shuffle = if app.shuffle {
            tr("Shuffle On")
        } else {
            tr("Shuffle")
        };
        let repeat = if app.repeat == Repeat::One {
            &icons::REPEAT_ONE
        } else {
            &icons::REPEAT
        };
        let controls = [
            (
                &icons::SHUFFLE,
                33.0,
                shuffle,
                app.shuffle,
                Message::ToggleShuffle,
            ),
            (
                &icons::PREVIOUS,
                36.0,
                tr("Previous"),
                false,
                Message::Previous,
            ),
            (play.0, 46.0, play.1, false, Message::TogglePlay),
            (&icons::NEXT, 36.0, tr("Next"), false, Message::Next),
            (
                repeat,
                33.0,
                app.repeat.label(),
                app.repeat != Repeat::Off,
                Message::CycleRepeat,
            ),
        ];
        let visible = [show.shuffle, show.previous, true, show.next, show.repeat];
        let gaps = visible.iter().filter(|v| **v).count() as f32 - 1.;
        let step = ((inner.width() - HIT - 8.0) / gaps.max(1.)).min(88.0);
        // Use the original index for focus and animation, and the visible
        // position for layout. Even a lone Play button stays centered.
        for (slot, (index, (icon, width, label, selected, message))) in controls
            .into_iter()
            .enumerate()
            .filter(|(i, _)| visible[*i])
            .enumerate()
        {
            let x = inner.center().x + (slot as f32 - gaps * 0.5) * step;
            let area = rect(x - HIT * 0.5, inner.max.y - HIT, HIT, HIT);
            let id = ui.make_id(("immersive-control", index));
            let response = ui.interact(id, area, Sense::Click);
            if let Some(node) = ui.access(id, Role::Button, area) {
                node.label(label);
            }
            ui.focusable(id);
            if response.hovered {
                ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
                tooltip(ui.ctx, id, area, label);
            }
            let hover = ui
                .ctx
                .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
            let pressed = ui
                .ctx
                .animate_bool(id.with("press"), response.held, Tuning::PRESS);
            if hover > 0.0 || pressed > 0.0 {
                let inset = if ui.ctx.theme.reduce_motion {
                    2.0
                } else {
                    2.0 + pressed * 2.0
                };
                let fill = ui.surface.fill_color().fade(0.8 * hover + 0.4 * pressed);
                ui.painter().fill(area.shrink(inset), Corner::Capsule, fill);
            }
            let color = if selected {
                song_tone::accent(colors::SYSTEM_BLUE)
            } else if index == 0 || index == 4 {
                ui.surface.secondary_color()
            } else {
                song_tone::text(ui.surface.text_color())
            };
            icon.draw_width(ui, area.center(), color.fade(1.0 - pressed * 0.2), width);
            ui.focus_ring(id, area.shrink(2.0), Corner::Capsule);
            if response.clicked() {
                if response.focused {
                    ui.ctx.input.take_key(rust_glass::input::Key::Space);
                }
                self.send(message);
            }
        }
    }
}
