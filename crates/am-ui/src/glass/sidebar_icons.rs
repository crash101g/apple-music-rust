//! The outline icons of the sidebar, drawn after the ones of Music for macOS
//! 27.2. A page that Music has not keeps its icon of rust-glass.

use rust_glass::prelude::*;

use crate::glyphs::Glyph;

/// The side of the square the paths are drawn in, in points.
const SIDE: f32 = 24.0;

const fn line(name: &'static str, width: f32, path: &'static str) -> Glyph {
    Glyph::line(name, (SIDE, SIDE), path, width)
}

const fn solid(name: &'static str, path: &'static str) -> Glyph {
    Glyph::new(name, (SIDE, SIDE), path)
}

const SEARCH: &[Glyph] = &[
    line(
        "search",
        1.5,
        "M15.85 10A5.75 5.75 0 1 1 4.35 10A5.75 5.75 0 1 1 15.85 10Z",
    ),
    line("search-handle", 2.0, "M14.5 14.4L18.6 18.5"),
];
const HOME: &[Glyph] = &[
    line(
        "home",
        1.25,
        "M11 4.6C11.6 4.1 12.4 4.1 13 4.6L18.9 9.4C19.4 9.8 19.6 10.2 19.6 10.8V18.6C19.6 19.5 19.1 20 18.2 20H5.8C4.9 20 4.4 19.5 4.4 18.6V10.8C4.4 10.2 4.6 9.8 5.1 9.4Z",
    ),
    solid(
        "home-door",
        "M9.7 20V14.6C9.7 14.1 10 13.8 10.5 13.8H13.5C14 13.8 14.3 14.1 14.3 14.6V20Z",
    ),
];
const NEW: &[Glyph] = &[line(
    "new",
    1.2,
    "M6 4.8H9.3C10 4.8 10.4 5.2 10.4 5.9V9.3C10.4 10 10 10.4 9.3 10.4H6C5.2 10.4 4.8 10 4.8 9.3V5.9C4.8 5.2 5.2 4.8 6 4.8ZM14.7 4.8H18C18.8 4.8 19.2 5.2 19.2 5.9V9.3C19.2 10 18.8 10.4 18 10.4H14.7C14 10.4 13.6 10 13.6 9.3V5.9C13.6 5.2 14 4.8 14.7 4.8ZM6 13.6H9.3C10 13.6 10.4 14 10.4 14.7V18.1C10.4 18.8 10 19.2 9.3 19.2H6C5.2 19.2 4.8 18.8 4.8 18.1V14.7C4.8 14 5.2 13.6 6 13.6ZM14.7 13.6H18C18.8 13.6 19.2 14 19.2 14.7V18.1C19.2 18.8 18.8 19.2 18 19.2H14.7C14 19.2 13.6 18.8 13.6 18.1V14.7C13.6 14 14 13.6 14.7 13.6Z",
)];
const RADIO: &[Glyph] = &[
    line(
        "radio",
        1.3,
        "M14.7 9.2A3.9 3.9 0 0 1 14.7 14.8M9.3 14.8A3.9 3.9 0 0 1 9.3 9.2M16.9 7A7 7 0 0 1 16.9 17M7.1 17A7 7 0 0 1 7.1 7M19 4.7A10.1 10.1 0 0 1 19 19.3M5 19.3A10.1 10.1 0 0 1 5 4.7",
    ),
    solid("radio-dot", "M13.7 12A1.7 1.7 0 1 1 10.3 12A1.7 1.7 0 1 1 13.7 12Z"),
];
const RECENT: &[Glyph] = &[line(
    "recent",
    1.25,
    "M19.6 12A7.6 7.6 0 1 1 4.4 12A7.6 7.6 0 1 1 19.6 12ZM12 7.3V12.4H7.5",
)];
const ARTISTS: &[Glyph] = &[
    line(
        "artists",
        1.15,
        "M13.3 9.1L5.9 16.9C5.5 17.4 5.5 17.7 5.9 18.1L6.2 18.4C6.6 18.7 6.9 18.7 7.4 18.3L15.1 11M5.8 18.4L4.7 19.5M12.5 13.8V19.8",
    ),
    solid(
        "artists-head",
        "M15.2 4.7A3.06 3.06 0 1 1 19.5 9ZM14.2 5.7L18.4 9.95C17.6 10.9 16.5 11.3 15.5 11.15L13.05 8.75C12.9 7.7 13.3 6.6 14.2 5.7Z",
    ),
];
const ALBUMS: &[Glyph] = &[line(
    "albums",
    1.15,
    "M7.8 6.9H16.6C18.1 6.9 18.8 7.6 18.8 9.1V17.9C18.8 19.4 18.1 20.1 16.6 20.1H7.8C6.3 20.1 5.6 19.4 5.6 17.9V9.1C5.6 7.6 6.3 6.9 7.8 6.9ZM7.9 4.5H16.5M9.4 2.2H15",
)];
const SONGS: &[Glyph] = &[solid(
    "songs",
    "M12 5.2C12 4.5 12.3 4.1 12.9 3.95L16.7 2.9C17.2 2.8 17.45 3 17.45 3.5V6.6C17.45 7.05 17.2 7.3 16.8 7.4L13.1 8.3V16.6C13.1 18.3 11.9 19.3 10.3 19.3C8.7 19.3 7.7 18.4 7.7 17.1C7.7 15.7 8.8 14.9 10.2 14.7L11.2 14.5C11.8 14.4 12 14.2 12 13.6Z",
)];
const FAVOURITES: &[Glyph] = &[
    line(
        "favourites",
        1.3,
        "M7.2 5.2H16.8C18.1 5.2 18.8 5.9 18.8 7.2V16.8C18.8 18.1 18.1 18.8 16.8 18.8H7.2C5.9 18.8 5.2 18.1 5.2 16.8V7.2C5.2 5.9 5.9 5.2 7.2 5.2Z",
    ),
    solid(
        "favourites-star",
        "M12 7.4L13.15 10.72L16.66 10.79L13.85 12.9L14.88 16.26L12 14.25L9.12 16.26L10.15 12.9L7.34 10.79L10.85 10.72Z",
    ),
];
const PLAYLISTS: &[Glyph] = &[line(
    "playlists",
    1.05,
    "M5.3 4.5H6.9Q7.7 4.5 7.7 5.3V6.9Q7.7 7.7 6.9 7.7H5.3Q4.5 7.7 4.5 6.9V5.3Q4.5 4.5 5.3 4.5ZM11.2 4.5H12.8Q13.6 4.5 13.6 5.3V6.9Q13.6 7.7 12.8 7.7H11.2Q10.4 7.7 10.4 6.9V5.3Q10.4 4.5 11.2 4.5ZM17.1 4.5H18.7Q19.5 4.5 19.5 5.3V6.9Q19.5 7.7 18.7 7.7H17.1Q16.3 7.7 16.3 6.9V5.3Q16.3 4.5 17.1 4.5ZM5.3 10.4H6.9Q7.7 10.4 7.7 11.2V12.8Q7.7 13.6 6.9 13.6H5.3Q4.5 13.6 4.5 12.8V11.2Q4.5 10.4 5.3 10.4ZM11.2 10.4H12.8Q13.6 10.4 13.6 11.2V12.8Q13.6 13.6 12.8 13.6H11.2Q10.4 13.6 10.4 12.8V11.2Q10.4 10.4 11.2 10.4ZM17.1 10.4H18.7Q19.5 10.4 19.5 11.2V12.8Q19.5 13.6 18.7 13.6H17.1Q16.3 13.6 16.3 12.8V11.2Q16.3 10.4 17.1 10.4ZM5.3 16.3H6.9Q7.7 16.3 7.7 17.1V18.7Q7.7 19.5 6.9 19.5H5.3Q4.5 19.5 4.5 18.7V17.1Q4.5 16.3 5.3 16.3ZM11.2 16.3H12.8Q13.6 16.3 13.6 17.1V18.7Q13.6 19.5 12.8 19.5H11.2Q10.4 19.5 10.4 18.7V17.1Q10.4 16.3 11.2 16.3ZM17.1 16.3H18.7Q19.5 16.3 19.5 17.1V18.7Q19.5 19.5 18.7 19.5H17.1Q16.3 19.5 16.3 18.7V17.1Q16.3 16.3 17.1 16.3Z",
)];

