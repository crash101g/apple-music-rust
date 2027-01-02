//! The search field and the genre chips of the library pages. What they show
//! is worked out when the library or a choice changes, never at every frame.
use super::{song_table, GlassApp};
use crate::lang::tr;
use crate::theme::{colors, spacing, Metrics};
use crate::{widgets, App, Message};
use am_config::{AlbumKey, AlbumSort};
use am_core::{Album, Artist, Track};
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::playlist_view::fold;

const CHIP: f32 = 30.0;
/// Rows of chips shown before "More".
const ROWS: usize = 2;

/// The genre worth a chip: Apple puts "Music" on everything.
pub(crate) fn genre_of(track: &Track) -> Option<&str> {
    let genre = track.info.genre.as_deref()?.trim();
    (!genre.is_empty() && genre != "Music").then_some(genre)
}

/// Every genre of `tracks`, the ones with more songs first.
fn genres(tracks: &[Track]) -> Vec<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for genre in tracks.iter().filter_map(genre_of) {
        *count.entry(genre).or_default() += 1;
    }
    let mut genres: Vec<_> = count.into_iter().collect();
    genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    genres
        .into_iter()
        .map(|(name, _)| name.to_owned())
        .collect()
}

fn songs_shown(tracks: &[Track], genre: Option<&str>, query: &str) -> Vec<Track> {
    let Some(genre) = genre else {
        return crate::playlist_view::matching(tracks, query);
    };
    let keep = |track: &Track| genre_of(track) == Some(genre);
    // Size the result using references. Growing a vector of whole songs
    // repeatedly while the library is locked is much more expensive.
    if query.trim().is_empty() {
        let selected: Vec<_> = tracks.iter().filter(|track| keep(track)).collect();
        return selected.into_iter().cloned().collect();
    }
    let mut found = crate::playlist_view::matching(tracks, query);
    found.retain(keep);
    // One letter can match the whole library. Keep only the selected genre's space.
    found.shrink_to_fit();
    found
}

/// Names Apple gives the artist of a compilation.
const COMPILATION: [&str; 2] = ["various artists", "artisti vari"];

/// Whether two credits name the same act: equal, or one followed by more names,
/// as in "Nova feat. Zed".
fn same_act(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short)
        .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
}

/// The albums with at least one favourite song. Apple's songs don't always
/// carry the id of their album, so title and artist name it too.
fn favourite_albums(albums: &[Album], favourites: &[Track]) -> Vec<Album> {
    let mut ids = HashSet::new();
    let mut artists: HashMap<String, Vec<String>> = HashMap::new();
    for track in favourites {
        ids.extend(track.album_id.as_ref().map(|id| id.0.as_str()));
        if !track.album.is_empty() {
            let of = artists.entry(fold(&track.album)).or_default();
            of.push(fold(&track.artist));
        }
    }
    albums
        .iter()
        .filter(|album| {
            ids.contains(album.id.0.as_str())
                || artists.get(&fold(&album.title)).is_some_and(|of| {
                    let artist = fold(&album.artist);
                    COMPILATION.contains(&artist.as_str())
                        || of.iter().any(|other| same_act(&artist, other))
                })
        })
        .cloned()
        .collect()
}

/// Only date order needs to look up when the account saved each album.
fn albums_shown<'a>(
    albums: &[Album],
    dates: impl Iterator<Item = (&'a str, &'a str)>,
    sort: AlbumSort,
    query: &str,
) -> Vec<Album> {
    let words: Vec<String> = query.split_whitespace().map(fold).collect();
    let mut shown = if words.is_empty() {
        albums.to_vec()
    } else {
        albums
            .iter()
            .filter(|album| {
                let text = fold(&format!("{}\n{}", album.title, album.artist));
                words.iter().all(|word| text.contains(word))
            })
            .cloned()
            .collect()
    };
    let added: HashMap<_, _> = if sort.key == AlbumKey::Added {
        dates.collect()
    } else {
        HashMap::new()
    };
    // The library comes by artist, then title.
    match sort.key {
        AlbumKey::Artist => {}
        AlbumKey::Title => shown.sort_by_cached_key(|a| (fold(&a.title), fold(&a.artist))),
        AlbumKey::Added => shown.sort_by_cached_key(|a| added.get(a.id.0.as_str()).copied()),
    }
    if sort.descending {
        shown.reverse();
    }
    // Those without a date stay last in either direction.
    if sort.key == AlbumKey::Added {
        shown.sort_by_key(|a| !added.contains_key(a.id.0.as_str()));
    }
    shown
}

