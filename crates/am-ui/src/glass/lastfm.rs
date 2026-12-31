//! Last.fm in Settings. The API fields exist only while setting up a
//! personal registration, and never pass through the general settings file.

use rust_glass::prelude::*;

use super::settings::{button, choice, group, row, switch};
use super::{Confirm, GlassApp};
use crate::lang::{fill, tr};
use crate::lastfm::{link, Action, Exclusion, Keys, LastFm, Profile, Timing};
use crate::{App, Message};

fn buttons(ui: &mut Ui, title: &str, text: &str, labels: [&str; 2]) -> Option<usize> {
    row(ui, title, text, 264.0, |ui, width| {
        ui.row_in_rect("lastfm-buttons", ui.max_rect, |ui| {
            ui.spacing = 8.0;
            let mut clicked = None;
            for (i, label) in labels.iter().enumerate() {
                let control = Button::new(label).width((width - 8.0) / 2.0);
                let control = if i == 1 && labels[0] == tr("Cancel") && ui.ctx.theme.dark {
                    control.prominent()
                } else {
                    control
                };
                if ui.add(control).clicked() {
                    clicked = Some(i);
                }
            }
            clicked
        })
    })
}

impl GlassApp {
    fn lastfm_love_switch(&mut self, ui: &mut Ui, enabled: bool) {
        let text = tr("Love songs on Last.fm when you favourite them or play a favourite. Removing a favourite won’t unlove it.");
        if switch(ui, tr("Love Favourites"), text, enabled) {
            self.send(Message::LastFm(Action::SyncFavourites));
        }
    }

    pub(super) fn lastfm_settings(&mut self, ui: &mut Ui, app: &App) {
        let service = &app.lastfm;
        let notice = service.notice();
        group(ui, "Last.fm", |ui| {
            if service.storage_failed() {
                self.lastfm_form = None;
                match buttons(
                    ui,
                    tr("Account"),
                    notice.unwrap_or_default(),
                    [tr("Try Again"), tr("Disconnect")],
                ) {
                    Some(0) => self.send(Message::LastFm(Action::Retry)),
                    Some(_) => self.confirm = Some(Confirm::LastFm(Action::Disconnect)),
                    None => {}
                }
            } else if service.sharing_paused {
                self.lastfm_form = None;
                let text = tr("Resume sharing in Integrations to use Last.fm.");
                if let Some(profile) = &service.profile {
                    if button(ui, &profile.name, text, tr("Disconnect")) {
                        self.confirm = Some(Confirm::LastFm(Action::Disconnect));
                    }
                } else {
                    row(ui, tr("Connect to Last.fm"), text, 0.0, |_, _| {});
                }
            } else if let Some(seconds) = service.sign_in_wait() {
                // Refresh only while this page and its countdown are visible.
                ui.ctx
                    .request_repaint_after(std::time::Duration::from_secs(1));
                let time = am_platform::format_duration(Some(seconds * 1000));
                let text = fill("Retry in {0}", &[&time]);
                let title = tr("Connect to Last.fm");
                if service.authorizing() {
                    if button(ui, title, &text, tr("Cancel")) {
                        self.send(Message::LastFm(Action::Cancel));
                    }
                } else if let Some(profile) = &service.profile {
                    if button(ui, &profile.name, &text, tr("Disconnect")) {
                        self.confirm = Some(Confirm::LastFm(Action::Disconnect));
                    }
                } else {
                    row(ui, title, &text, 0.0, |_, _| {});
                }
            } else if service.authorizing() {
                self.lastfm_form = None;
                let title = tr("Connect to Last.fm");
                if service.waiting_for_browser() {
                    if button(
                        ui,
                        tr("Waiting for Approval"),
                        tr("Approve access in your browser, then return here."),
                        tr("Cancel"),
                    ) {
                        self.send(Message::LastFm(Action::Cancel));
                    }
                } else if service.can_finish() {
                    let text = tr("Approve access in your browser, then return here.");
                    if button(ui, tr("Waiting for Approval"), text, tr("Open Browser")) {
                        self.send(Message::LastFm(Action::OpenApproval));
                    }
                    match buttons(
                        ui,
                        title,
                        notice.unwrap_or_default(),
                        [tr("Cancel"), tr("Finish")],
                    ) {
                        Some(0) => self.send(Message::LastFm(Action::Cancel)),
                        Some(_) => self.send(Message::LastFm(Action::Finish)),
                        None => {}
                    }
                } else if button(ui, title, tr("Connecting…"), tr("Cancel")) {
                    self.send(Message::LastFm(Action::Cancel));
                }
            } else if self.lastfm_form.is_some()
                && !service.profile.as_ref().is_some_and(Profile::connected)
            {
                self.lastfm_setup(ui, notice);
                if service.profile.is_none() {
                    self.lastfm_love_switch(ui, service.love_on_connect);
                }
            } else if let Some(profile) = &service.profile {
                self.lastfm_form = None;
                self.lastfm_account(ui, service, profile, notice);
            } else {
                let keys = Keys::configured();
                let title = tr("Connect to Last.fm");
                let connect = keys.is_some() && !service.needs_keys();
                let text = notice.unwrap_or_else(|| {
                    if connect {
                        tr("Show what you’re playing and save your listening history on Last.fm.")
                    } else {
                        tr("This build needs an app registration for direct Last.fm scrobbling.")
                    }
                });
                let label = if connect { tr("Connect") } else { tr("Set Up") };
                if button(ui, title, text, label) {
                    if let Some(keys) = keys.filter(|_| connect) {
                        self.send(Message::LastFm(Action::WebConnect(keys.clone())));
                    } else {
                        self.lastfm_form = Some(Keys::default());
                    }
                }
                self.lastfm_love_switch(ui, service.love_on_connect);
            }
        });
        let Some(profile) = service.profile.as_ref().filter(|p| p.connected()) else {
            return;
        };
        if service.sharing() {
            group(ui, tr("Sharing"), |ui| {
                self.lastfm_sharing(ui, app, profile)
            });
        }
        if !service.storage_failed() && !profile.exclusions.is_empty() {
            self.lastfm_exclusions(ui, profile);
        }
    }

