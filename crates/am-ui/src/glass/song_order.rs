//! A sort is applied to the merged Songs view on a change, never in a frame.
//! The original library sources and any queue already playing keep their order.
use super::GlassApp;
use crate::lang::{fill, tr};
use crate::theme::spacing;
use crate::{widgets, App, Message};
use am_config::{SongKey, SongSort};
use am_core::Track;
use rust_glass::prelude::*;
use std::cmp::Reverse;

const KEYS: [SongKey; 6] = [
    SongKey::Library,
    SongKey::Added,
    SongKey::Title,
    SongKey::Artist,
    SongKey::Album,
    SongKey::Duration,
];

fn label(key: SongKey) -> &'static str {
    tr(match key {
        SongKey::Library => "Library Order",
        SongKey::Added => "Date Added",
        SongKey::Title => "Title",
        SongKey::Artist => "Artist",
        SongKey::Album => "Album",
        SongKey::Duration => "Duration",
    })
}

fn choose(key: SongKey) -> SongSort {
    SongSort {
        key,
        descending: key == SongKey::Added,
    }
}

// Missing dates and durations belong at the end in either direction.
fn known_first<K: Ord>(tracks: &mut [Track], descending: bool, key: impl Fn(&Track) -> Option<K>) {
    if descending {
        tracks.sort_by_cached_key(|t| Reverse(key(t)));
    } else {
        tracks.sort_by_cached_key(|t| {
            let k = key(t);
            (k.is_none(), k)
        });
    }
}

/// Local files have a date. Songs of the account may only have their place in
/// Apple's list, newest first: one without a date takes that of the nearest
/// newer song there, or else of the nearest older one, so that both kinds mix.
fn by_date_added(tracks: &mut [Track], descending: bool) {
    let mut listed: Vec<(u32, Option<i64>)> = tracks
        .iter()
        .filter_map(|t| {
            Some((
                t.info.library_added_order?,
                t.info.added_at.map(|d| d.get()),
            ))
        })
        .collect();
    listed.sort_unstable_by_key(|(place, _)| *place);
    let mut near = listed.iter().find_map(|(_, date)| *date);
    let dates: std::collections::HashMap<u32, i64> = listed
        .into_iter()
        .filter_map(|(place, date)| {
            near = date.or(near);
            Some((place, near?))
        })
        .collect();
    let key = |t: &Track| {
        let place = t.info.library_added_order;
        let date = t.info.added_at.map(|d| d.get());
        let date = date.or_else(|| dates.get(&place?).copied());
        // Lower places are newer, higher local rows are newer.
        let within = place.map(|place| -i64::from(place));
        (
            date,
            within.or_else(|| am_catalog::local_row(t.id.as_str())),
        )
    };
    if descending {
        tracks.sort_by_cached_key(|t| Reverse(key(t)));
    } else {
        tracks.sort_by_cached_key(|t| {
            let (date, within) = key(t);
            (date.is_none(), date, within.is_none(), within)
        });
    }
}

fn order(tracks: &mut [Track], sort: SongSort) {
    match sort.key {
        SongKey::Library => {}
        SongKey::Added => by_date_added(tracks, sort.descending),
        SongKey::Title => known_first(tracks, sort.descending, |t| Some(t.title.to_lowercase())),
        SongKey::Artist => known_first(tracks, sort.descending, |t| Some(t.artist.to_lowercase())),
        SongKey::Album => {
            // Reversing albums should never put the last song on a disc first.
            if sort.descending {
                tracks.sort_by_cached_key(|t| {
                    (
                        Reverse(t.album.to_lowercase()),
                        t.disc_number,
                        t.track_number,
                    )
                });
            } else {
                tracks.sort_by_cached_key(|t| {
                    (t.album.to_lowercase(), t.disc_number, t.track_number)
                });
            }
        }
        SongKey::Duration => known_first(tracks, sort.descending, |t| t.duration_ms),
    }
}

impl App {
    pub(crate) fn order_songs(&mut self) {
        let sort = self.services.config.lock().ui.song_sort;
        order(&mut self.library.tracks, sort);
    }

    pub(crate) fn set_song_sort(&mut self, sort: SongSort) {
        {
            let mut config = self.services.config.lock();
            if sort == config.ui.song_sort {
                return;
            }
            config.ui.song_sort = sort;
        }
        // Reuse the source rows so ties keep the original library order,
        // including after a refresh or a switch back to Library Order.
        self.rebuild_library_tracks();
    }
}

