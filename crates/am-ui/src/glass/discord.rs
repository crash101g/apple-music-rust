//! Rich Presence preferences use the same rows and switches as playback.
use std::rc::Rc;

use am_config::{DiscordConfig, DiscordDisplay, DiscordFormat, DiscordPause};
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

use super::settings::{button, choice, group, row, switch};
use super::GlassApp;
use crate::discord::{application_id, eligible, preview, valid_id, valid_template, Status};
use crate::lang::{fill, tr};
use crate::{
    artwork_cache_key, lang, widgets, App, Message, ARTWORK_DETAIL_SIZE, ARTWORK_THUMBNAIL_SIZE,
};

fn actions(ui: &mut Ui, title: &str, notice: &str, ready: bool) -> Option<bool> {
    row(ui, title, notice, 230.0, |ui, width| {
        ui.row_in_rect("discord-actions", ui.max_rect, |ui| {
            ui.spacing = 8.0;
            let each = (width - ui.spacing) / 2.0;
            let cancel = ui.add(Button::new(tr("Cancel")).width(each)).clicked();
            let save = ui.add_enabled(ready, |ui| {
                ui.add(Button::new(tr("Save")).width(each)).clicked()
            });
            (cancel || (ready && save)).then_some(!cancel)
        })
    })
}

impl GlassApp {
    pub(super) fn discord_settings(
        &mut self,
        ui: &mut Ui,
        app: &App,
        config: &am_config::Config,
        status: Status,
    ) {
        let paused = config.paused_sharing;
        let config = &config.discord;
        let mut changed = config.clone();
        group(ui, "Discord", |ui| {
            self.discord_preview(ui, app, config);
            self.discord_connection(ui, &mut changed, status, paused);
        });
        group(ui, tr("Profile Text"), |ui| {
            let formats = [
                DiscordFormat::Song,
                DiscordFormat::Album,
                DiscordFormat::Custom,
            ];
            let labels = [tr("Song"), tr("Album"), tr("Custom")];
            if let Some(i) = choice(
                ui,
                tr("Format|discord"),
                "",
                formats
                    .iter()
                    .position(|f| *f == config.format)
                    .unwrap_or(0),
                &labels,
            ) {
                changed.format = formats[i];
            }
            if config.format == DiscordFormat::Custom {
                self.discord_fields(ui, app, &mut changed, true);
            } else if switch(
                ui,
                tr("Audio Quality|discord"),
                tr("Show the format actually playing."),
                config.quality,
            ) {
                changed.quality = !config.quality;
            }
            let display = [
                DiscordDisplay::App,
                DiscordDisplay::Song,
                DiscordDisplay::Artist,
            ];
            let labels = [tr("App"), tr("Line 1"), tr("Line 2")];
            if let Some(i) = choice(
                ui,
                tr("Status Line"),
                tr("What appears beside your name in Discord."),
                display
                    .iter()
                    .position(|d| *d == config.display)
                    .unwrap_or(0),
                &labels,
            ) {
                changed.display = display[i];
            }
        });
        group(ui, tr("Sharing Options"), |ui| {
            let pause = [
                DiscordPause::Hide,
                DiscordPause::Brief,
                DiscordPause::Extended,
            ];
            let labels = [
                tr("Hide"),
                &fill("{0} seconds", &[&30]),
                &fill("{0} minutes", &[&5]),
            ];
            if let Some(i) = choice(
                ui,
                tr("When Paused"),
                tr("How long a paused song stays on your profile."),
                pause.iter().position(|p| *p == config.paused).unwrap_or(0),
                &labels,
            ) {
                changed.paused = pause[i];
            }
            if switch(
                ui,
                tr("Album Cover"),
                tr("Share public album artwork and the album title."),
                config.artwork,
            ) {
                changed.artwork = !config.artwork;
            }
            if switch(
                ui,
                tr("Playback Progress"),
                tr("Time stays still when paused."),
                config.progress,
            ) {
                changed.progress = !config.progress;
            }
            if switch(
                ui,
                tr("Listen on Apple Music"),
                tr("Add a button for songs with a public Apple Music link. Discord shows it only to other people."),
                config.link,
            ) {
                changed.link = !config.link;
            }
            if switch(
                ui,
                tr("Show Album"),
                tr("Add a button for albums with a public Apple Music link."),
                config.album_link,
            ) {
                changed.album_link = !config.album_link;
            }
        });
        group(ui, tr("Privacy|discord"), |ui| {
            if switch(
                ui,
                tr("Catalog Songs Only"),
                tr("Hide songs without a public Apple Music ID."),
                config.public_only,
            ) {
                changed.public_only = !config.public_only;
            }
            if switch(ui, tr("Hide Explicit Songs"), "", config.hide_explicit) {
                changed.hide_explicit = !config.hide_explicit;
            }
            self.discord_fields(ui, app, &mut changed, false);
        });
        if changed != *config {
            self.send(Message::SetDiscord(changed));
        }
    }

