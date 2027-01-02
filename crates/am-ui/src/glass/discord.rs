//! Rich Presence preferences use the same rows and switches as playback.
mod extras;

use std::rc::Rc;

use am_config::{DiscordConfig, DiscordDisplay, DiscordFormat, DiscordPause};
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;

use super::settings::{button, choice, group, row, switch};
use super::GlassApp;
use crate::discord::{
    application_id, eligible, preview, sung_now, valid_id, valid_template, Status,
};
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
            extras::send_to(ui, config, &mut changed);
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
            let text = tr("In place of the artist.");
            if switch(
                ui,
                tr("Composer for Classical Music"),
                text,
                config.composer,
            ) {
                changed.composer = !config.composer;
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
                DiscordPause::Always,
            ];
            let labels = [
                tr("Hide"),
                &fill("{0} seconds", &[&30]),
                &fill("{0} minutes", &[&5]),
                tr("Always"),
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
                tr("Share public album artwork."),
                config.artwork,
            ) {
                changed.artwork = !config.artwork;
            }
            let text = tr("Under the song and the artist.");
            if config.artwork && switch(ui, tr("Album Title"), text, config.album_title) {
                changed.album_title = !config.album_title;
            }
            let text = tr("On the corner of the cover.");
            if switch(ui, tr("Apple Music Icon"), text, config.logo) {
                changed.logo = !config.logo;
            }
            if switch(
                ui,
                tr("Playback Progress"),
                tr("When paused, hover over the badge to see the time."),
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
            let text = tr("Add a button for the artist. Discord shows two buttons at most.");
            if switch(ui, tr("Show Artist"), text, config.artist_link) {
                changed.artist_link = !config.artist_link;
            }
        });
        extras::lyrics(ui, config, &mut changed);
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
        let image = cached.cover_keys.as_ref().and_then(|keys| {
            keys.iter()
                .find_map(|key| self.covers.get(key).map(|cover| cover.image))
        });
        let (ink, soft) = (ui.surface.text_color(), ui.surface.secondary_color());
        let width = ui.available_width();
        let inner = (width - 36.0).max(1.0);
        let side = if inner >= 230.0 { 64.0 } else { 44.0 };
        let inset = if inner >= 130.0 { side + 14.0 } else { 0.0 };
        let room = inner - inset;
        let height = 19.0 * lines.iter().filter(|line| !line.is_empty()).count() as f32;
        let header = height.max(side);
        let button_style = TextStyle::new(13.0).weight(Weight::Medium);
        let split = cached.buttons.len() == 2
            && cached.buttons.iter().all(|label| {
                ui.layout_text(label, &button_style).size.x + 24.0 <= (inner - 8.0) * 0.5
            });
        let rows = if split { 1 } else { cached.buttons.len() };
        let progress = if cached.progress.is_some() { 26.0 } else { 0.0 };
        let area = ui.allocate(vec2(width, header + progress + rows as f32 * 34.0 + 26.0));
        let left = area.min.x + 18.0;
        let center = area.min.y + 13.0 + header * 0.5;
        if inset > 0.0 {
            let tile = rect(left, center - side * 0.5, side, side);
            let image = image.or_else(|| preview_icon(ui.ctx, false));
            widgets::cover(ui, tile, image, 8.0, app.dark);
            if cached.badge {
                let badge = rect(tile.max.x - 17.0, tile.max.y - 17.0, 22.0, 22.0);
                if let Some(icon) = preview_icon(ui.ctx, true) {
                    widgets::cover(ui, badge, Some(icon), 11.0, app.dark);
                }
            }
        }
        let mut pos = vec2(left + inset, center - height * 0.5);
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
        let mut top = center + header * 0.5;
        if let Some(bar) = &cached.progress {
            bar.draw(ui, rect(left, top + 6.0, inner, 20.0));
            top += progress;
        }
        // A read-only illustration of the buttons other listeners see.
        // Keep it a single accessible label, with no pretend click targets.
        let button_width = if split { (inner - 8.0) * 0.5 } else { inner };
        for (index, label) in cached.buttons.iter().enumerate() {
            let x = if split {
                index as f32 * (button_width + 8.0)
            } else {
                0.0
            };
            let button = rect(left + x, top + 7.0, button_width, 27.0);
            let layout = ui.layout_text(
                label,
                &button_style.truncate((button_width - 12.0).max(1.0)),
            );
            ui.painter().fill(button, 7.0, ink.alpha(0.08));
            ui.painter().text_centered(button, &layout, ink, 1.0);
            if !split {
                top += 34.0;
            }
        }
        if ui.interact(id, area, Sense::Hover).hovered {
            tooltip(ui.ctx, id, area, &cached.status);
        }
        if let Some(node) = ui.access(id, Role::Label, area) {
            node.label(cached.label.as_str());
        }
    }
}

/// Both icons ship with the player. Never load a preview over the network.
fn preview_icon(ctx: &mut Context, paused: bool) -> Option<ImageId> {
    let key = crate::glyphs::image_key(("discord-preview-icon", paused));
    if let Some(image) = ctx.try_get::<ImageId>(key) {
        return Some(image);
    }
    let image = if paused {
        let icon = image::load_from_memory(include_bytes!("../../assets/discord-pause.png"))
            .ok()?
            .into_rgba8();
        ctx.add_image(icon.width(), icon.height(), icon.into_raw())
    } else {
        let icon = crate::app_icon::load()?;
        ctx.add_image(icon.width, icon.height, icon.rgba)
    };
    ctx.set(key, image);
    Some(image)
}

struct PreviewProgress {
    elapsed: String,
    total: String,
    fraction: f32,
}