const PLAYLIST: &[Glyph] = &[
    line("playlist", 1.35, "M4.4 6.6H12M4.4 10.9H12M4.4 15.2H9.2"),
    solid(
        "playlist-note",
        "M15.1 6.1C15.1 5.5 15.4 5.1 15.95 4.95L19 4.1C19.4 4 19.65 4.2 19.65 4.6V7.1C19.65 7.5 19.45 7.7 19.1 7.8L16.3 8.5V16.4C16.3 17.9 15.2 18.8 13.8 18.8C12.5 18.8 11.6 18 11.6 16.9C11.6 15.7 12.6 15 13.7 14.9L15.1 14.75Z",
    ),
];
const PINS: &[Glyph] = &[line(
    "pins",
    1.2,
    "M7.7 3.9H16.3L14.1 6.1V9.8C16.1 10.1 17.2 11.5 17.2 13.1C17.2 13.5 17 13.7 16.6 13.7H7.4C7 13.7 6.8 13.5 6.8 13.1C6.8 11.5 7.9 10.1 9.9 9.8V6.1ZM9.9 9.8H14.1M12 13.7V20.2",
)];

fn drawn(icon: Icon) -> Option<&'static [Glyph]> {
    Some(match icon {
        Icon::Search => SEARCH,
        Icon::Home => HOME,
        Icon::Grid => NEW,
        Icon::Radio => RADIO,
        Icon::Calendar => RECENT,
        Icon::User => ARTISTS,
        Icon::Layers => ALBUMS,
        Icon::Music => SONGS,
        Icon::Heart => FAVOURITES,
        Icon::Folder => PLAYLISTS,
        Icon::MusicLibrary => PLAYLIST,
        Icon::Pin => PINS,
        _ => return None,
    })
}

pub(super) fn draw(ui: &mut Ui, center: Vec2, icon: Icon, color: Color) {
    match drawn(icon) {
        Some(parts) => {
            for part in parts {
                part.draw(ui, center - Vec2::splat(SIDE * 0.5), SIDE, color);
            }
        }
        None => ui
            .painter()
            .icon_with_stroke(center, 17.0, icon, color, 1.7),
    }
}