    fn discord_connection(
        &mut self,
        ui: &mut Ui,
        config: &mut DiscordConfig,
        status: Status,
        paused: bool,
    ) {
        let edit = Id::new("discord-application-id");
        let current = application_id(config);
        if let Some(mut draft) = ui.ctx.get::<Option<String>>(edit) {
            let help = tr("Create a Discord application and copy its public ID. No token or password is needed.");
            if button(ui, tr("Discord Developer Portal"), help, tr("Open")) {
                self.send(Message::OpenLink(
                    "https://discord.com/developers/applications".into(),
                ));
            }
            if self.discord_input(ui, tr("Application ID"), "", &mut draft) {
                // Never extract an ID from a pasted token or URL.
                draft = draft.trim().to_string();
                if !draft.bytes().all(|b| b.is_ascii_digit()) || draft.len() > 20 {
                    draft.clear();
                }
                ui.ctx.set(edit, Some(draft.clone()));
            }
            let ready = valid_id(&draft);
            let notice = if !ready && !draft.is_empty() {
                tr("Check the application ID.")
            } else {
                tr("After saving, turn on Rich Presence to share.")
            };
            if let Some(save) = actions(ui, tr("Rich Presence"), notice, ready) {
                ui.ctx.set(edit, None::<String>);
                if save {
                    config.application_id = draft;
                    config.enabled = false;
                }
            }
            return;
        }
        let intro = tr("Show the song and artist on your Discord profile. Local files and live radio stay private.");
        if !valid_id(current) {
            if button(ui, tr("Rich Presence"), intro, tr("Set Up Discord")) {
                ui.ctx.set(edit, Some(String::new()));
            }
            return;
        }
        let notice = match status {
            _ if paused => tr("Sharing is paused"),
            _ if !config.enabled => intro,
            Status::Waiting => tr("Waiting for the Discord desktop app…"),
            Status::Ready => tr("Connected. Start a song to share it."),
            Status::Sharing => tr("Sharing your music on Discord."),
            Status::Rejected => tr("Discord declined the activity. Check the application ID."),
        };
        if button(ui, tr("Application ID"), current, tr("Change")) {
            ui.ctx.set(edit, Some(current.to_owned()));
        }
        if switch(ui, tr("Rich Presence"), notice, config.enabled) {
            config.enabled = !config.enabled;
        }
    }

    fn discord_input(&mut self, ui: &mut Ui, label: &str, help: &str, draft: &mut String) -> bool {
        let response = row(ui, label, help, 275.0, |ui, width| {
            ui.add(TextEdit::new(draft).width(width))
        });
        ui.ctx.access_label(response.id, label);
        self.text_editing |= response.focused;
        response.changed()
    }