    fn lastfm_setup(&mut self, ui: &mut Ui, notice: Option<&str>) {
        let text =
            tr("Use your own Last.fm registration. Creating a new one requires Last.fm Pro.");
        if button(ui, tr("Personal API Keys"), text, tr("Get API Key")) {
            self.send(Message::OpenLink(
                "https://www.last.fm/api/account/create".into(),
            ));
        }
        let Some(form) = &mut self.lastfm_form else {
            return;
        };
        for (label, value) in [
            (tr("API Key"), &mut form.key),
            (tr("Shared Secret"), &mut form.secret),
        ] {
            let input = row(ui, label, "", 308.0, |ui, width| {
                ui.add(TextEdit::new(value).password().width(width))
            });
            self.text_editing |= input.focused;
            ui.ctx.access_label(input.id, label);
            if input.changed() {
                value.retain(|c| !c.is_whitespace());
            }
        }
        let id = Id::new("lastfm-manual-approval");
        let mut manual = ui.ctx.get::<bool>(id);
        if switch(
            ui,
            tr("Manual Finish"),
            tr("For older registrations that can’t return to the player automatically."),
            manual,
        ) {
            manual = !manual;
            ui.ctx.set(id, manual);
        }
        let text = notice.unwrap_or_else(|| {
            tr("Show what you’re playing and save your listening history on Last.fm.")
        });
        match buttons(
            ui,
            tr("Connect to Last.fm"),
            text,
            [tr("Cancel"), tr("Connect")],
        ) {
            Some(0) => {
                self.lastfm_form = None;
                self.send(Message::LastFm(Action::Cancel));
            }
            Some(_) => {
                let keys = form.clone();
                self.send(Message::LastFm(if manual {
                    Action::Connect(keys)
                } else {
                    Action::WebConnect(keys)
                }));
            }
            None => {}
        }
    }