fn sort_name(key: AlbumKey) -> &'static str {
    tr(match key {
        AlbumKey::Artist => "Artist",
        AlbumKey::Title => "Title",
        AlbumKey::Added => "Date Added",
    })
}

/// Keep just the matching positions. The unfiltered page needs no list.
pub(super) struct ArtistRows<'a> {
    artists: &'a [Artist],
    matches: Option<Arc<Vec<usize>>>,
    reversed: bool,
}

impl ArtistRows<'_> {
    pub(super) fn len(&self) -> usize {
        self.matches
            .as_ref()
            .map_or(self.artists.len(), |rows| rows.len())
    }

    pub(super) fn at(&self, row: usize) -> &Artist {
        let i = if self.reversed {
            self.len() - 1 - row
        } else {
            row
        };
        &self.artists[self.matches.as_ref().map_or(i, |rows| rows[i])]
    }
}

/// The library, search and genre of the song rows kept.
type SongRows = (u64, String, Option<String>, Arc<Vec<Track>>);

/// The albums kept, and what they were worked out from.
struct AlbumRows {
    library: u64,
    query: String,
    sort: AlbumSort,
    /// The favourites read, when only their albums are shown.
    favourites: Option<u64>,
    rows: Arc<Vec<Album>>,
}

#[derive(Default)]
pub(crate) struct LibraryTools {
    songs_query: String,
    genre: Option<String>,
    all_genres: bool,
    /// The library the genres were read from.
    genres: Option<(u64, Arc<Vec<String>>)>,
    songs: Option<SongRows>,
    albums_query: String,
    albums_favourites: bool,
    albums: Option<AlbumRows>,
    artists_query: String,
    artists_reversed: bool,
    artists: Option<(u64, String, Arc<Vec<usize>>)>,
}

impl LibraryTools {
    fn artists<'a>(&mut self, revision: u64, artists: &'a [Artist]) -> ArtistRows<'a> {
        let query = self.artists_query.trim();
        let matches = match &self.artists {
            _ if query.is_empty() => {
                self.artists = None;
                None
            }
            Some((of, asked, rows)) if *of == revision && asked == query => Some(rows.clone()),
            _ => {
                let words: Vec<_> = query.split_whitespace().map(fold).collect();
                let rows = Arc::new(
                    artists
                        .iter()
                        .enumerate()
                        .filter_map(|(i, artist)| {
                            let name = fold(&artist.name);
                            words.iter().all(|word| name.contains(word)).then_some(i)
                        })
                        .collect::<Vec<_>>(),
                );
                self.artists = Some((revision, query.to_owned(), rows.clone()));
                Some(rows)
            }
        };
        ArtistRows {
            artists,
            matches,
            reversed: self.artists_reversed,
        }
    }

    fn genres(&mut self, revision: u64, tracks: &[Track]) -> Arc<Vec<String>> {
        match &self.genres {
            Some((of, list)) if *of == revision => list.clone(),
            _ => {
                let list = Arc::new(genres(tracks));
                // A genre whose last song left no longer narrows the page.
                if self.genre.as_ref().is_some_and(|g| !list.contains(g)) {
                    self.genre = None;
                }
                self.genres = Some((revision, list.clone()));
                list
            }
        }
    }

    /// The rows to show, or `None` for the whole library.
    fn songs(&mut self, revision: u64, tracks: &[Track]) -> Option<Arc<Vec<Track>>> {
        let query = self.songs_query.trim();
        if query.is_empty() && self.genre.is_none() {
            self.songs = None;
            return None;
        }
        match &self.songs {
            Some((of, asked, genre, rows))
                if *of == revision && asked == query && *genre == self.genre =>
            {
                Some(rows.clone())
            }
            _ => {
                let rows = Arc::new(songs_shown(tracks, self.genre.as_deref(), query));
                self.songs = Some((revision, query.to_owned(), self.genre.clone(), rows.clone()));
                Some(rows)
            }
        }
    }
}

