//! The words of the song on the third line of the activity.
use am_applemusic::lyrics::{active_line, LyricLine};
use am_audio::Transport;
use am_config::DiscordConfig;

use crate::App;

/// Seconds without a word that count as a break. A shorter one would put the
/// album there for a moment, and Discord takes a change every few seconds only.
const BREAK: f64 = 5.0;
/// Seconds a line lasts when only its start is known, as in the immersive player.
const LINE: f64 = 6.0;

/// The words being sung now, or the last ones in a break if they are to stay.
pub(crate) fn sung_now<'a>(app: &'a App, settings: &DiscordConfig) -> Option<&'a str> {
    let on = settings.lyrics && app.transport == Transport::Playing;
    on.then(|| at(app.lyrics(), app.position_ms, settings.lyrics_in_breaks))?
}

fn at(lines: &[LyricLine], position_ms: u64, stay: bool) -> Option<&str> {
    let position = position_ms as f64 / 1000.0;
    // Words without a time all begin at zero.
    let timed = |line: &LyricLine| line.begin.max(line.end.unwrap_or(0.0)) > 0.0;
    let index = active_line(lines, position).filter(|_| lines.iter().any(timed))?;
    let line = &lines[index];
    if line.own {
        return None;
    }
    let next = lines
        .get(index + 1)
        .map_or(f64::INFINITY, |next| next.begin);
    let end = line.end.unwrap_or(next.min(line.begin + LINE));
    let sung = position < end || next - end < BREAK;
    let text = line.text.trim();
    ((sung || stay) && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(begin: f64, end: Option<f64>, text: &str) -> LyricLine {
        LyricLine {
            begin,
            end,
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn words_leave_in_a_break_unless_they_are_to_stay() {
        let lines = [
            line(10.0, Some(12.0), "one"),
            line(13.0, Some(15.0), " two "),
            line(40.0, Some(42.0), "three"),
        ];
        assert_eq!(at(&lines, 9_000, true), None);
        assert_eq!(at(&lines, 11_000, false), Some("one"));
        assert_eq!(at(&lines, 12_500, false), Some("one"));
        assert_eq!(at(&lines, 14_000, false), Some("two"));
        assert_eq!(at(&lines, 20_000, false), None);
        assert_eq!(at(&lines, 20_000, true), Some("two"));
        assert_eq!(at(&lines, 60_000, false), None);
    }

    #[test]
    fn a_line_with_only_a_start_is_shown_for_a_moment() {
        let lines = [
            line(0.0, None, "one"),
            line(2.0, None, "two"),
            line(20.0, None, "three"),
        ];
        assert_eq!(at(&lines, 1_000, false), Some("one"));
        assert_eq!(at(&lines, 3_000, false), Some("two"));
        assert_eq!(at(&lines, 9_000, false), None);
        assert_eq!(at(&lines, 9_000, true), Some("two"));
        assert_eq!(at(&lines, 21_000, false), Some("three"));
        assert_eq!(at(&lines, 27_000, false), None);
    }

    #[test]
    fn words_without_a_time_are_not_shown() {
        let lines = [line(0.0, None, "one"), line(0.0, None, "two")];
        assert_eq!(at(&lines, 5_000, true), None);
        assert_eq!(at(&[], 5_000, true), None);
    }

    #[test]
    fn words_typed_by_the_listener_are_never_shown() {
        let mut lines = [line(1.0, Some(4.0), "one"), line(4.0, Some(9.0), "two")];
        lines[1].own = true;
        assert_eq!(at(&lines, 2_000, true), Some("one"));
        assert_eq!(at(&lines, 5_000, true), None);
    }
}
