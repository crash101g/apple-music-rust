//! Match completed clicks to the same song and row, including duplicate songs.
//! The window host already handles pointer distance, timing and cancellation.
use crate::App;
use rust_glass::prelude::*;

#[derive(Clone, Copy, Default)]
struct Clicks {
    previous: Option<Id>,
    pressed: Option<(Id, bool)>,
}

impl Clicks {
    fn press(&mut self, id: Id, double: bool) {
        let previous = self.previous.take();
        self.pressed = Some((id, double && previous == Some(id)));
    }

    fn release(&mut self, id: Id, play_button: bool) -> bool {
        let Some((pressed, second)) = self.pressed.take() else {
            return false;
        };
        if pressed != id {
            return false;
        }
        if play_button || second {
            return true;
        }
        self.previous = Some(id);
        false
    }
}

/// Only a mouse click on the body of a row can require a second click.
/// Read the preference on input, never for every visible song on a frame.
pub(super) fn play(
    ui: &mut Ui,
    app: &App,
    row: &Response,
    track: &am_core::Track,
    has_play_button: bool,
) -> bool {
    if !(row.pressed || row.clicked()) || track.info.unavailable {
        return false;
    }
    if !app.services.config.lock().ui.double_click_songs || ui.ctx.input.touch {
        return row.clicked();
    }
    if row.clicked() && !row.released {
        // Keyboard or an accessibility action. Keep Space out of the global shortcut.
        if ui.ctx.shows_focus(row.id) {
            ui.ctx.input.take_key(rust_glass::input::Key::Space);
        }
        return true;
    }

    let key = Id::new("song-row-clicks");
    let id = row.id.with((
        &track.id,
        std::mem::discriminant(&app.screen),
        app.detail_generation,
    ));
    let mut clicks: Clicks = ui.ctx.get(key);
    if row.pressed {
        clicks.press(id, row.double_clicked);
    }
    let mut play = false;
    if row.clicked() {
        let icon = Rect::from_center_size(
            vec2(row.rect.max.x - 22.0, row.rect.center().y),
            Vec2::splat(42.0),
        );
        let direct = has_play_button
            && icon.contains(ui.ctx.input.press_origin)
            && row.pointer.is_some_and(|p| icon.contains(p));
        play = clicks.release(id, direct);
        if !play {
            ui.ctx.move_focus_to(row.id);
        }
    }
    ui.ctx.set(key, clicks);
    play
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_click_must_finish_on_the_same_song_and_row() {
        let first = Id::new("row").with("one");
        let changed = Id::new("row").with("two");
        let duplicate = Id::new("another row").with("one");
        let mut clicks = Clicks::default();
        clicks.press(first, false);
        assert!(!clicks.release(first, false));
        clicks.press(first, true);
        assert!(clicks.release(first, false));
        assert!(!clicks.release(first, false));

        for other in [changed, duplicate] {
            clicks.press(first, false);
            assert!(!clicks.release(first, false));
            clicks.press(other, true);
            assert!(!clicks.release(other, false));
        }
    }

    #[test]
    fn dragging_or_waiting_does_not_start_a_song_but_its_button_does() {
        let id = Id::new("song");
        let mut clicks = Clicks::default();
        clicks.press(id, false);
        // A drag has no completed click.
        clicks.press(id, true);
        assert!(!clicks.release(id, false));
        clicks.press(id, false);
        assert!(!clicks.release(id, false));
        clicks.press(id, true);
        assert!(!clicks.release(Id::new("replaced"), false));
        clicks.press(id, false);
        assert!(clicks.release(id, true));
    }
}
