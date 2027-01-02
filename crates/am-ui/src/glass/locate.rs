//! Reveal the playing row using the same scroll and focus path as Tab.
//! Only a shortcut press searches the displayed tracks.
use super::{App, GlassApp, Message, Screen};
use am_core::Track;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::set_scroll_offset;

const KEY: Key = Key::Char('l');

fn requested(ctx: &Context) -> bool {
    ctx.input.preedit.is_none()
        && ctx.input.key_once(KEY)
        && ctx
            .input
            .keys
            .iter()
            .any(|&(key, held)| key == KEY && held.command && !held.shift && !held.alt)
}

fn position(tracks: &[Track], id: &str, queue: &[Track], current: usize) -> Option<usize> {
    let is_playing = |track: &Track| track.id.as_str() == id;
    let mut occurrences = tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| is_playing(track))
        .map(|(i, _)| i);
    let first = occurrences.next()?;
    // A playlist can have several copies. A filter hides the other songs,
    // but keeps the order of the copies in the queue.
    let Some(second) = occurrences.next() else {
        return Some(first);
    };
    if !queue.get(current).is_some_and(is_playing) {
        return Some(first);
    }
    if queue.len() == tracks.len() {
        if tracks.get(current).is_some_and(is_playing) {
            return Some(current);
        }
        if tracks
            .iter()
            .rev()
            .map(|t| &t.id)
            .eq(queue.iter().map(|t| &t.id))
        {
            return Some(tracks.len() - current - 1);
        }
    }
    let before = queue[..current].iter().filter(|t| is_playing(t)).count();
    match before {
        0 => Some(first),
        1 => Some(second),
        n => occurrences.nth(n - 2).or(Some(first)),
    }
}

pub(super) fn target(ctx: &Context, app: &App, tracks: &[Track]) -> Option<usize> {
    if !requested(ctx) || ctx.is_hidden() {
        return None;
    }
    let id = app.now.as_ref()?.id.as_str();
    position(tracks, id, &app.queue, app.queue_index)
}

// Use the row ID from this frame, never one from a previous filter or route.
pub(super) fn found(ctx: &mut Context, id: Id) {
    ctx.set(Id::new("playing-row"), (ctx.frame, id));
}

pub(super) fn queue_top(ui: &mut Ui, app: &App) {
    if app.screen == Screen::Queue
        && ui.ctx.try_get::<u64>(Id::new("playing-queue-top")) == Some(ui.ctx.frame)
    {
        set_scroll_offset(ui, "apple-music-page", Vec2::ZERO);
    }
}