/// A rounded search field as wide as the page, up to a readable width.
fn search_field(ui: &mut Ui, id: &str, query: &mut String, hint: &str) -> bool {
    let height = ui.ctx.theme.control_height;
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, height));
    let area = rect(area.min.x, area.min.y, width.min(360.0), height);
    ui.row_in_rect(id, area, |ui| {
        let field = TextEdit::new(query).hint(hint).search();
        ui.add(field.width(area.width())).focused
    })
}

/// Chips in rows. Returns the chip pressed, by its place in `labels`.
pub(super) fn chips(
    ui: &mut Ui,
    dark: bool,
    labels: &[(&str, bool)],
    rows: usize,
) -> Option<usize> {
    let width = ui.available_width();
    let mut places = Vec::new();
    let (mut x, mut row) = (0.0, 0);
    for (label, _) in labels {
        let layout = ui.layout_text(label, &TextStyle::new(13.0).weight(Weight::Medium));
        let chip = (layout.size.x + 26.0).min(width);
        if x > 0.0 && x + chip > width {
            x = 0.0;
            row += 1;
        }
        if row >= rows {
            break;
        }
        places.push((x, row, chip, layout));
        x += chip + spacing::SM;
    }
    let used = places.last().map_or(0, |(_, row, ..)| row + 1);
    let height = used as f32 * (CHIP + spacing::SM) - spacing::SM;
    let area = ui.allocate(vec2(width, height.max(0.0)));
    let mut pressed = None;
    for (index, (x, row, chip, layout)) in places.into_iter().enumerate() {
        let (label, on) = labels[index];
        let place = rect(
            area.min.x + x,
            area.min.y + row as f32 * (CHIP + spacing::SM),
            chip,
            CHIP,
        );
        let id = ui.make_id(("chip", label));
        let response = ui.interact(id, place, Sense::Click);
        ui.ctx.focusable(response.id);
        if let Some(node) = ui.access(response.id, Role::Button, place) {
            node.label(label).selected(on);
        }
        if response.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        let fill = if on {
            colors::SYSTEM_BLUE
        } else {
            colors::label(dark).alpha(if response.hovered { 0.13 } else { 0.07 })
        };
        ui.painter().fill(place, Corner::Capsule, fill);
        let ink = if on {
            colors::LABEL_ON_COLOR
        } else {
            colors::label(dark)
        };
        let at = place.center() - layout.size * 0.5;
        ui.painter().text(at, &layout, ink);
        ui.focus_ring(response.id, place, Corner::Capsule);
        if response.clicked {
            pressed = Some(index);
        }
    }
    pressed
}

/// How many of `labels` fit in the first rows, leaving room for "More".
fn overflow(ui: &mut Ui, labels: &[(&str, bool)], more: &str) -> Option<usize> {
    let width = ui.available_width();
    let chip = |ui: &mut Ui, label: &str| {
        let style = TextStyle::new(13.0).weight(Weight::Medium);
        (ui.layout_text(label, &style).size.x + 26.0).min(width)
    };
    let last = chip(ui, more);
    let (mut x, mut row, mut fits) = (0.0, 0, 0);
    for (index, (label, _)) in labels.iter().enumerate() {
        let size = chip(ui, label);
        if x > 0.0 && x + size > width {
            x = 0.0;
            row += 1;
        }
        if row >= ROWS {
            return Some(fits);
        }
        x += size + spacing::SM;
        // A chip followed by "More" on the last row.
        if row + 1 < ROWS || x + last <= width {
            fits = index + 1;
        }
    }
    None
}