impl PreviewProgress {
    fn new((position, duration): (u64, u64)) -> Self {
        Self {
            elapsed: am_platform::format_duration(Some(position)),
            total: am_platform::format_duration(Some(duration)),
            fraction: (position as f32 / duration.max(1) as f32).min(1.0),
        }
    }

    fn draw(&self, ui: &mut Ui, area: Rect) {
        let ink = ui.surface.text_color();
        let soft = ui.surface.secondary_color();
        let style = TextStyle::new(11.5).truncate((area.width() * 0.4).max(1.0));
        let elapsed = ui.layout_text(&self.elapsed, &style);
        let total = ui.layout_text(&self.total, &style);
        let y = area.center().y - elapsed.size.y * 0.5;
        ui.painter().text(vec2(area.min.x, y), &elapsed, soft);
        ui.painter()
            .text(vec2(area.max.x - total.size.x, y), &total, soft);
        let width = area.width() - elapsed.size.x - total.size.x - 16.0;
        if width > 0.0 {
            let bar = rect(
                area.min.x + elapsed.size.x + 8.0,
                area.center().y - 2.0,
                width,
                4.0,
            );
            ui.painter().fill(bar, Corner::Capsule, ink.alpha(0.16));
            if self.fraction > 0.0 {
                let filled = rect(bar.min.x, bar.min.y, width * self.fraction, bar.height());
                ui.painter().fill(filled, Corner::Capsule, ink);
            }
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
    words: Option<String>,
    language: usize,
    lines: [String; 5],
    status: String,
    badge: bool,
    buttons: Vec<&'static str>,
    progress: Option<PreviewProgress>,
    label: String,
    cover_keys: Option<[String; 2]>,
    cover_revision: Option<u64>,
}

impl PreviewText {
    fn get(ui: &mut Ui, id: Id, app: &App, config: &DiscordConfig) -> Rc<Self> {
        let song = eligible(app);
        let track = song.map(|(track, _)| track);
        let source = song.map(|(_, source)| *source);
        let paused = app.transport == am_audio::Transport::Paused;
        let time = (song.is_some() && config.progress)
            .then(|| (app.position_ms / 1000, app.duration_ms()));
        let words = sung_now(app, config);
        let language = lang::current();
        if let Some(cached) = ui.ctx.try_get::<Rc<Self>>(id) {
            if cached.language == language
                && cached
                    .cover_revision
                    .is_none_or(|revision| revision == app.library_revision)
                && cached.paused == paused
                && cached.time == time
                && cached.words.as_deref() == words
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
        let cover_revision = track
            .filter(|_| !view.sample)
            .and_then(|track| data.cover_revision(track, app.library_revision));
        let cover_keys = data.image.as_ref().map(|(art, _)| {
            [ARTWORK_DETAIL_SIZE, ARTWORK_THUMBNAIL_SIZE]
                .map(|size| artwork_cache_key(&art.sized(size)))
        });
        let status = format!("{} · {}", tr("Status Line"), data.status());
        let buttons = data
            .buttons
            .iter()
            .map(|(label, _, _)| *label)
            .collect::<Vec<_>>();
        let progress = view.time.map(PreviewProgress::new);
        let badge = data.pause.is_some();
        let lines = [
            caption.to_owned(),
            view.content.details,
            view.content.state,
            view.content.third,
            view.content.pause.unwrap_or_default(),
        ];
        let mut label = lines
            .iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(bar) = &progress {
            label.push_str(&format!("\n{} / {}", bar.elapsed, bar.total));
        }
        for text in &buttons {
            label.push('\n');
            label.push_str(text);
        }
        label.push('\n');
        label.push_str(&status);
        let cached = Rc::new(Self {
            status,
            config: config.clone(),
            track: track.cloned(),
            source,
            paused,
            time,
            words: words.map(Into::into),
            language,
            lines,
            badge,
            progress,
            buttons,
            label,
            cover_keys,
            cover_revision,
        });
        ui.ctx.set(id, cached.clone());
        cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_bar_and_embedded_icons_need_no_player_or_network() {
        let bar = PreviewProgress::new((54_000, 216_000));
        assert_eq!(bar.elapsed, "0:54");
        assert_eq!(bar.total, "3:36");
        assert!((bar.fraction - 0.25).abs() < f32::EPSILON);
        let mut context = Context::new();
        let logo = preview_icon(&mut context, false).unwrap();
        let badge = preview_icon(&mut context, true).unwrap();
        assert_ne!(logo, badge);
        assert_eq!(preview_icon(&mut context, true), Some(badge));
    }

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
        assert_ne!(
            shown.progress.as_ref().unwrap().elapsed,
            next.progress.as_ref().unwrap().elapsed
        );
        app.transport = am_audio::Transport::Paused;
        config.paused = DiscordPause::Brief;
        let paused = PreviewText::get(&mut ui, id, &app, &config);
        assert!(paused.badge && paused.progress.is_none());
        assert_eq!(paused.lines[1..3], shown.lines[1..3]);
        assert!(paused.label.contains(tr("Paused")));
        config.progress = false;
        let private = PreviewText::get(&mut ui, id, &app, &config);
        assert_eq!(private.lines[4], tr("Paused"));
        config
            .excluded_songs
            .clone_from(&app.now.as_ref().unwrap().title);
        let hidden = PreviewText::get(&mut ui, id, &app, &config);
        assert!(hidden.cover_keys.is_none());
        assert!(!hidden.badge);
        assert_ne!(shown.lines[1], hidden.lines[1]);
        drop(app);
        services.engine.shutdown();
    }
}