impl GlassApp {
    pub(super) fn reveal_playing(&self, ctx: &mut Context) {
        if !requested(ctx)
            || ctx.popup_shown()
            || self.text_editing
            || self.big_player.open
            || self.track_drag.is_some()
            || ctx.dragged_id().is_some()
        {
            return;
        }
        let app = self.app.lock();
        if app.now.is_none() || app.video.open.is_some() {
            return;
        }
        ctx.input.take_key(KEY);
        if let Some((_, id)) = ctx
            .try_get::<(u64, Id)>(Id::new("playing-row"))
            .filter(|(frame, _)| *frame == ctx.frame)
        {
            ctx.move_focus_to(id);
        } else if app.screen == Screen::Queue {
            ctx.set(Id::new("playing-queue-top"), ctx.frame + 1);
            ctx.request_repaint();
        } else {
            // Leave filters untouched. Back returns to the same results.
            self.send(Message::Navigate(Screen::Queue));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::preview_tests::{preview_app, services, track};
    use crate::glass::AppTrait;
    use rust_glass::headless::Headless;
    use rust_glass::input::{Event, Modifiers};

    #[test]
    fn find_the_playing_occurrence_in_filtered_and_reversed_lists() {
        let queue = [track(3), track(4), track(1), track(4), track(2), track(0)];
        let id = queue[1].id.as_str();
        assert_eq!(position(&queue, id, &queue, 3), Some(3));
        assert_eq!(position(&[track(4), track(4)], id, &queue, 3), Some(1));
        let rev: Vec<_> = queue.iter().rev().cloned().collect();
        assert_eq!(position(&rev, id, &queue, 3), Some(2));
        assert_eq!(position(&[track(4)], id, &queue, usize::MAX), Some(0));
        assert_eq!(position(&[track(5)], id, &queue, 3), None);
    }

    fn keys() -> [Event; 3] {
        [
            Event::Modifiers(Modifiers {
                command: true,
                ..Default::default()
            }),
            Event::Key(KEY),
            Event::Modifiers(Modifiers::default()),
        ]
    }

    #[tokio::test]
    #[ignore = "requires a GPU; exercises a long list in the headless player"]
    async fn reveal_an_offscreen_song_without_restarting_playback() {
        let services = services().await;
        let mut app = preview_app(services.clone());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        {
            let mut state = app.app.lock();
            state.screen = Screen::Songs;
            state.library.tracks = (0..1852)
                .map(|i| Track {
                    title: format!("Song {i}"),
                    artwork: None,
                    ..track(i)
                })
                .collect();
            state.now = Some(state.library.tracks[1613].clone());
        }
        for (w, h, screen) in [
            (390, 844, Screen::Songs),
            (1280, 720, Screen::Playlist("p.example".into())),
            (390, 844, Screen::Album("example".into())),
        ] {
            {
                let mut state = app.app.lock();
                state.screen = screen.clone();
                if let Screen::Playlist(id) = screen {
                    state.detail_tracks = state.library.tracks.clone().into();
                    state.set_playlist_sort(
                        id,
                        crate::playlist_view::PlaylistSort {
                            descending: true,
                            ..Default::default()
                        },
                    );
                } else if matches!(screen, Screen::Album(_)) {
                    state.detail_tracks = state.library.tracks[1560..1660].to_vec().into();
                }
            }
            let mut host = Headless::new(w, h, 1.).unwrap();
            app.setup(&mut host.ctx);
            host.settle(&mut app, 0.4);
            host.step(&mut app, 1. / 60., &keys());
            host.settle(&mut app, 1.2);
            host.ctx.set_accessibility(true);
            host.step(&mut app, 1. / 60., &[]);
            let row = host
                .ctx
                .access_nodes()
                .iter()
                .find(|n| n.label == "Song 1613")
                .expect("playing row");
            assert!(
                host.ctx.shows_focus(row.id),
                "focus at {w} on {:?}",
                row.rect
            );
            assert!(
                row.rect.min.y >= 0.
                    && row.rect.max.y
                        < h as f32 - crate::theme::Metrics::new(w as f32, h as f32).bottom_inset,
                "{w} {:?}",
                row.rect
            );
            assert!(!std::iter::from_fn(|| rx.try_recv().ok()).any(|m| matches!(
                m,
                Message::PlayTracks { .. } | Message::TogglePlay | Message::Navigate(_)
            )));
        }
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_missing_row_uses_the_queue_but_never_while_typing() {
        let services = services().await;
        let mut app = preview_app(services.clone());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        let mut ctx = Context::new();
        ctx.begin_frame(vec2(1200., 800.), 1., 0., &keys());
        app.big_player.open = true;
        app.reveal_playing(&mut ctx);
        assert!(rx.try_recv().is_err());
        app.big_player.open = false;
        app.text_editing = true;
        app.reveal_playing(&mut ctx);
        assert!(rx.try_recv().is_err());
        app.text_editing = false;
        app.reveal_playing(&mut ctx);
        assert!(matches!(
            rx.try_recv(),
            Ok(Message::Navigate(Screen::Queue))
        ));
        app.reveal_playing(&mut ctx);
        assert!(rx.try_recv().is_err());
        ctx.end_frame();
        services.engine.shutdown();
    }
}
