//! The buttons that lead to Apple Music.
use am_config::DiscordConfig;

use crate::lang::tr;

/// Discord shows two at most.
const MOST: usize = 2;

/// Its label, then the kind and the ID of what it opens.
pub(crate) type Link<'a> = (&'static str, &'static str, &'a str);

pub(super) fn public_id(id: &str) -> bool {
    !id.starts_with('0') && id.parse::<u64>().is_ok() && id.bytes().all(|b| b.is_ascii_digit())
}

/// Those that were chosen, for the IDs of a song, its album and its artist.
pub(super) fn shown<'a>(
    settings: &DiscordConfig,
    [song, album, artist]: [&'a str; 3],
) -> Vec<Link<'a>> {
    let all = [
        (settings.link, tr("Listen on Apple Music"), "song", song),
        (settings.album_link, tr("Show Album"), "album", album),
        (settings.artist_link, tr("Show Artist"), "artist", artist),
    ];
    let shown = all.into_iter().filter(|(on, .., id)| *on && public_id(id));
    let links = shown.map(|(_, label, kind, id)| (label, kind, id));
    links.take(MOST).collect()
}