impl GlassApp {
    /// The search and order of the Artists page, and the artists to list.
    pub(super) fn artist_tools<'a>(&mut self, ui: &mut Ui, app: &'a App) -> ArtistRows<'a> {
        let height = ui.ctx.theme.control_height;
        let width = ui.available_width();
        let area = ui.allocate(vec2(width, height));
        let order = 110.0;
        let search = (width - order - spacing::MD).clamp(height, 360.0);
        let search = rect(area.min.x, area.min.y, search, height);
        let query = &mut self.library_tools.artists_query;
        self.text_editing |= ui.row_in_rect("artist-search", search, |ui| {
            let field = TextEdit::new(query).hint(tr("Search in Artists")).search();
            ui.add(field.width(search.width())).focused
        });
        let at = rect(area.max.x - order, area.min.y, order, height);
        let reversed = self.library_tools.artists_reversed;
        let label = if reversed { "Z–A" } else { "A–Z" };
        let pressed = ui.row_in_rect("artist-order", at, |ui| {
            ui.add(Button::new(label).width(order)).clicked()
        });
        if pressed {
            self.library_tools.artists_reversed = !reversed;
            ui.ctx.request_repaint();
        }
        ui.space(spacing::MD);
        self.library_tools
            .artists(app.credits.revision, &app.library.artists)
    }

    pub(super) fn album_list(&mut self, ui: &mut Ui, app: &App, metrics: Metrics) {
        let sort = app.services.config.lock().ui.album_sort;
        let height = ui.ctx.theme.control_height;
        let width = ui.available_width();
        let area = ui.allocate(vec2(width, height));
        let menu = (width * 0.45).clamp(116.0, 200.0);
        let search = (width - menu - spacing::MD).clamp(height, 360.0);
        let search = rect(area.min.x, area.min.y, search, height);
        let query = &mut self.library_tools.albums_query;
        self.text_editing |= ui.row_in_rect("album-search", search, |ui| {
            let field = TextEdit::new(query).hint(tr("Search in Albums")).search();
            ui.add(field.width(search.width())).focused
        });
        let at = rect(area.max.x - menu, area.min.y, menu, height);
        ui.row_in_rect("album-sort", at, |ui| self.album_order(ui, sort, menu));
        ui.space(spacing::MD);
        let only = self.album_favourites_chips(ui, app);
        ui.space(spacing::LG);

        let albums = &app.library.albums;
        let query = self.library_tools.albums_query.trim();
        if query.is_empty() && sort == AlbumSort::default() && !only {
            self.library_tools.albums = None;
            self.draw_albums(ui, albums, usize::MAX, metrics);
            return;
        }
        let library = app.library_revision;
        let favourites = only.then_some(app.favourites_revision);
        let rows = match &self.library_tools.albums {
            Some(kept)
                if kept.library == library
                    && kept.query == query
                    && kept.sort == sort
                    && kept.favourites == favourites =>
            {
                kept.rows.clone()
            }
            _ => {
                let account = app.library.account_albums.as_deref().unwrap_or_default();
                let dates = account
                    .iter()
                    .filter_map(|a| Some((a.album.id.0.as_str(), a.added.as_deref()?)));
                let favoured = only.then(|| favourite_albums(albums, &app.favourites));
                let from = favoured.as_deref().unwrap_or(albums);
                let rows = Arc::new(albums_shown(from, dates, sort, query));
                self.library_tools.albums = Some(AlbumRows {
                    library,
                    query: query.to_owned(),
                    sort,
                    favourites,
                    rows: rows.clone(),
                });
                rows
            }
        };
        if !rows.is_empty() {
            self.draw_albums(ui, &rows, usize::MAX, metrics);
        } else if only && query.is_empty() {
            match app.library_wait(app.account_favourites.is_some()) {
                Some(wait) => widgets::empty_state(ui, wait, "", app.dark),
                None => widgets::empty_state(
                    ui,
                    tr("No Favourite Albums"),
                    tr("Albums with a favourite song appear here."),
                    app.dark,
                ),
            }
        } else {
            widgets::empty_state(ui, tr("No Results"), "", app.dark);
        }
    }

    /// The choice between every album and those with a favourite song.
    fn album_favourites_chips(&mut self, ui: &mut Ui, app: &App) -> bool {
        let only = self.library_tools.albums_favourites;
        let labels = [(tr("All"), !only), (tr("Favourites"), only)];
        let Some(pressed) = chips(ui, app.dark, &labels, 1) else {
            return only;
        };
        self.library_tools.albums_favourites = pressed == 1;
        ui.ctx.request_repaint();
        pressed == 1
    }

    fn album_order(&mut self, ui: &mut Ui, sort: AlbumSort, width: f32) {
        let mut next = None;
        let icon = if sort.descending {
            Icon::ChevronDown
        } else {
            Icon::ChevronUp
        };
        let menu_width = (ui.ctx.screen.width() - 36.0).min(260.0);
        let button = MenuButton::new(sort_name(sort.key))
            .icon(icon)
            .min_width(width)
            .menu_width(menu_width)
            .show(ui, |ui| {
                for key in [AlbumKey::Artist, AlbumKey::Title, AlbumKey::Added] {
                    let (item, _) = ui.scope_id(ui.make_id(key as u8), |ui| {
                        ui.add(MenuItem::new(sort_name(key)).checked(sort.key == key))
                    });
                    if item.clicked() && key != sort.key {
                        next = Some(AlbumSort {
                            key,
                            descending: key == AlbumKey::Added,
                        });
                    }
                }
                widgets::divider(ui);
                for (descending, name) in [(false, tr("ascending")), (true, tr("descending"))] {
                    let item = MenuItem::new(name).checked(sort.descending == descending);
                    if ui.add(item).clicked() {
                        next = Some(AlbumSort { descending, ..sort });
                    }
                }
            });
        if ui.ctx.popup_open(button.id) {
            self.text_editing = true;
            if let Some(chosen) = next {
                ui.ctx.set_popup(button.id, false);
                if chosen != sort {
                    self.send(Message::SetAlbumSort(chosen));
                }
            }
        }
    }

    pub(super) fn song_list(&mut self, ui: &mut Ui, app: &App) {
        let tracks = &app.library.tracks;
        self.text_editing |= search_field(
            ui,
            "song-search",
            &mut self.library_tools.songs_query,
            tr("Search in Songs"),
        );
        ui.space(spacing::MD);
        self.genre_chips(ui, app);
        match self.library_tools.songs(app.library_revision, tracks) {
            None if song_table::fits(ui) => self.song_table(ui, tracks, app),
            None => self.draw_tracks(ui, tracks, usize::MAX, app),
            Some(rows) if rows.is_empty() => {
                widgets::empty_state(ui, tr("No Results"), "", app.dark);
            }
            Some(rows) if song_table::fits(ui) => self.song_table(ui, &rows, app),
            Some(rows) => self.draw_tracks(ui, &rows, usize::MAX, app),
        }
    }

    fn genre_chips(&mut self, ui: &mut Ui, app: &App) {
        let genres = self
            .library_tools
            .genres(app.library_revision, &app.library.tracks);
        if genres.len() < 2 {
            return;
        }
        let chosen = self.library_tools.genre.as_deref();
        let mut labels = vec![(tr("All"), chosen.is_none())];
        // The chosen genre stays in sight when the others are folded.
        let first = chosen.filter(|_| !self.library_tools.all_genres);
        labels.extend(first.map(|genre| (genre, true)));
        labels.extend(
            genres
                .iter()
                .map(String::as_str)
                .filter(|genre| first != Some(*genre))
                .map(|genre| (genre, chosen == Some(genre))),
        );
        let fits = overflow(ui, &labels, tr("More"));
        let mut rows = usize::MAX;
        if let Some(fits) = fits {
            if self.library_tools.all_genres {
                labels.push((tr("Less"), false));
            } else {
                labels.truncate(fits);
                labels.push((tr("More"), false));
                rows = ROWS;
            }
        }
        let toggle = fits.map(|_| labels.len() - 1);
        if let Some(index) = chips(ui, app.dark, &labels, rows) {
            if Some(index) == toggle {
                self.library_tools.all_genres = !self.library_tools.all_genres;
            } else {
                let genre = (index > 0).then(|| labels[index].0.to_owned());
                // Pressing the chosen chip again shows everything.
                self.library_tools.genre = genre.filter(|g| Some(g.as_str()) != chosen);
            }
            ui.ctx.request_repaint();
        }
        ui.space(spacing::LG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::preview_tests::{preview_app, save_preview, services, track};
    use crate::glass::AppTrait;
    use crate::Screen;
    use rust_glass::headless::Headless;

    fn song(index: usize, genre: &str) -> Track {
        let mut track = track(index);
        track.info.genre = Some(genre.into());
        track
    }

    #[test]
    fn albums_are_searched_and_sorted() {
        let album = |id: &str, title: &str| Album {
            id: am_core::Id::new(id),
            title: title.into(),
            artist: "Studio Aurora".into(),
            artwork: None,
            track_count: None,
            release_date: None,
            best_quality: None,
            about: Default::default(),
        };
        let albums = [album("a", "Zenith"), album("b", "Été"), album("c", "Local")];
        let added = [("a", "2026-01-01"), ("b", "2026-05-01")];
        let ids = |key, descending, query| {
            let sort = AlbumSort { key, descending };
            let dates = added
                .into_iter()
                .inspect(|_| assert_eq!(key, AlbumKey::Added));
            albums_shown(&albums, dates, sort, query)
                .iter()
                .map(|a| a.id.0.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(AlbumKey::Title, false, ""), ["b", "c", "a"]);
        assert_eq!(ids(AlbumKey::Artist, true, "  "), ["c", "b", "a"]);
        assert_eq!(ids(AlbumKey::Added, true, ""), ["b", "a", "c"]);
        assert_eq!(ids(AlbumKey::Added, false, ""), ["a", "b", "c"]);
        assert_eq!(ids(AlbumKey::Artist, false, "ete aurora"), ["b"]);
    }

    #[test]
    fn only_albums_with_a_favourite_song_are_kept() {
        let album = |id: &str, title: &str, artist: &str| Album {
            id: am_core::Id::new(id),
            title: title.into(),
            artist: artist.into(),
            artwork: None,
            track_count: None,
            release_date: None,
            best_quality: None,
            about: Default::default(),
        };
        let albums = [
            album("id", "Renamed", "Nova"),
            album("feat", "Été", "Nova"),
            album("mix", "Summer", "Artisti vari"),
            album("other", "Été", "Novara"),
            album("none", "Zenith", "Nova"),
        ];
        let favourite = |index, title: &str, artist: &str| {
            let mut track = track(index);
            track.album = title.into();
            track.artist = artist.into();
            track.album_id = None;
            track
        };
        let mut by_id = favourite(0, "", "Nova");
        by_id.album_id = Some(am_core::Id::new("id"));
        let favourites = [
            by_id,
            favourite(1, "ete", "Nova feat. Zed"),
            favourite(2, "Summer", "Zed"),
        ];
        let kept: Vec<_> = favourite_albums(&albums, &favourites)
            .into_iter()
            .map(|a| a.id.0)
            .collect();
        assert_eq!(kept, ["id", "feat", "mix"]);
        assert!(favourite_albums(&albums, &[]).is_empty());
    }

    #[test]
    fn artists_are_searched_and_reversed() {
        let artists = ["Émile", "Nova", "Zed"].map(|name| Artist {
            id: am_core::Id::new(name),
            name: name.into(),
        });
        let mut tools = LibraryTools {
            artists_query: "  emile  ".into(),
            ..Default::default()
        };
        let rows = tools.artists(1, &artists);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.at(0).name, "Émile");
        let cached = rows.matches.unwrap();
        tools.artists_reversed = true;
        tools.artists_query = "emile".into();
        assert!(Arc::ptr_eq(
            &cached,
            &tools.artists(1, &artists).matches.unwrap()
        ));

        // A credit correction can move a match without changing the count.
        let mut updated = artists.clone();
        updated.swap(0, 2);
        assert_eq!(tools.artists(2, &updated).at(0).name, "Émile");
        tools.artists_query = "e".into();
        let matches = tools.artists(2, &updated);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches.at(0).name, "Émile");
        assert_eq!(matches.at(1).name, "Zed");
        tools.artists_query = " ".into();
        let all = tools.artists(2, &updated);
        assert!(all.matches.is_none());
        assert_eq!(all.len(), 3);
        assert_eq!(all.at(0).name, "Émile");
        assert_eq!(all.at(1).name, "Nova");
        assert_eq!(all.at(2).name, "Zed");
    }

    #[test]
    fn genres_are_counted_and_music_is_left_out() {
        let tracks = [
            song(0, "Pop"),
            song(1, "Rock"),
            song(2, "Rock"),
            song(3, "Music"),
        ];
        assert_eq!(genres(&tracks), ["Rock", "Pop"]);
    }

    #[test]
    fn a_genre_and_a_search_narrow_together() {
        let tracks = [song(0, "Pop"), song(1, "Rock"), song(2, "Rock")];
        assert_eq!(songs_shown(&tracks, Some("Rock"), "  "), tracks[1..]);
        assert!(songs_shown(&tracks, Some("Jazz"), "").is_empty());
        let shown = songs_shown(&tracks, Some("Rock"), &tracks[2].title);
        assert_eq!(shown, [tracks[2].clone()]);
    }

    #[test]
    fn the_rows_follow_the_library_and_the_genre_leaves_with_its_songs() {
        let mut tools = LibraryTools {
            genre: Some("Pop".into()),
            ..Default::default()
        };
        let tracks = [song(0, "Pop"), song(1, "Rock")];
        assert_eq!(tools.songs(1, &tracks).unwrap().len(), 1);
        tools.genres(2, &tracks[1..]);
        assert!(tools.songs(2, &tracks[1..]).is_none());
    }

    #[tokio::test]
    async fn songs_page_preview() {
        let mut app = preview_app(services().await);
        let mut host = Headless::new(1280, 800, 1.0).expect("preview renderer");
        app.setup(&mut host.ctx);
        {
            let mut state = app.app.lock();
            state.screen = Screen::Songs;
            let genres = [
                "Pop",
                "Rock",
                "Hip-Hop/Rap",
                "Alternative",
                "Electronic",
                "Dance",
                "R&B/Soul",
                "Jazz",
                "Classical",
                "Soundtrack",
                "Country",
                "Reggae",
                "Metal",
                "Indie Pop",
                "Latin",
                "K-Pop",
                "Folk",
                "Blues",
                "Ambient",
                "Singer/Songwriter",
                "World",
            ];
            state.library.tracks = (0..63).map(|i| song(i, genres[i % genres.len()])).collect();
            state.library_revision += 1;
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, 1280, 800, "library-genres");
        {
            let mut state = app.app.lock();
            state.screen = Screen::Artists;
            state.library.artists = ["Nova", "Studio Aurora", "Zed"]
                .map(|name| Artist {
                    id: am_core::Id::new(name),
                    name: name.into(),
                })
                .to_vec();
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, 1280, 800, "library-artists");
        {
            let mut state = app.app.lock();
            state.screen = Screen::Albums;
            state.library.albums = ["Aurora", "Zenith", "Estate"]
                .map(|title| Album {
                    id: am_core::Id::new(title),
                    title: title.into(),
                    artist: "Studio Aurora".into(),
                    artwork: None,
                    track_count: None,
                    release_date: None,
                    best_quality: None,
                    about: Default::default(),
                })
                .to_vec();
            let mut favourite = track(0);
            favourite.album_id = Some(am_core::Id::new("Zenith"));
            state.favourites = vec![favourite];
            state.library_revision += 1;
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, 1280, 800, "library-albums");
        app.library_tools.albums_favourites = true;
        host.settle(&mut app, 0.6);
        save_preview(&host, 1280, 800, "library-albums-favourites");
        let kept = app.library_tools.albums.as_ref().expect("albums kept");
        assert_eq!(kept.rows.len(), 1);
        assert_eq!(kept.rows[0].title, "Zenith");
    }
}
