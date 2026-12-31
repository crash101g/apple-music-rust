//! What the Settings and Account pages ask for: folders, room on the disk,
//! listening counts.

use crate::lang::{fill, tr};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use am_audio::Transport;
use am_core::Track;
use chrono::{Datelike, Months, NaiveDate};

use crate::collections::{resolve, KIND};
use crate::{artwork_disk, App, Message, Screen, SourceSlot, Task};

/// Songs shown among the most played.
const MOST_PLAYED: u32 = 5;

/// Room taken on the disk, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Storage {
    pub covers: u64,
}

/// What was played on this computer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listening {
    pub plays: i64,
    pub songs: usize,
    pub most_played: Vec<(Track, i64)>,
}

/// Load all time, this year and this month when Account opens. Switching
/// between them then needs no database round trip.
async fn listening(db: am_db::Db, today: NaiveDate) -> Result<[Listening; 3], String> {
    let month = today.with_day(1).unwrap();
    let year = month.with_month(1).unwrap();
    let periods = [
        None,
        Some(year..year + Months::new(12)),
        Some(month..month + Months::new(1)),
    ];
    let mut views: [Listening; 3] = Default::default();
    let mut tracks = HashMap::new();
    for (view, dates) in views.iter_mut().zip(periods) {
        let summary = db
            .play_summary(KIND, dates, MOST_PLAYED)
            .await
            .map_err(|e| e.to_string())?;
        view.plays = summary.plays;
        view.songs = summary.unique;
        // Each remaining period is a subset of this one.
        if summary.plays == 0 {
            break;
        }
        for (id, count) in summary.top {
            // The same song often leads all three lists. Look it up once,
            // even if its cached metadata is missing.
            let track = match tracks.entry(id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let track = resolve(&db, [entry.key().clone()]).await?.pop();
                    entry.insert(track)
                }
            };
            if let Some(track) = track {
                view.most_played.push((track.clone(), count));
            }
        }
    }
    Ok(views)
}

impl App {
    /// Opens the song of now again, to go on with it in another format. What
    /// is on this computer stays in the one it has.
    fn reopen_in(&mut self, format: am_core::AudioFormat) -> Task<Message> {
        self.forget_transition();
        let Some(id) = self.now.as_ref().map(|track| track.id.0.clone()) else {
            return Task::none();
        };
        let here = am_catalog::is_local(&id) || self.is_downloaded(&id) || self.on_radio();
        if here || !matches!(self.transport, Transport::Playing | Transport::Paused) {
            return Task::none();
        }
        self.open_again(id, format)
    }

    fn open_again(&self, id: String, format: am_core::AudioFormat) -> Task<Message> {
        let Some(apple) = self.services.apple.read().clone() else {
            return Task::none();
        };
        let keys = self.services.key_source.clone();
        let cache = self.services.ram_cache.clone();
        Task::perform(
            async move {
                let opened = am_applemusic::AppleTrackSource::open(
                    &apple,
                    &id,
                    keys,
                    None,
                    format,
                    None,
                    Some(cache),
                );
                let source = SourceSlot::new();
                let error = match opened.await {
                    Ok(opened) => {
                        source.put(Box::new(opened));
                        None
                    }
                    Err(error) => Some(error.to_string()),
                };
                Message::FormatOpened {
                    id,
                    format,
                    source,
                    error,
                }
            },
            |message| message,
        )
    }

    /// Whether the device is used by this program alone, to receive the samples of the
    /// songs as they are.
    pub(crate) fn is_direct(&self) -> bool {
        self.services.config.lock().audio.output_mode.is_exclusive()
    }

    pub(crate) fn open_mode(&self) -> am_output::OpenMode {
        if self.is_direct() {
            am_output::OpenMode::Exclusive
        } else {
            am_output::OpenMode::Shared
        }
    }

    fn toggle_bit_perfect(&mut self) -> Task<Message> {
        let direct = !self.is_direct();
        self.forget_transition();
        let device = {
            let mut config = self.services.config.lock();
            config.audio.output_mode = if direct {
                am_config::OutputMode::Exclusive
            } else {
                am_config::OutputMode::Shared
            };
            config.audio.device.clone()
        };
        let mode = self.open_mode();
        // The two modes call the same device in two ways; the name is what they share.
        let name = device.as_deref().and_then(|key| {
            let known = am_output::chosen(&self.devices, key);
            known.map(|device| device.name.clone())
        });
        self.devices.clear();
        let list = Task::perform(
            async move {
                let list = tokio::task::spawn_blocking(move || am_output::enumerate_for(mode));
                let list = list.await.map_err(|e| e.to_string())?;
                list.map_err(|e| e.to_string())
            },
            move |result| Message::OutputsChanged {
                mode,
                key: device.clone(),
                name: name.clone(),
                result,
            },
        );
        list
    }