    /// Do not broadcast half-typed metadata or lift an exclusion mid-edit.
    fn discord_fields(&mut self, ui: &mut Ui, app: &App, config: &mut DiscordConfig, custom: bool) {
        let edit = ui.make_id(("discord-draft", custom));
        let (first, second, a, b, hint) = if custom {
            (
                config.first_line.as_ref(),
                config.second_line.as_ref(),
                tr("Line 1"),
                tr("Line 2"),
                tr("Use {song}, {artist}, {album} or {quality}."),
            )
        } else {
            (
                config.excluded_songs.as_str(),
                config.excluded_artists.as_str(),
                tr("Excluded Songs|discord"),
                tr("Excluded Artists|discord"),
                tr("Separate titles or artist names with a semicolon."),
            )
        };
        let (mut one, mut two) = ui
            .ctx
            .get::<Option<(String, String)>>(edit)
            .unwrap_or_else(|| (first.to_owned(), second.to_owned()));
        let mut typing = self.discord_input(ui, a, hint, &mut one);
        let help = if custom {
            ""
        } else {
            tr("Matches any part of the artist credit.")
        };
        typing |= self.discord_input(ui, b, help, &mut two);
        if one == first && two == second {
            if typing {
                ui.ctx.set(edit, None::<(String, String)>);
            }
            return;
        }
        let valid = !custom || (valid_template(&one) && valid_template(&two));
        let mut draft = config.clone();
        if custom {
            draft.first_line = one.clone().into();
            draft.second_line = two.clone().into();
        } else {
            draft.excluded_songs.clone_from(&one);
            draft.excluded_artists.clone_from(&two);
        }
        if valid {
            self.discord_preview(ui, app, &draft);
        }
        let help = if valid {
            ""
        } else {
            tr("Check the tags and use up to 128 characters per line.")
        };
        if let Some(save) = actions(ui, tr("Rich Presence"), help, valid) {
            ui.ctx.set(edit, None::<(String, String)>);
            if save {
                *config = draft;
            }
        } else if typing {
            ui.ctx.set(edit, Some((one, two)));
        }
    }

    fn discord_preview(&self, ui: &mut Ui, app: &App, config: &DiscordConfig) {
        let id = ui.make_id("discord-preview");
        let cached = PreviewText::get(ui, id, app, config);
        let lines = cached.lines.each_ref().map(String::as_str);
        let show_cover = cached.show_cover;
        let image = cached.cover_keys.as_ref().and_then(|keys| {
            keys.iter()
                .find_map(|key| self.covers.get(key).map(|cover| cover.image))
        });
        let (ink, soft) = (ui.surface.text_color(), ui.surface.secondary_color());
        let width = ui.available_width();
        let inset = if show_cover { 80.0 } else { 0.0 };
        let room = (width - 36.0 - inset).max(1.0);
        let height = 19.0 * lines.iter().filter(|line| !line.is_empty()).count() as f32;
        let area = ui.allocate(vec2(width, height.max(68.0) + 26.0));
        if show_cover {
            let tile = rect(area.min.x + 18.0, area.center().y - 34.0, 68.0, 68.0);
            widgets::cover(ui, tile, image, 8.0, app.dark);
        }
        let mut pos = vec2(area.min.x + 18.0 + inset, area.center().y - height * 0.5);
        for (i, text) in lines
            .into_iter()
            .enumerate()
            .filter(|(_, line)| !line.is_empty())
        {
            let (size, weight, color) = match i {
                1 => (15.5, Weight::Semibold, ink),
                2 => (14.0, Weight::Regular, ink),
                _ => (12.5, Weight::Regular, soft),
            };
            let layout = ui.layout_text(text, &TextStyle::new(size).weight(weight).truncate(room));
            ui.painter().text(pos, &layout, color);
            pos.y += 19.0;
        }
        if let Some(node) = ui.access(id, Role::Label, area) {
            node.label(lines.join("\n"));
        }
    }
}

/// Keep only the latest rendered text in this group. While a song advances,
/// rebuild once a second at most. A late cover can still appear immediately.
struct PreviewText {
    config: DiscordConfig,
    track: Option<am_core::Track>,
    source: Option<am_core::SourceQuality>,
    paused: bool,
    time: Option<(u64, Option<u64>)>,
    language: usize,
    lines: [String; 5],
    show_cover: bool,
    cover_keys: Option<[String; 2]>,
}

