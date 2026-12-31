//! Match exclusions against the submitted identity as well as the original
//! spelling. A change to cleanup must never undo an exclusion.

use serde::{Deserialize, Serialize};

use super::play::Song;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Timing {
    #[default]
    Standard,
    ThreeQuarters,
    NearEnd,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusion {
    pub(crate) artist: String,
    pub(crate) title: Option<String>,
}

impl Exclusion {
    pub(crate) fn new(song: &Song, artist: bool) -> Self {
        Self {
            artist: song.artist.clone(),
            title: (!artist).then(|| song.title.clone()),
        }
    }

    pub(crate) fn matches(&self, song: &Song) -> bool {
        same(clean(&self.artist, true), clean(&song.artist, true))
            && self
                .title
                .as_ref()
                .is_none_or(|title| same(clean(title, false), clean(&song.title, false)))
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || a.chars()
            .flat_map(char::to_lowercase)
            .eq(b.chars().flat_map(char::to_lowercase))
}

fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
}

fn tag(text: &str, artist: bool) -> bool {
    let text = text.trim();
    if ["feat. ", "ft. ", "featuring ", "feat "]
        .iter()
        .any(|prefix| starts_with(text, prefix) && text.len() > prefix.len())
    {
        return true;
    }
    if artist {
        return false;
    }
    // Strip only well-defined edition labels. A remix, a live recording,
    // or a named alternate version is a different song.
    if [
        "deluxe",
        "deluxe edition",
        "expanded edition",
        "special edition",
        "extended edition",
        "super deluxe",
        "super deluxe edition",
        "bonus track edition",
        "anniversary edition",
        "deluxe version",
    ]
    .iter()
    .any(|label| text.eq_ignore_ascii_case(label))
    {
        return true;
    }
    let mut remaster = false;
    for word in text.split_whitespace() {
        if word.eq_ignore_ascii_case("remaster") || word.eq_ignore_ascii_case("remastered") {
            remaster = true;
        } else if !word.eq_ignore_ascii_case("version")
            && !(word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
    }
    remaster
}

fn clean(text: &str, artist: bool) -> &str {
    let mut text = text.trim();
    loop {
        let parts = if let Some(rest) = text.strip_suffix(')') {
            rest.rsplit_once('(')
        } else if let Some(rest) = text.strip_suffix(']') {
            rest.rsplit_once('[')
        } else {
            [" - ", " – ", " — "]
                .into_iter()
                .find_map(|dash| text.rsplit_once(dash))
        };
        if let Some((before, suffix)) = parts {
            if !before.trim_end().is_empty() && tag(suffix, artist) {
                text = before.trim_end();
                continue;
            }
        }
        break;
    }
    for (i, _) in text.match_indices(' ') {
        if tag(&text[i + 1..], true) {
            let before = text[..i]
                .trim_end()
                .trim_end_matches(['-', '–', '—'])
                .trim_end();
            if !before.is_empty() {
                return before;
            }
        }
    }
    text
}

impl Song {
    /// Called on the outbound copy. The player and pending queue retain
    /// original tags, so disabling cleanup is fully reversible.
    pub(super) fn outbound(mut self, tidy: bool) -> Self {
        if tidy {
            self.artist = clean(&self.artist, true).to_owned();
            self.title = clean(&self.title, false).to_owned();
            self.album = clean(&self.album, false).to_owned();
        }
        self
    }

    pub(crate) fn display(&self) -> (&str, &str) {
        (&self.title, &self.artist)
    }

    pub(super) fn same_track(&self, other: &Self) -> bool {
        same(&self.artist, &other.artist) && same(&self.title, &other.title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_only_recognised_suffixes_and_never_removes_the_whole_name() {
        for text in [
            "Song (feat. Name) [2015 Remaster]",
            "Song (Remastered 2021)",
            "Song - 2018 Remastered Version",
            "Song – Deluxe Edition",
            "Song [Special Edition]",
            "Song – feat. Name",
            "Song FT. Artist",
            "Song (featuring Someone Else)",
        ] {
            assert_eq!(clean(text, false), "Song", "{text}");
        }
        for text in [
            "Song (Live)",
            "Song [Dub Remix]",
            "Edition",
            "(Deluxe Edition)",
            "Song (Remastered Live)",
            "Song - Radio Edit",
            "Saga (Part II)",
            "Love Me (feat.)",
            "ft. Artist",
        ] {
            assert_eq!(clean(text, false), text);
        }
        assert_eq!(clean("Ártist (feat. Б)", true), "Ártist");
        assert_eq!(clean("Artist (Deluxe)", true), "Artist (Deluxe)");
    }
}