    /// The outputs of the mode just chosen are known: the same one is used.
    fn outputs_changed(
        &mut self,
        mode: am_output::OpenMode,
        key: Option<String>,
        name: Option<String>,
        result: Result<Vec<am_output::DeviceInfo>, String>,
    ) -> Task<Message> {
        if mode != self.open_mode() {
            // Changed again in the meantime.
            return Task::none();
        }
        match result {
            Ok(devices) => self.devices = devices,
            Err(error) => self.error = Some(error),
        }
        let find = |wanted: Option<&str>| am_output::chosen(&self.devices, wanted?);
        let same = find(name.as_deref()).or_else(|| find(key.as_deref()));
        let device = same.map(|device| device.key.clone());
        self.services.config.lock().audio.device = device.clone();
        self.services.engine.reconfigure(mode, device);
        if !self.is_direct() {
            return Task::none();
        }
        // The song of now was brought to the format of the mixer when it was opened.
        let Some(id) = self.now.as_ref().map(|track| track.id.0.clone()) else {
            return Task::none();
        };
        if self.on_radio() || !matches!(self.transport, Transport::Playing | Transport::Paused) {
            return Task::none();
        }
        let format = self.config().apple_music.format;
        if !am_catalog::is_local(&id) && !self.is_downloaded(&id) {
            return self.open_again(id, format);
        }
        let catalog = self.services.catalog.clone_refs();
        Task::perform(
            async move {
                let path = match am_catalog::local_row(&id) {
                    Some(row) => catalog.local_path(row).await.map(Some),
                    None => catalog.offline_path(&id).await,
                };
                let source = SourceSlot::new();
                let error = match path {
                    Ok(Some(path)) => {
                        let open = move || am_audio::source::FileTrackSource::open(path);
                        match tokio::task::spawn_blocking(open).await {
                            Ok(Ok(opened)) => {
                                source.put(Box::new(opened));
                                None
                            }
                            Ok(Err(error)) => Some(error.to_string()),
                            Err(error) => Some(error.to_string()),
                        }
                    }
                    Ok(None) => Some("the file is gone".to_string()),
                    Err(error) => Some(error.to_string()),
                };
                Message::FormatOpened {
                    id,
                    format,
                    source,
                    error,
                }
            },
            |message| message,
        )
    }

    pub(crate) fn format_opened(
        &mut self,
        id: &str,
        format: am_core::AudioFormat,
        source: &SourceSlot,
        error: Option<String>,
    ) {
        if let Some(error) = error {
            // The song goes on as it was; the next one will be in the new format.
            tracing::warn!(%error, "the song was not opened in another format");
            return;
        }
        let still = self.now.as_ref().is_some_and(|now| now.id.0 == id)
            && self.config().apple_music.format == format
            && matches!(self.transport, Transport::Playing | Transport::Paused);
        if let Some(source) = source.take().filter(|_| still) {
            let source = self.ruled(id, source);
            let position = Duration::from_millis(self.position_ms);
            self.services
                .engine
                .resume(source, position, self.transport);
        }
    }

    pub(crate) fn update_settings(&mut self, message: Message) -> Task<Message> {
        match message {
            // Taken by the next song: the one playing is not interrupted.
            Message::SetFormat(format) => {
                let before =
                    std::mem::replace(&mut self.services.config.lock().apple_music.format, format);
                if before == format {
                    return Task::none();
                }
                self.sync_preloader();
                return self.reopen_in(format);
            }
            Message::ToggleBitPerfect => return self.toggle_bit_perfect(),
            Message::OutputsChanged {
                mode,
                key,
                name,
                result,
            } => return self.outputs_changed(mode, key, name, result),
            Message::SetTransition(transition) => {
                self.services.config.lock().audio.transition = transition;
            }
            Message::ToggleGapless => {
                let enabled = {
                    let mut config = self.services.config.lock();
                    config.audio.gapless = !config.audio.gapless;
                    config.audio.gapless
                };
                if !enabled {
                    self.forget_transition();
                }
            }
            Message::SetPreloadCount(count) => {
                let (min, max) = am_config::AppleMusicConfig::PRELOAD_RANGE;
                let count = count.clamp(min, max);
                self.services.config.lock().apple_music.preload_count = count;
                if count == 0 {
                    self.preloader.clear();
                } else {
                    self.sync_preloader();
                }
            }
            Message::SetFade(seconds) => {
                let (least, most) = am_config::AudioConfig::FADES;
                self.services.config.lock().audio.fade_secs = seconds.clamp(least, most);
            }
            Message::SetMixLength(length) => {
                self.services.config.lock().audio.mix_length = length;
            }
            Message::SetMixProfile(profile) => {
                self.services.config.lock().audio.mix_profile = profile;
            }
            Message::SetMixDrive(drive) => {
                self.services.config.lock().audio.mix_drive = drive;
            }
            Message::ToggleResume => {
                let mut config = self.services.config.lock();
                config.audio.resume_last_queue = !config.audio.resume_last_queue;
            }
            Message::ToggleRestartOnPrevious => {
                let mut config = self.services.config.lock();
                config.audio.restart_on_previous = !config.audio.restart_on_previous;
            }
            Message::PickFolder => {
                return Task::perform(
                    crate::local_editor::pick_folder(tr("Choose a music folder")),
                    Message::FolderPicked,
                );
            }
            Message::RescanFolders => {
                let folders = self
                    .library
                    .local_folders
                    .iter()
                    .map(PathBuf::from)
                    .collect();
                return self.scan_folders(folders);
            }
            Message::MeasureStorage => {
                let covers = self.services.paths.artwork_cache.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || Storage {
                            covers: artwork_disk::size(&covers),
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Message::StorageMeasured,
                );
            }
            Message::StorageMeasured(storage) => self.storage = Some(storage),
            Message::ClearCovers => {
                let covers = self.services.paths.artwork_cache.clone();
                return Task::perform(
                    async move {
                        let clear = move || artwork_disk::prune(&covers, 0);
                        let _ = tokio::task::spawn_blocking(clear).await;
                    },
                    |()| Message::MeasureStorage,
                );
            }
            Message::OpenLogs => {
                if let Err(error) = am_platform::reveal_path(&self.services.paths.log_dir) {
                    self.error = Some(error.to_string());
                }
            }
            Message::ClearHistory => {
                let db = self.db();
                return Task::perform(
                    async move {
                        db.clear_history().await.map_err(|e| e.to_string())?;
                        crate::collections::load(db).await
                    },
                    Message::CollectionsLoaded,
                );
            }
            Message::LoadListening => {
                return Task::perform(
                    listening(self.db(), chrono::Local::now().date_naive()),
                    Message::ListeningLoaded,
                );
            }
            Message::ListeningLoaded(Ok(listening)) => self.listening = Some(listening),
            Message::ListeningLoaded(Err(error)) => {
                tracing::warn!(%error, "listening counts not available");
            }
            _ => {}
        }
        Task::none()
    }

