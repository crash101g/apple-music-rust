//! The artists behind the songs of the library, with their pictures: asked for
//! by song, because a search by name can find a namesake.

use std::collections::HashMap;

use am_core::Artwork;
use reqwest::Method;
use serde_json::Value;

use crate::{AppleClient, AppleError, Result};

/// Songs asked for in one request; Apple takes 300 of them.
pub const SONGS_PER_REQUEST: usize = 100;

/// Who made a song, as the catalog tells it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongArtists {
    /// The artists as written under the title, all in one name.
    pub credit: String,
    /// Each of them, with the picture Apple has, in the order of Apple.
    pub artists: Vec<(String, Option<Artwork>)>,
}

/// What is between the first artist and the others in a joined name. The words
/// are the ones of the languages Apple writes the names in.
const JOINERS: [&str; 21] = [
    ",", "&", "+", "/", ";", "×", "、", "feat", "ft.", "with ", "and ", "x ", "vs", "e ", "y ",
    "et ", "und ", "en ", "och ", "og ", "i ",
];

/// A name without the differences that do not tell two artists apart.
pub fn plain_name(name: &str) -> String {
    let name = name.to_lowercase().replace(['’', '‘'], "'");
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `joined` is `first` followed by other artists.
fn starts_with_artist(joined: &str, first: &str) -> bool {
    let Some(rest) = joined.strip_prefix(first).filter(|_| !first.is_empty()) else {
        return false;
    };
    let after = rest.trim_start_matches([' ', '(', '[']);
    let apart = after.len() < rest.len() || !after.starts_with(char::is_alphanumeric);
    apart && JOINERS.iter().any(|joiner| after.starts_with(joiner))
}

impl SongArtists {
    /// The artist whose picture stands for `name`, a single artist or several
    /// in one name, where it is the first. `None` when the song leaves a doubt.
    pub fn first_of(&self, name: &str) -> Option<&(String, Option<Artwork>)> {
        let wanted = plain_name(name);
        let whole = self
            .artists
            .iter()
            .find(|(name, _)| plain_name(name) == wanted);
        let first = || {
            let mut found: Vec<_> = self
                .artists
                .iter()
                .filter(|(name, _)| starts_with_artist(&wanted, &plain_name(name)))
                .collect();
            // “Tyler, The Creator & X” before a “Tyler”.
            found.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
            found.first().copied()
        };
        // The artist has another name in the language of the catalog.
        let only = || match self.artists.as_slice() {
            [only] if plain_name(&self.credit) == wanted => Some(only),
            _ => None,
        };
        whole.or_else(first).or_else(only)
    }

    /// The artists of `credit`, the name this song has in the library, in the
    /// order it names them. `None` when the answer does not account for it.
    pub fn split(&self, credit: &str) -> Option<Vec<String>> {
        let wanted = plain_name(credit);
        match self.artists.as_slice() {
            [] => None,
            // One artist, however many names it has in it (“Simon &
            // Garfunkel”), or written in another language by the catalog.
            [(name, _)] => {
                let name = plain_name(name);
                let same = name == wanted
                    || (plain_name(&self.credit) == wanted && !starts_with_artist(&wanted, &name));
                same.then(|| vec![credit.to_string()])
            }
            several => {
                let mut names = Vec::with_capacity(several.len());
                for (name, _) in several {
                    let at = wanted.find(&plain_name(name))?;
                    names.push((at, name.clone()));
                }
                names.sort_by_key(|(at, _)| *at);
                Some(names.into_iter().map(|(_, name)| name).collect())
            }
        }
    }
}

/// The picture, cut square around the center.
fn picture(artist: &Value) -> Option<Artwork> {
    let url = artist["attributes"]["artwork"]["url"].as_str()?;
    Some(Artwork {
        url_template: url
            .replace("{w}x{h}bb", "{w}x{h}cc")
            .replace("{c}", "cc")
            .replace("{f}", "jpg"),
        width: None,
        height: None,
    })
}

fn parse(body: &Value) -> HashMap<String, SongArtists> {
    let songs = body["data"].as_array().into_iter().flatten();
    songs
        .filter_map(|song| {
            let artists = song["relationships"]["artists"]["data"].as_array();
            let artists = artists.into_iter().flatten().filter_map(|artist| {
                let name = artist["attributes"]["name"].as_str()?;
                Some((name.to_string(), picture(artist)))
            });
            let credit = song["attributes"]["artistName"].as_str();
            let made = SongArtists {
                credit: credit.unwrap_or_default().to_string(),
                artists: artists.collect(),
            };
            Some((song["id"].as_str()?.to_string(), made))
        })
        .collect()
}

impl AppleClient {
    /// The artists of catalog songs, up to [`SONGS_PER_REQUEST`], in a single
    /// request. The songs Apple no longer has are left out. A failure is not
    /// tried again here: whoever asks knows whether it is still of use.
    pub async fn song_artists(&self, songs: &[String]) -> Result<HashMap<String, SongArtists>> {
        if songs.is_empty() {
            return Ok(HashMap::new());
        }
        let (storefront, language) = self.locale();
        let query = [
            ("ids", songs.join(",")),
            ("include", "artists".to_string()),
            ("l", language),
        ];
        let path = format!("/v1/catalog/{storefront}/songs");
        let answer: Result<Value> = self
            .request_with(0, Method::GET, &path, &query, false, None)
            .await;
        match answer {
            Ok(body) => Ok(parse(&body)),
            Err(AppleError::Rejected { status: 404, .. }) => Ok(HashMap::new()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(credit: &str, artists: &[&str]) -> SongArtists {
        let picture = |name: &&str| Artwork {
            url_template: format!("https://pictures.test/{name}"),
            width: None,
            height: None,
        };
        SongArtists {
            credit: credit.into(),
            artists: artists
                .iter()
                .map(|name| (name.to_string(), Some(picture(name))))
                .collect(),
        }
    }

    fn found<'a>(song: &'a SongArtists, name: &str) -> Option<&'a str> {
        song.first_of(name).map(|(name, _)| name.as_str())
    }

    #[test]
    fn a_name_finds_its_artist_wherever_apple_lists_it() {
        let duet = song("21 Savage & Doja Cat", &["Doja Cat", "21 Savage"]);
        assert_eq!(found(&duet, "Doja Cat"), Some("Doja Cat"));
        assert_eq!(found(&duet, " doja  CAT"), Some("Doja Cat"));
        // Several artists: the first of the name, not of the list.
        assert_eq!(found(&duet, "21 Savage & Doja Cat"), Some("21 Savage"));
        assert_eq!(found(&duet, "21 Savage, Doja Cat"), Some("21 Savage"));
        assert_eq!(
            found(&duet, "21 Savage (feat. Doja Cat)"),
            Some("21 Savage")
        );
        assert_eq!(found(&duet, "21 Savage e Doja Cat"), Some("21 Savage"));
        // One that has a joiner in its own name.
        let band = song("", &["Tyler", "Tyler, The Creator", "Kali Uchis"]);
        let first = found(&band, "Tyler, The Creator & Kali Uchis");
        assert_eq!(first, Some("Tyler, The Creator"));
        let name = "Guns N’ Roses";
        assert_eq!(
            found(&song("", &["Guns N' Roses"]), name),
            Some("Guns N' Roses")
        );
    }

    #[test]
    fn a_doubt_gives_no_artist() {
        // Only a part of another name.
        assert_eq!(found(&song("", &["Prince"]), "Prince Royce"), None);
        assert_eq!(found(&song("", &["Prince"]), "Princess Nokia"), None);
        assert_eq!(found(&song("", &["Eve"]), "Everything Everything"), None);
        assert_eq!(found(&song("", &["M"]), "Mandy"), None);
        assert_eq!(
            found(&song("", &["Doja Cat"]), "21 Savage & Doja Cat"),
            None
        );
        assert_eq!(found(&song("", &[""]), ", Someone"), None);
        assert_eq!(found(&song("", &[]), "Someone"), None);
        // Another name for the same artist, but only when Apple says so.
        let utada = song("Hikaru Utada", &["宇多田ヒカル"]);
        assert_eq!(found(&utada, "Hikaru Utada"), Some("宇多田ヒカル"));
        assert_eq!(found(&utada, "Someone Else"), None);
        let two = song("Various", &["One", "Two"]);
        assert_eq!(found(&two, "Various"), None);
    }

    #[test]
    fn a_credit_is_split_only_where_apple_names_the_artists() {
        let split = |song: SongArtists, name: &str| song.split(name);
        let duet = song("", &["Doja Cat", "21 Savage"]);
        assert_eq!(
            split(duet, "21 Savage & Doja Cat"),
            Some(vec!["21 Savage".to_string(), "Doja Cat".to_string()])
        );
        let band = song("", &["Simon & Garfunkel"]);
        assert_eq!(
            split(band, "Simon & Garfunkel"),
            Some(vec!["Simon & Garfunkel".to_string()])
        );
        // Only the first of them, or someone else.
        assert_eq!(split(song("A & B", &["A"]), "A & B"), None);
        assert_eq!(split(song("", &["One", "Two"]), "Someone & Else"), None);
    }

    #[test]
    fn pictures_are_cut_square_and_songs_may_have_none() {
        let read = parse(&serde_json::json!({"data": [
            {"id": "1", "attributes": {"artistName": "One & Two"}, "relationships": {"artists": {"data": [
                {"id": "10", "attributes": {"name": "One",
                    "artwork": {"url": "https://pictures.test/a/{w}x{h}bb.jpg"}}},
                {"id": "20", "attributes": {"name": "Two"}},
                {"id": "30"}
            ]}}},
            {"id": "2"}
        ]}));
        let one = &read["1"];
        assert_eq!(one.credit, "One & Two");
        assert_eq!(one.artists.len(), 2);
        let picture = one.artists[0].1.as_ref().expect("picture");
        assert_eq!(picture.sized(256), "https://pictures.test/a/256x256cc.jpg");
        assert_eq!(one.artists[1], ("Two".to_string(), None));
        assert_eq!(read["2"], SongArtists::default());
        assert!(parse(&Value::Null).is_empty());
    }
}