    fn lastfm_account(
        &mut self,
        ui: &mut Ui,
        service: &LastFm,
        profile: &Profile,
        notice: Option<&str>,
    ) {
        let needs_keys = service.needs_keys();
        let connected = profile.connected();
        let title = if connected {
            fill("Connected as {0}", &[&profile.name])
        } else {
            profile.name.clone()
        };
        let count = fill("Scrobbles from this device · {0}", &[&profile.accepted]);
        let text = notice.unwrap_or_else(|| {
            if connected {
                &count
            } else {
                tr("Reconnect to Last.fm to continue.")
            }
        });
        let primary = if connected {
            tr("Profile")
        } else if needs_keys {
            tr("Set Up")
        } else {
            tr("Connect")
        };
        match buttons(ui, &title, text, [primary, tr("Disconnect")]) {
            Some(0) if connected => self.send(Message::OpenLink(link(&["user", &profile.name]))),
            Some(0) if needs_keys => self.lastfm_form = Some(Keys::default()),
            Some(0) => self.send(Message::LastFm(profile.reconnect())),
            Some(_) => self.confirm = Some(Confirm::LastFm(Action::Disconnect)),
            None => {}
        }
        if connected {
            let text = tr("Stop sharing until you resume. Pending scrobbles stay on this device.");
            if switch(ui, tr("Pause Last.fm"), text, profile.private) {
                self.send(Message::LastFm(Action::Privacy));
            }
        }
        if profile.waiting() > 0 {
            let count = fill("Pending scrobbles · {0}", &[&profile.waiting()]);
            if button(ui, &count, &service.pending_status(), tr("Clear")) {
                self.confirm = Some(Confirm::LastFm(Action::ClearPending));
            }
        }
    }

    fn lastfm_sharing(&mut self, ui: &mut Ui, app: &App, profile: &Profile) {
        let service = &app.lastfm;
        if let Some(track) = app.now_playing() {
            if let Some(song) = service
                .action_song(track, true)
                .filter(|song| !profile.excludes(song))
            {
                let (title, artist) = song.display();
                if !profile.love_unavailable {
                    if let Some(index) = buttons(ui, title, artist, [tr("Love"), tr("Unlove")]) {
                        self.send(Message::LastFm(service.love_action(
                            &track.id,
                            song.clone(),
                            index == 0,
                        )));
                    }
                }
                if let Some(index) = buttons(
                    ui,
                    tr("Exclude from Last.fm"),
                    tr("Hide future plays and remove matching pending scrobbles."),
                    [tr("Song"), tr("Artist")],
                ) {
                    self.lastfm_exclude(profile, Exclusion::new(&song, index == 1));
                }
            }
        }
        let progress = service.progress();
        if switch(
            ui,
            tr("Scrobble Songs"),
            progress.as_deref().unwrap_or_default(),
            profile.history,
        ) {
            if profile.waiting() == 0 {
                self.send(Message::LastFm(Action::History));
            } else {
                self.confirm = Some(Confirm::LastFm(Action::History));
            }
        }
        if profile.history {
            let options = [Timing::Standard, Timing::ThreeQuarters, Timing::NearEnd];
            let current = options
                .iter()
                .position(|&v| v == profile.timing)
                .unwrap_or(0);
            let text = if current == 0 {
                tr("Songs over 30 seconds count after half the song or four minutes, whichever comes first.")
            } else {
                tr("Wait for this much of the song. Songs must be longer than 30 seconds.")
            };
            if let Some(index) = choice(
                ui,
                tr("Scrobble Timing"),
                text,
                current,
                &[tr("Auto"), "75%", "90%"],
            ) {
                self.send(Message::LastFm(Action::Timing(options[index])));
            }
        }
        let text = tr("Show the current song on your Last.fm profile.");
        if switch(ui, tr("Now Playing"), text, profile.now_playing) {
            self.send(Message::LastFm(Action::NowPlaying));
        }
        let text = tr("Only share songs with a title and artist in their tags.");
        if switch(ui, tr("Include Local Files"), text, profile.local) {
            if profile.has_local() {
                self.confirm = Some(Confirm::LastFm(Action::Local));
            } else {
                self.send(Message::LastFm(Action::Local));
            }
        }
        let text = tr("Omit remaster, edition and featured artist tags on Last.fm only.");
        if switch(ui, tr("Clean Up Titles"), text, profile.cleanup) {
            self.send(Message::LastFm(Action::Cleanup));
        }
        if profile.love_unavailable {
            let text = tr(
                "Love needs Pro on the app owner’s account. Try again to enable future ratings.",
            );
            if button(ui, tr("Love Favourites"), text, tr("Try Again")) {
                self.send(Message::LastFm(Action::RetryLove));
            }
        } else {
            self.lastfm_love_switch(ui, profile.sync_favourites);
        }
    }