    /// Adds the songs found in `folders` to the library.
    pub(crate) fn scan_folders(&mut self, folders: Vec<PathBuf>) -> Task<Message> {
        if folders.is_empty() {
            return Task::none();
        }
        let db = self.db();
        let library = self.services.config.lock().library.clone();
        let config = am_local::ScanConfig {
            extensions: library.extensions,
            min_file_bytes: library.min_file_bytes,
            max_depth: 24,
            max_files: 200_000,
        };
        Task::perform(
            async move {
                let (mut found, mut missing) = (0, Vec::new());
                for folder in folders {
                    match am_local::scan_folder(&db, &folder, &config).await {
                        Ok(report) => found += report.imported,
                        // One on a disk that is not connected must not stop the others.
                        Err(error) => missing.push(error.to_string()),
                    }
                }
                if !missing.is_empty() {
                    return Err(missing.join("\n"));
                }
                Ok(match found {
                    0 => tr("No new songs").to_string(),
                    1 => tr("1 song found").to_string(),
                    found => fill("{0} songs found", &[&found]),
                })
            },
            Message::Scanned,
        )
    }

    /// The engine measures itself only while its page is open.
    pub(crate) fn follow_diagnostics(&mut self) {
        let on = self.screen == Screen::Diagnostics;
        if self.debug != on {
            self.debug = on;
            self.services.engine.set_debug(on);
            if !on {
                self.stats = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn listening_resolves_the_same_song_in_every_period() {
        let db = am_db::Db::open_memory().await.unwrap();
        let track: Track = serde_json::from_value(serde_json::json!({
            "id": "one", "title": "Song", "artist": "Artist", "album": "Album",
            "qualities": [], "has_lyrics": false, "is_favourite": false
        }))
        .unwrap();
        crate::collections::remember(&db, &track).await.unwrap();
        db.record_play(KIND, track.id.as_str(), 0, false)
            .await
            .unwrap();
        let (_, when) = db.play_stats(track.id.as_str()).await.unwrap();
        let utc = chrono::NaiveDateTime::parse_from_str(&when.unwrap(), "%F %T").unwrap();
        let day = utc.and_utc().with_timezone(&chrono::Local).date_naive();
        for view in listening(db, day).await.unwrap() {
            assert_eq!(view.most_played, [(track.clone(), 1)]);
        }
    }

    #[tokio::test]
    async fn listening_keeps_unresolved_plays_in_the_totals() {
        let db = am_db::Db::open_memory().await.unwrap();
        db.record_play(KIND, "missing", 0, false).await.unwrap();
        let (_, when) = db.play_stats("missing").await.unwrap();
        let utc = chrono::NaiveDateTime::parse_from_str(&when.unwrap(), "%F %T").unwrap();
        let day = utc.and_utc().with_timezone(&chrono::Local).date_naive();
        for view in listening(db.clone(), day).await.unwrap() {
            assert_eq!((view.plays, view.songs), (1, 1));
            assert!(view.most_played.is_empty());
        }

        let month = if day.month() == 1 { 2 } else { 1 };
        let another_month = NaiveDate::from_ymd_opt(day.year(), month, 1).unwrap();
        let [all, year, month] = listening(db.clone(), another_month).await.unwrap();
        assert_eq!((all.plays, year.plays, month.plays), (1, 1, 0));
        let [all, year, month] = listening(db, another_month + Months::new(12))
            .await
            .unwrap();
        assert_eq!((all.plays, year.plays, month.plays), (1, 0, 0));
    }
}
