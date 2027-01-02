//! Optional action at the trailing edge of a song row. Clicking the rest
//! of the row plays it exactly as before.
use super::GlassApp;
use crate::lang::tr;
use crate::{App, Message};
use am_config::SongButton;
use am_core::Track;
use rust_glass::{accessibility::Role, prelude::*};

impl App {
    pub(crate) fn song_button(&self) -> SongButton {
        if self.now.is_none() || self.library_link.blocked() {
            return SongButton::Play;
        }
        self.services.config.lock().ui.song_button
    }
}

pub(super) fn available(mode: SongButton, song: &Track) -> bool {
    mode != SongButton::Play
        && crate::queue::playable(song)
        && !am_applemusic::radio::is_radio(song.id.as_str())
}

impl GlassApp {
    pub(super) fn queue_button(
        &self,
        ui: &mut Ui,
        row: &mut Response,
        track: &Track,
        mode: SongButton,
        area: Rect,
        ink: Color,
    ) {
        let label = if mode == SongButton::Next {
            tr("Play Next")
        } else {
            tr("Play Last")
        };
        let id = row.id.with("queue-song");
        let response = ui.interact(id, area, Sense::Click);
        if let Some(node) = ui.access(id, Role::Button, area) {
            node.label(format!("{label}, {}", track.title));
        }
        ui.focusable(id);
        let center = area.center();
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            tooltip(ui.ctx, id, area, label);
        }
        ui.focus_ring(id, area.shrink(2.0), Corner::Capsule);
        row.secondary_clicked |= response.secondary_clicked;
        if ui.ctx.shows_focus(id) {
            // The first press activates the button. Don't pass key repeats to the player.
            ui.ctx.input.take_key(rust_glass::input::Key::Space);
        }
        if response.clicked() {
            self.send(if mode == SongButton::Next {
                Message::QueueAddFirst(track.clone())
            } else {
                Message::QueueAdd(vec![track.clone()])
            });
        }
        // A screen reader can reach rows outside the viewport.
        if !area.intersects(&ui.clip) {
            return;
        }
        let hover = ui
            .ctx
            .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
        if hover > 0.0 {
            ui.painter()
                .fill(area.shrink(3.0), Corner::Capsule, ink.alpha(0.1 * hover));
        }
        let color = ink.fade(if response.held {
            0.55
        } else {
            0.78 + 0.22 * hover
        });
        // Keep the plus at the end where the song will be inserted.
        let direction = if mode == SongButton::Next { -1.0 } else { 1.0 };
        let mut painter = ui.painter();
        for (y, length) in [(-6., 17.), (0., 9.), (6., 9.)] {
            painter.fill(
                rect(center.x - 9., center.y + direction * y - 0.85, length, 1.7),
                Corner::Capsule,
                color,
            );
        }
        painter.icon(center + vec2(6., direction * 3.), 14., Icon::Plus, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::preview_tests::{preview_app, save_preview, services, track};
    use crate::Screen;
    use rust_glass::{
        headless::Headless,
        input::{Event, Key},
        App as _,
    };

    #[tokio::test]
    async fn the_choice_applies_only_to_queueable_songs_during_playback() {
        let services = services().await;
        let app = preview_app(services.clone());
        let mut state = app.app.lock();
        state.trust_library();
        assert_eq!(state.song_button(), SongButton::Play);
        let _ = state.update(Message::SetSongButton(SongButton::Next));
        let mut song = track(1);
        assert!(available(state.song_button(), &song));
        song.info.unavailable = true;
        assert!(!available(state.song_button(), &song));
        song.info.unavailable = false;
        song.id = am_core::Id::new("ra.sample");
        assert!(!available(state.song_button(), &song));
        state.now = None;
        assert_eq!(state.song_button(), SongButton::Play);
        drop(state);
        services.engine.shutdown();
    }

    #[tokio::test]
    #[ignore = "requires a GPU; checks touch, mouse and keyboard input without playback"]
    async fn adding_from_the_row_does_not_also_play_it() {
        let services = services().await;
        for (width, height, mode, label) in [
            (390, 844, SongButton::Next, tr("Play Next")),
            (1280, 900, SongButton::Last, tr("Play Last")),
        ] {
            let mut app = preview_app(services.clone());
            let (tx, mut sent) = tokio::sync::mpsc::unbounded_channel();
            app.input = tx;
            let song = track(1);
            {
                let mut state = app.app.lock();
                state.trust_library();
                state.services.config.lock().ui.song_button = mode;
                state.library.tracks[3].info.unavailable = true;
                state.queue = vec![track(0), track(2)];
                state.queue_index = 0;
                state.screen = if width < 400 {
                    Screen::Songs
                } else {
                    state.detail_tracks = state.library.tracks.clone().into();
                    state.detail_title = "Chromatic Studies".into();
                    Screen::Album("album-0".into())
                };
            }
            let mut host = Headless::new(width, height, 1.).unwrap();
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            host.settle(&mut app, 0.4);
            save_preview(&host, width, height, &format!("song-button-{width}"));
            let nodes = host.ctx.access_nodes();
            let action = nodes
                .iter()
                .find(|n| n.label == format!("{label}, {}", song.title))
                .unwrap();
            let at = action.rect.center();
            let id = action.id;
            let row = nodes.iter().find(|n| n.label == song.title).unwrap().rect;
            assert!(!nodes
                .iter()
                .any(|n| n.label == format!("{label}, {}", track(3).title)));
            let mut messages = |app: &mut GlassApp, host: &mut Headless, events: &[Event]| {
                for event in events {
                    host.step(app, 1. / 60., std::slice::from_ref(event));
                }
                std::iter::from_fn(|| sent.try_recv().ok())
                    .filter(|m| {
                        matches!(
                            m,
                            Message::QueueAddFirst(_)
                                | Message::QueueAdd(_)
                                | Message::PlayTracks { .. }
                                | Message::KeysPressed(_)
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let check = |msgs: Vec<Message>| match mode {
                SongButton::Next => {
                    assert!(
                        matches!(msgs.as_slice(), [Message::QueueAddFirst(t)] if t.id == song.id)
                    )
                }
                SongButton::Last => assert!(
                    matches!(msgs.as_slice(), [Message::QueueAdd(ts)] if ts.len() == 1 && ts[0].id == song.id)
                ),
                _ => unreachable!(),
            };
            check(messages(
                &mut app,
                &mut host,
                &[
                    Event::PointerMoved(at),
                    if width < 400 {
                        Event::TouchDown
                    } else {
                        Event::PointerDown
                    },
                    Event::PointerUp,
                ],
            ));
            host.ctx.move_focus_to(id);
            check(messages(&mut app, &mut host, &[Event::Key(Key::Space)]));
            assert!(
                messages(&mut app, &mut host, &[Event::KeyRepeat(Key::Space)]).is_empty(),
                "holding Space must not toggle playback or keep adding songs"
            );
            check(messages(&mut app, &mut host, &[Event::Key(Key::Enter)]));
            let play = messages(
                &mut app,
                &mut host,
                &[
                    Event::PointerMoved(row.center()),
                    Event::PointerDown,
                    Event::PointerUp,
                ],
            );
            assert!(matches!(
                play.as_slice(),
                [Message::PlayTracks { start: 1, .. }]
            ));
        }
        services.engine.shutdown();
    }
}