impl GlassApp {
    pub(super) fn song_tools(&mut self, ui: &mut Ui, app: &App) {
        let sort = app.services.config.lock().ui.song_sort;
        let h = ui.ctx.theme.control_height;
        let width = ui.available_width();
        let area = ui.allocate(vec2(width, h));
        let menu = (width * 0.51).clamp(116., 200.);
        let add = rect(
            area.min.x,
            area.min.y,
            (width - menu - spacing::SM).max(h),
            h,
        );
        ui.row_in_rect("song-add", add, |ui| {
            if ui
                .add(Button::new(tr("Add Song")).icon(Icon::Plus))
                .clicked()
            {
                self.send(Message::Navigate(crate::Screen::ImportTrack));
            }
        });
        if app.library.tracks.is_empty() {
            return;
        }
        let at = rect(area.max.x - menu, area.min.y, menu, h);
        ui.row_in_rect("song-sort", at, |ui| {
            let mut next = None;
            let icon = match (sort.key, sort.descending) {
                (SongKey::Library, _) => Icon::ChevronsUpDown,
                (_, true) => Icon::ChevronDown,
                _ => Icon::ChevronUp,
            };
            let name = label(sort.key);
            let menu_width = (ui.ctx.screen.width() - 36.).min(260.);
            let button = MenuButton::new(name)
                .icon(icon)
                .min_width(menu)
                .menu_width(menu_width)
                .show(ui, |ui| {
                    for key in KEYS {
                        let (item, _) = ui.scope_id(ui.make_id(key as u8), |ui| {
                            ui.add(MenuItem::new(label(key)).checked(sort.key == key))
                        });
                        if item.clicked() {
                            next = Some(if sort.key == key { sort } else { choose(key) });
                        }
                    }
                    if sort.key != SongKey::Library {
                        widgets::divider(ui);
                        for (desc, name) in [(false, tr("ascending")), (true, tr("descending"))] {
                            if ui
                                .add(MenuItem::new(name).checked(sort.descending == desc))
                                .clicked()
                            {
                                next = Some(SongSort {
                                    descending: desc,
                                    ..sort
                                });
                            }
                        }
                    }
                });
            if ui.ctx.accessibility() {
                let mut spoken = fill("Sort by {0}", &[&name]);
                if sort.key != SongKey::Library {
                    spoken.push_str(", ");
                    spoken.push_str(if sort.descending {
                        tr("descending")
                    } else {
                        tr("ascending")
                    });
                }
                ui.ctx.access_label(button.id, spoken);
            }
            if ui.ctx.popup_open(button.id) {
                self.text_editing = true;
                if let Some(chosen) = next {
                    ui.ctx.set_popup(button.id, false);
                    if chosen != sort {
                        self.send(Message::SetSongSort(chosen));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::{
        preview_tests::{preview_app, save_preview, services, track},
        AppTrait,
    };
    use rust_glass::headless::Headless;
    use rust_glass::input::Event;

    fn rows() -> Vec<Track> {
        [
            ("Zephyr", "Spring", Some(1_600_000_000_000), Some(72000)),
            ("Aria", "Spring", Some(1_700_000_000_000), None),
            ("Echo", "Winter", None, Some(32000)),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (title, album, added, duration))| {
            let mut t = track(i);
            t.title = title.into();
            t.album = album.into();
            t.artist = ["Orchid", "June", "Echo"][i].into();
            t.info.added_at = added.and_then(std::num::NonZeroI64::new);
            t.duration_ms = duration;
            t
        })
        .collect()
    }

    #[test]
    fn server_added_order_reverses_without_timestamps() {
        let mut tracks = rows();
        for (index, track) in tracks.iter_mut().enumerate() {
            track.info.added_at = None;
            track.info.library_added_order = Some(index as u32);
        }
        order(
            &mut tracks,
            SongSort {
                key: SongKey::Added,
                descending: false,
            },
        );
        assert_eq!(
            tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Echo", "Aria", "Zephyr"]
        );
        order(
            &mut tracks,
            SongSort {
                key: SongKey::Added,
                descending: true,
            },
        );
        assert_eq!(
            tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Zephyr", "Aria", "Echo"]
        );
    }

    #[test]
    fn local_and_account_songs_mix_by_date() {
        // Zephyr and Echo are in the account, Aria is a local file between them.
        for echo in [Some(1_790_000_000_000), None] {
            let mut tracks = rows();
            tracks[0].info.library_added_order = Some(2);
            tracks[2].info.library_added_order = Some(1);
            tracks[2].info.added_at = echo.and_then(std::num::NonZeroI64::new);
            let mut newest = track(3);
            newest.title = "Newest".into();
            newest.info.library_added_order = Some(0);
            newest.info.added_at = std::num::NonZeroI64::new(1_800_000_000_000);
            tracks.push(newest);
            for (descending, expected) in [
                (true, ["Newest", "Echo", "Aria", "Zephyr"]),
                (false, ["Zephyr", "Aria", "Echo", "Newest"]),
            ] {
                let key = SongKey::Added;
                order(&mut tracks, SongSort { key, descending });
                let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
                assert_eq!(titles, expected);
            }
        }
    }

    #[test]
    fn dates_and_lengths_leave_unknown_values_last() {
        for (key, descending, expected) in [
            (SongKey::Library, false, ["Zephyr", "Aria", "Echo"]),
            (SongKey::Added, true, ["Aria", "Zephyr", "Echo"]),
            (SongKey::Added, false, ["Zephyr", "Aria", "Echo"]),
            (SongKey::Title, false, ["Aria", "Echo", "Zephyr"]),
            (SongKey::Artist, false, ["Echo", "Aria", "Zephyr"]),
            (SongKey::Album, true, ["Echo", "Zephyr", "Aria"]),
            (SongKey::Duration, false, ["Echo", "Zephyr", "Aria"]),
            (SongKey::Duration, true, ["Zephyr", "Echo", "Aria"]),
        ] {
            let mut songs = rows();
            order(&mut songs, SongSort { key, descending });
            assert_eq!(
                songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[tokio::test]
    async fn the_display_order_survives_a_refresh_without_reordering_the_queue() {
        let svc = services().await;
        let (mut app, _) = App::new(svc.clone());
        app.library.account_tracks = rows();
        app.queue = rows();
        drop(app.dispatch(Message::SetSongSort(choose(SongKey::Added))));
        assert_eq!(app.library.tracks[0].title, "Aria");
        let mut more = track(8);
        more.info.added_at = std::num::NonZeroI64::new(1_800_000_000_000);
        app.library.account_tracks.push(more.clone());
        app.rebuild_library_tracks();
        assert_eq!(app.library.tracks[0], more);
        assert_eq!(app.queue, rows());
        drop(app.dispatch(Message::SetSongSort(SongSort::default())));
        assert_eq!(app.library.tracks, app.library.account_tracks);
        svc.engine.shutdown();
    }

    #[tokio::test]
    #[ignore = "requires a GPU; exercises the pop-up and playback order"]
    async fn sort_menu_plays_the_displayed_queue_at_both_sizes() {
        let svc = services().await;
        for (w, h) in [(390, 844), (1280, 810)] {
            let mut app = preview_app(svc.clone());
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            app.input = tx;
            {
                let mut state = app.app.lock();
                state.screen = crate::Screen::Songs;
                state.library.account_tracks = rows();
                state.services.config.lock().ui.song_sort = SongSort::default();
                state.rebuild_library_tracks();
            }
            let mut host = Headless::new(w, h, 1.).unwrap();
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            host.settle(&mut app, 0.55);
            let click = |host: &mut Headless, app: &mut GlassApp, label: &str| {
                let at = host
                    .ctx
                    .access_nodes()
                    .iter()
                    .rev()
                    .find(|n| n.label.starts_with(label))
                    .unwrap_or_else(|| panic!("no {label} for {w}"))
                    .rect
                    .center();
                assert!(host.ctx.screen.contains(at));
                for event in [
                    Event::PointerMoved(at),
                    Event::PointerDown,
                    Event::PointerUp,
                ] {
                    host.step(app, 1. / 60., &[event]);
                }
                host.settle(app, 0.4);
            };
            click(
                &mut host,
                &mut app,
                &fill("Sort by {0}", &[&label(SongKey::Library)]),
            );
            save_preview(&host, w, h, &format!("songs-sort-menu-{w}"));
            click(&mut host, &mut app, label(SongKey::Added));
            let selected = std::iter::from_fn(|| rx.try_recv().ok())
                .find_map(|m| match m {
                    Message::SetSongSort(sort) => Some(sort),
                    _ => None,
                })
                .unwrap();
            assert_eq!(selected, choose(SongKey::Added));
            drop(app.app.lock().dispatch(Message::SetSongSort(selected)));
            host.settle(&mut app, 0.6);
            let date = chrono::DateTime::from_timestamp_millis(1_600_000_000_000)
                .unwrap()
                .with_timezone(&chrono::Local)
                .date_naive();
            let spoken = format!("{} · {date}", tr("Date Added"));
            let nodes = host.ctx.access_nodes();
            let zephyr = nodes.iter().find(|n| n.label == "Zephyr").unwrap();
            assert_eq!(zephyr.value.as_deref(), Some(spoken.as_str()));
            let echo = nodes.iter().find(|n| n.label == "Echo").unwrap();
            assert!(echo.value.is_none());
            save_preview(&host, w, h, &format!("songs-added-{w}"));
            click(&mut host, &mut app, "Zephyr");
            let (tracks, start) = std::iter::from_fn(|| rx.try_recv().ok())
                .find_map(|m| match m {
                    Message::PlayTracks { tracks, start } => Some((tracks, start)),
                    _ => None,
                })
                .expect("row click");
            assert_eq!(start, 1);
            assert_eq!(tracks, app.app.lock().library.tracks);
        }
        svc.engine.shutdown();
    }
}