impl PreviewText {
    fn get(ui: &mut Ui, id: Id, app: &App, config: &DiscordConfig) -> Rc<Self> {
        let song = eligible(app);
        let track = song.map(|(track, _)| track);
        let source = song.map(|(_, source)| *source);
        let paused = app.transport == am_audio::Transport::Paused;
        let time = (song.is_some() && config.progress)
            .then(|| (app.position_ms / 1000, app.duration_ms()));
        let language = lang::current();
        if let Some(cached) = ui.ctx.try_get::<Rc<Self>>(id) {
            if cached.language == language
                && cached.paused == paused
                && cached.time == time
                && cached.source == source
                && cached.track.as_ref() == track
                && &cached.config == config
            {
                return cached;
            }
        }
        let view = preview(app, config);
        let data = &view.content;
        let caption = if view.hidden {
            tr("Song hidden · Sample preview")
        } else if view.sample {
            tr("Sample Preview")
        } else {
            tr("Preview")
        };
        let cover_keys = data
            .image
            .as_ref()
            .and_then(|_| track?.artwork.as_ref())
            .map(|art| {
                [ARTWORK_DETAIL_SIZE, ARTWORK_THUMBNAIL_SIZE]
                    .map(|size| artwork_cache_key(&art.sized(size)))
            });
        let show_cover = data.image.is_some() || (view.sample && config.artwork);
        let status = format!("{}  ·  {}", caption, data.status());
        let buttons = data
            .buttons
            .iter()
            .map(|(label, _, _)| *label)
            .collect::<Vec<_>>()
            .join("  ·  ");
        let info = [&data.album[..], view.time.as_deref().unwrap_or("")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        let lines = [
            status,
            view.content.details,
            view.content.state,
            info,
            buttons,
        ];
        let cached = Rc::new(Self {
            config: config.clone(),
            track: track.cloned(),
            source,
            paused,
            time,
            language,
            lines,
            show_cover,
            cover_keys,
        });
        ui.ctx.set(id, cached.clone());
        cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preview_reuses_unchanged_text_and_drops_private_artwork() {
        let services = crate::glass::preview_tests::services().await;
        let preview = crate::glass::preview_tests::preview_app(services.clone());
        *services.apple.write() = Some(std::sync::Arc::new(
            am_applemusic::AppleClient::new(Default::default()).unwrap(),
        ));
        let mut app = preview.app.lock();
        app.trust_library();
        app.now
            .as_mut()
            .unwrap()
            .artwork
            .as_mut()
            .unwrap()
            .url_template =
            "https://is1-ssl.mzstatic.com/image/thumb/Music123/title/{w}x{h}bb.jpg".into();
        app.transport = am_audio::Transport::Playing;
        app.path.source = Some(am_core::SourceQuality::new(
            am_core::Codec::Alac,
            am_core::SampleKind::S16,
            44_100,
            am_core::ChannelLayout::Stereo,
        ));
        let mut ctx = Context::new();
        let id = Id::new("discord-preview");
        let mut ui = Ui::new(&mut ctx, 0, id, rect(0.0, 0.0, 390.0, 920.0));
        let mut config = DiscordConfig::default();
        let shown = PreviewText::get(&mut ui, id, &app, &config);
        assert!(shown.cover_keys.is_some());
        for _ in 0..60 {
            app.position_ms += 10;
            let next = PreviewText::get(&mut ui, id, &app, &config);
            assert!(Rc::ptr_eq(&shown, &next));
        }
        app.position_ms += 500;
        let next = PreviewText::get(&mut ui, id, &app, &config);
        assert_ne!(shown.lines[3], next.lines[3]);
        config
            .excluded_songs
            .clone_from(&app.now.as_ref().unwrap().title);
        let hidden = PreviewText::get(&mut ui, id, &app, &config);
        assert!(hidden.cover_keys.is_none());
        assert_ne!(shown.lines[1], hidden.lines[1]);
        drop(app);
        services.engine.shutdown();
    }
}
