//! The preview and the IPC worker use exactly the same text and privacy rules.
use am_config::{DiscordConfig, DiscordDisplay, DiscordFormat};
use am_core::{Album, Artwork, QualityTier, SourceQuality, Track};
use serde_json::{json, Value};

use crate::lang::tr;

// SET_ACTIVITY accepts public URLs directly. Discord proxies the images.
// Neither URL contains a song, library identifier or account information.
const APP_ICON: &str = "https://raw.githubusercontent.com/cheditx/apple-music-rust/main/crates/am-ui/assets/app-icon.png";
const PAUSE_ICON: &str = "https://raw.githubusercontent.com/cheditx/apple-music-rust/main/crates/am-ui/assets/discord-pause.png";

fn public_id(id: &str) -> bool {
    !id.starts_with('0') && id.parse::<u64>().is_ok() && id.bytes().all(|b| b.is_ascii_digit())
}

/// Never pass through a file path, a signed account image or a custom host.
fn public_cover(art: &Artwork) -> Option<(&Artwork, String)> {
    let image = art.sized(512);
    let url = reqwest::Url::parse(&image).ok()?;
    let (version, _) = url
        .path()
        .strip_prefix("/image/thumb/Music")?
        .split_once('/')?;
    let public = version.bytes().all(|b| b.is_ascii_digit())
        && url.scheme() == "https"
        && url.host_str()?.ends_with(".mzstatic.com")
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.as_str().len() <= 256;
    public.then(|| (art, url.into()))
}

/// The bounded recent list sometimes has the public counterpart of a signed
/// library cover. Don't search the library or guess from titles or artists.
fn known_cover<'a>(track: &'a Track, recent: &'a [Album]) -> Option<(&'a Artwork, String)> {
    track.artwork.as_ref().and_then(public_cover).or_else(|| {
        let id = track
            .album_id
            .as_ref()
            .filter(|id| !id.as_str().is_empty())?;
        let album = recent.iter().find(|album| &album.id == id)?;
        public_cover(album.artwork.as_ref()?)
    })
}

fn matches(list: &str, text: &str, partial: bool) -> bool {
    if list.is_empty() {
        return false;
    }
    let text = text.trim().to_lowercase();
    list.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|s| {
            let pattern = s.to_lowercase();
            if partial {
                text.contains(&pattern)
            } else {
                text == pattern
            }
        })
}

/// Match the original metadata, before applying display templates. Matching
/// part of an artist credit also keeps collaborations private.
pub(super) fn excluded(track: &Track, settings: &DiscordConfig) -> bool {
    (settings.public_only && !public_id(track.id.as_str()))
        || (settings.hide_explicit && track.info.explicit)
        || matches(&settings.excluded_songs, &track.title, false)
        || matches(&settings.excluded_artists, &track.artist, true)
}

fn field(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect()
}

/// A measured source, never the catalog's best available format.
fn quality(source: &SourceQuality) -> String {
    if source.dolby {
        return "Dolby Atmos".into();
    }
    match QualityTier::from_source(Some(source)) {
        tier @ (QualityTier::Lossless | QualityTier::HiResLossless) => tier.label().into(),
        _ => source.codec.as_str().to_ascii_uppercase(),
    }
}

fn append(line: &mut String, text: &str) {
    if !text.trim().is_empty() {
        if !line.is_empty() {
            line.push_str(" · ");
        }
        line.push_str(text);
    }
}

struct Tags<'a> {
    song: &'a str,
    artist: &'a str,
    album: &'a str,
    quality: &'a str,
}

const EXAMPLE: Tags<'static> = Tags {
    song: "Night Swim",
    artist: "June Harbor",
    album: "After Hours",
    quality: "Lossless",
};

impl Tags<'_> {
    /// Insert tags just once. A song called "{artist}" stays "{artist}".
    fn expand(&self, mut pattern: &str) -> Option<String> {
        let mut line = String::new();
        while let Some(pos) = pattern.find(['{', '}']) {
            line.push_str(&pattern[..pos]);
            let (tag, rest) = pattern[pos..].strip_prefix('{')?.split_once('}')?;
            line.push_str(match tag {
                "song" => self.song,
                "artist" => self.artist,
                "album" => self.album,
                "quality" => self.quality,
                _ => return None,
            });
            pattern = rest;
        }
        line.push_str(pattern);
        Some(field(&line))
    }
}

pub(crate) fn valid_template(pattern: &str) -> bool {
    pattern.chars().count() <= 128 && EXAMPLE.expand(pattern).is_some()
}

fn elapsed(position: u64, duration: Option<u64>) -> String {
    let mut text = am_platform::format_duration(Some(position));
    if duration.is_some_and(|d| d > 0) {
        text.push_str(" / ");
        text.push_str(&am_platform::format_duration(duration));
    }
    text
}

/// A static position is text, since Discord always advances a timestamp.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Progress {
    Playing(Option<(i64, i64)>),
    Paused(Option<(u64, Option<u64>)>),
}