    fn lastfm_exclude(&mut self, profile: &Profile, rule: Exclusion) {
        let confirm = profile.affects_pending(&rule);
        let action = Action::Exclude(rule);
        if confirm {
            self.confirm = Some(Confirm::LastFm(action));
        } else {
            self.send(Message::LastFm(action));
        }
    }

    fn lastfm_exclusions(&mut self, ui: &mut Ui, profile: &Profile) {
        group(ui, tr("Exclusions"), |ui| {
            const PAGE: usize = 8;
            let pages = profile.exclusions.len().div_ceil(PAGE);
            let id = ui.make_id("lastfm-exclusion-page");
            let page = ui.ctx.get::<usize>(id).min(pages - 1);
            for rule in profile.exclusions.iter().rev().skip(page * PAGE).take(PAGE) {
                let (name, kind) = match &rule.title {
                    Some(title) => (format!("{title} — {}", rule.artist), tr("Song")),
                    None => (rule.artist.clone(), tr("Artist")),
                };
                if button(ui, &name, kind, tr("Remove")) {
                    self.send(Message::LastFm(Action::RemoveExclusion(rule.clone())));
                }
            }
            if pages > 1 {
                if let Some(dir) = buttons(
                    ui,
                    &format!("{} / {pages}", page + 1),
                    "",
                    [tr("Previous"), tr("Next")],
                ) {
                    ui.ctx
                        .set(id, (page + if dir == 0 { pages - 1 } else { 1 }) % pages);
                    ui.ctx.request_repaint();
                }
            }
        });
    }

    pub(super) fn lastfm_menu(
        &mut self,
        ui: &mut Ui,
        menu: Id,
        face: Id,
        track: &am_core::Track,
        app: &App,
    ) {
        super::collections::back_item(ui, face);
        let service = &app.lastfm;
        let Some(profile) = service
            .profile
            .as_ref()
            .filter(|p| p.connected() && !service.sharing_paused)
        else {
            return;
        };
        let current = app.now_playing().is_some_and(|t| t.id == track.id);
        let close = |ui: &mut Ui| ui.ctx.set_popup(menu, false);
        if let Some(song) = service.action_song(track, current) {
            if let Some(url) = service.song_link(track) {
                if ui
                    .add(MenuItem::new(tr("Open on Last.fm")).icon(Icon::Link))
                    .clicked()
                {
                    self.send(Message::OpenLink(url));
                    close(ui);
                }
            }
            if current && !profile.excludes(&song) {
                if !profile.love_unavailable {
                    for (label, love) in [(tr("Love"), true), (tr("Unlove"), false)] {
                        if ui
                            .add(MenuItem::new(label).icon(if love {
                                Icon::Heart
                            } else {
                                Icon::Minus
                            }))
                            .clicked()
                        {
                            self.send(Message::LastFm(service.love_action(
                                &track.id,
                                song.clone(),
                                love,
                            )));
                            close(ui);
                        }
                    }
                }
                if let Some(action) = service.skip_action() {
                    if ui
                        .add(MenuItem::new(tr("Skip This Scrobble")).icon(Icon::Forward))
                        .clicked()
                    {
                        self.send(Message::LastFm(action));
                        close(ui);
                    }
                }
            }
            for (artist, label, undo) in [
                (false, tr("Exclude Song"), tr("Allow Song")),
                (true, tr("Exclude Artist"), tr("Allow Artist")),
            ] {
                let found = profile
                    .exclusions
                    .iter()
                    .find(|r| r.title.is_none() == artist && r.matches(&song));
                let item = if found.is_some() {
                    MenuItem::new(undo).icon(Icon::Plus)
                } else {
                    MenuItem::new(label).icon(if artist { Icon::User } else { Icon::Music })
                };
                if ui.add(item).clicked() {
                    if let Some(rule) = found {
                        self.send(Message::LastFm(Action::RemoveExclusion(rule.clone())));
                    } else {
                        self.lastfm_exclude(profile, Exclusion::new(&song, artist));
                    }
                    close(ui);
                }
            }
        }
        if current {
            let (label, icon) = if profile.private {
                (tr("Resume Last.fm"), Icon::Play)
            } else {
                (tr("Pause Last.fm"), Icon::Pause)
            };
            if ui.add(MenuItem::new(label).icon(icon)).clicked() {
                self.send(Message::LastFm(Action::Privacy));
                close(ui);
            }
        }
    }
}