pub(crate) struct Content<'a> {
    pub details: String,
    pub state: String,
    pub image: Option<(&'a Artwork, String)>,
    pub pause: Option<String>,
    pub album: String,
    pub buttons: Vec<(&'static str, &'static str, &'a str)>,
    artwork: bool,
    display: DiscordDisplay,
}

impl<'a> Content<'a> {
    fn new(tags: Tags<'_>, settings: &DiscordConfig, progress: Progress) -> Self {
        let (details, mut state) = match settings.format {
            DiscordFormat::Song => (field(tags.song), field(tags.artist)),
            DiscordFormat::Album => {
                let mut line = field(tags.artist);
                append(&mut line, tags.album);
                (field(tags.song), line)
            }
            DiscordFormat::Custom => (
                tags.expand(&settings.first_line).unwrap_or_default(),
                tags.expand(&settings.second_line).unwrap_or_default(),
            ),
        };
        if settings.quality && settings.format != DiscordFormat::Custom {
            append(&mut state, tags.quality);
        }
        let pause = if let Progress::Paused(time) = progress {
            let mut paused = tr("Paused").to_owned();
            if let Some((position, duration)) = time {
                append(&mut paused, &elapsed(position, duration));
            }
            Some(paused)
        } else {
            None
        };
        let state = field(&state);
        let display = match settings.display {
            DiscordDisplay::Song if details.is_empty() => DiscordDisplay::App,
            DiscordDisplay::Artist if state.is_empty() => DiscordDisplay::App,
            display => display,
        };
        Self {
            details,
            state,
            pause,
            display,
            artwork: settings.artwork,
            image: None,
            album: String::new(),
            buttons: Vec::new(),
        }
    }

    /// Only an absent or private cover can change when recent albums
    /// arrive. Keep the usual case independent of library refreshes.
    pub(crate) fn cover_revision(&self, track: &Track, revision: u64) -> Option<u64> {
        if !self.artwork || track.album_id.is_none() {
            return None;
        }
        match (&self.image, &track.artwork) {
            (Some((cover, _)), Some(own)) if *cover == own => None,
            _ => Some(revision),
        }
    }

    pub(crate) fn status(&self) -> &str {
        match self.display {
            DiscordDisplay::App => tr("App"),
            DiscordDisplay::Song => &self.details,
            DiscordDisplay::Artist => &self.state,
        }
    }

    fn buttons(&mut self, settings: &DiscordConfig, song: &'a str, album: &'a str) {
        if settings.link && public_id(song) {
            self.buttons
                .push((tr("Listen on Apple Music"), "song", song));
        }
        if settings.album_link && public_id(album) {
            self.buttons.push((tr("Show Album"), "album", album));
        }
    }

    pub(super) fn song(
        track: &'a Track,
        settings: &DiscordConfig,
        source: &SourceQuality,
        progress: Progress,
        recent: &'a [Album],
    ) -> Self {
        let tags = Tags {
            song: &track.title,
            artist: &track.artist,
            album: &track.album,
            quality: &quality(source),
        };
        let mut content = Self::new(tags, settings, progress);
        if settings.artwork {
            content.image = known_cover(track, recent);
            if content.image.is_some() {
                content.album = field(&track.album);
            }
        }
        content.buttons(
            settings,
            track.id.as_str(),
            track.album_id.as_ref().map_or("", |id| id.as_str()),
        );
        content
    }

    /// For the local preview only. The worker only accepts actual playback.
    pub(super) fn example(settings: &DiscordConfig) -> Self {
        let mut content = Self::new(EXAMPLE, settings, Progress::Playing(None));
        if settings.artwork {
            content.album = EXAMPLE.album.into();
        }
        content.buttons(settings, "1", "2");
        content
    }

    pub(super) fn activity(&self, storefront: &str, progress: Progress) -> Value {
        let display = match self.display {
            DiscordDisplay::App => 0,
            DiscordDisplay::Artist => 1,
            DiscordDisplay::Song => 2,
        };
        let mut result = json!({"type": 2, "status_display_type": display});
        if !self.details.is_empty() {
            result["details"] = json!(self.details);
        }
        if !self.state.is_empty() {
            result["state"] = json!(self.state);
        }
        if let Progress::Playing(Some((start, end))) = progress {
            // Local RPC SET_ACTIVITY uses Unix seconds. Retain milliseconds
            // internally so that small clock adjustments don't become seeks.
            result["timestamps"] = json!({"start": start / 1000, "end": end / 1000});
        }
        if let Some((_, image)) = &self.image {
            result["assets"] = json!({"large_image": image});
        } else if self.artwork || self.pause.is_some() {
            result["assets"] = json!({"large_image": APP_ICON});
        }
        if let Some(pause) = &self.pause {
            // Keep the artist and custom status lines intact. The larger
            // tooltip also works if Discord can't display the small image.
            let mut tooltip = pause.clone();
            append(&mut tooltip, &self.album);
            result["assets"]["large_text"] = json!(field(&tooltip));
            result["assets"]["small_image"] = json!(PAUSE_ICON);
            result["assets"]["small_text"] = json!(pause);
        } else if self.image.is_some() && !self.album.is_empty() {
            result["assets"]["large_text"] = json!(self.album);
        }
        if !self.buttons.is_empty() {
            let country = am_core::Storefront::new(storefront).0;
            result["buttons"] = Value::Array(
                self.buttons
                    .iter()
                    .map(|(label, kind, id)| {
                        let url = format!("https://music.apple.com/{country}/{kind}/{id}");
                        json!({"label": label, "url": url})
                    })
                    .collect(),
            );
        }
        result
    }
}
