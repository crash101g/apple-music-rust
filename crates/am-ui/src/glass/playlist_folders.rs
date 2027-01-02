//! The questions about playlist folders: the name of a new one, and where a
//! playlist goes.

use rust_glass::input::Key;
use rust_glass::prelude::*;

use super::{form, GlassApp};
use crate::collections::NewPlaylistMessage;
use crate::lang::{fill, tr};
use crate::playlist_folders::{taken, within, Change, FolderMessage};
use crate::playlist_rename::RenameMessage;
use crate::{widgets, App, Message, Screen};

#[derive(Clone)]
pub(super) enum FolderQuestion {
    New {
        name: String,
        parent: Option<String>,
        /// A playlist to put in it.
        playlist: Option<String>,
    },
    Move {
        /// The playlist, or the folder, that goes somewhere else.
        item: String,
        title: String,
        folder: bool,
    },
    Rename {
        folder: String,
        name: String,
    },
    Delete {
        folder: String,
        name: String,
    },
    RenamePlaylist {
        playlist: String,
        /// The name it has now.
        known: String,
        name: String,
    },
}

/// The folders with how deep each one is, in the order they are shown.
fn tree(app: &App) -> Vec<(&am_core::PlaylistFolder, usize)> {
    fn add<'a>(
        app: &'a App,
        parent: Option<&str>,
        depth: usize,
        rows: &mut Vec<(&'a am_core::PlaylistFolder, usize)>,
    ) {
        for folder in &app.playlist_folders {
            if folder.parent.as_deref() == parent {
                rows.push((folder, depth));
                add(app, Some(&folder.id), depth + 1, rows);
            }
        }
    }
    let mut rows = Vec::new();
    add(app, None, 0, &mut rows);
    rows
}

impl GlassApp {
    pub(super) fn ask_new_folder(&mut self, parent: Option<String>, playlist: Option<String>) {
        self.folder_fresh = true;
        self.folder_question = Some(FolderQuestion::New {
            name: String::new(),
            parent,
            playlist,
        });
    }

    pub(super) fn ask_folder_of(&mut self, playlist: &str, title: &str) {
        self.folder_question = Some(FolderQuestion::Move {
            item: playlist.to_string(),
            title: title.to_string(),
            folder: false,
        });
    }

    pub(super) fn ask_playlist_name(&mut self, playlist: &str, name: &str) {
        self.folder_fresh = true;
        self.folder_question = Some(FolderQuestion::RenamePlaylist {
            playlist: playlist.to_string(),
            known: name.to_string(),
            name: name.to_string(),
        });
    }

    /// Returns true while the question is open, so global shortcuts stay inactive.
    pub(super) fn draw_folder_question(&mut self, ctx: &mut Context, app: &App) -> bool {
        let Some(question) = self.folder_question.clone() else {
            return false;
        };
        let here = matches!(&question, FolderQuestion::RenamePlaylist { playlist, .. }
            if crate::collections::local_playlist_row(playlist).is_some());
        if app.account_mark() == 0 && !here {
            self.folder_question = None;
            return false;
        }
        let mut open = true;
        let width = 360.0_f32.min(ctx.screen.width() - 24.0);
        match question {
            FolderQuestion::New {
                mut name,
                parent,
                playlist,
            } => {
                let mut answer = None;
                modal(ctx, Id::new("new-folder"), &mut open, width, |ui| {
                    ui.subheading(tr("New Folder"));
                    let above = parent
                        .as_ref()
                        .and_then(|id| app.playlist_folders.iter().find(|f| f.id == *id));
                    let place = above.map(|folder| fill("Inside “{0}”", &[&folder.name]));
                    ui.secondary(place.as_deref().unwrap_or(tr("On all your devices")));
                    let field = form::field(ui, "", &mut name, tr("Name"));
                    self.take_keyboard(ui, &field);
                    let entered = field.focused && ui.ctx.input.take_key(Key::Enter);
                    let double = taken(&app.playlist_folders, &name, parent.as_deref());
                    if double {
                        let text = fill("There is already a folder “{0}” here.", &[&name.trim()]);
                        ui.secondary(&text);
                    }
                    let ready = !name.trim().is_empty() && !double && !app.folders_busy();
                    ui.space(4.0);
                    let width = ui.available_width();
                    let pressed = ui.add_enabled(ready, |ui| {
                        let button = Button::new(tr("Create Folder"))
                            .kind(ButtonKind::Prominent)
                            .width(width);
                        ui.add(button).clicked()
                    });
                    if ready && (pressed || entered) {
                        answer = Some(name.clone());
                    }
                    if ui.add(Button::new(tr("Cancel")).width(width)).clicked() {
                        answer = Some(String::new());
                    }
                });
                match answer {
                    Some(name) => {
                        self.folder_question = None;
                        if !name.is_empty() {
                            if let Some(parent) = &parent {
                                self.open_folders.insert(parent.clone());
                            }
                            self.send(Message::PlaylistFolder(FolderMessage::Create {
                                name,
                                parent,
                                playlist,
                            }));
                        }
                    }
                    None if !open => self.folder_question = None,
                    None => {
                        self.folder_question = Some(FolderQuestion::New {
                            name,
                            parent,
                            playlist,
                        });
                    }
                }
            }
            FolderQuestion::Rename { folder, mut name } => {
                let known = app.playlist_folders.iter().find(|it| it.id == folder);
                let Some(known) = known else {
                    self.folder_question = None;
                    return false;
                };
                let mut answer = None;
                modal(ctx, Id::new("rename-folder"), &mut open, width, |ui| {
                    ui.subheading(tr("Rename Folder"));
                    ui.secondary(tr("On all your devices"));
                    let field = form::field(ui, "", &mut name, tr("Name"));
                    self.take_keyboard(ui, &field);
                    let entered = field.focused && ui.ctx.input.take_key(Key::Enter);
                    let same = name.trim() == known.name.trim();
                    let double =
                        !same && taken(&app.playlist_folders, &name, known.parent.as_deref());
                    if double {
                        let text = fill("There is already a folder “{0}” here.", &[&name.trim()]);
                        ui.secondary(&text);
                    }
                    let ready = !name.trim().is_empty() && !double && !same && !app.folders_busy();
                    ui.space(4.0);
                    let width = ui.available_width();
                    let pressed = ui.add_enabled(ready, |ui| {
                        let button = Button::new(tr("Rename"))
                            .kind(ButtonKind::Prominent)
                            .width(width);
                        ui.add(button).clicked()
                    });
                    if ready && (pressed || entered) {
                        answer = Some(true);
                    }
                    if ui.add(Button::new(tr("Cancel")).width(width)).clicked() {
                        answer = Some(false);
                    }
                });
                self.folder_question = None;
                match answer {
                    Some(true) => self.change_folder(folder, Change::Name(name)),
                    None if open => {
                        self.folder_question = Some(FolderQuestion::Rename { folder, name });
                    }
                    _ => {}
                }
            }
            FolderQuestion::RenamePlaylist {
                playlist,
                known,
                mut name,
            } => {
                let mut answer = None;
                modal(ctx, Id::new("rename-playlist"), &mut open, width, |ui| {
                    ui.subheading(tr("Rename Playlist"));
                    let field = form::field(ui, "", &mut name, tr("Name"));
                    self.take_keyboard(ui, &field);
                    let entered = field.focused && ui.ctx.input.take_key(Key::Enter);
                    let ready = !name.trim().is_empty() && name.trim() != known.trim();
                    ui.space(4.0);
                    let width = ui.available_width();
                    let pressed = ui.add_enabled(ready, |ui| {
                        let button = Button::new(tr("Rename"))
                            .kind(ButtonKind::Prominent)
                            .width(width);
                        ui.add(button).clicked()
                    });
                    if ready && (pressed || entered) {
                        answer = Some(true);
                    }
                    if ui.add(Button::new(tr("Cancel")).width(width)).clicked() {
                        answer = Some(false);
                    }
                });
                self.folder_question = None;
                match answer {
                    Some(true) => self.send(Message::PlaylistRename(RenameMessage::Ask {
                        playlist,
                        name,
                    })),
                    None if open => {
                        self.folder_question = Some(FolderQuestion::RenamePlaylist {
                            playlist,
                            known,
                            name,
                        });
                    }
                    _ => {}
                }
            }
            FolderQuestion::Delete { folder, name } => {
                let choice = form::confirm(
                    ctx,
                    Id::new("delete-folder"),
                    tr("Delete Folder?"),
                    &fill(
                        "“{0}” is deleted on all your devices. The playlists inside are kept, out of the folder.",
                        &[&name],
                    ),
                    tr("Delete"),
                );
                if choice.is_some() {
                    self.folder_question = None;
                }
                if choice == Some(true) {
                    self.change_folder(folder, Change::Delete);
                }
            }
            FolderQuestion::Move {
                item,
                title,
                folder: is_folder,
            } => {
                let folders = &app.playlist_folders;
                let now = if is_folder {
                    let known = folders.iter().find(|folder| folder.id == item);
                    known.and_then(|folder| folder.parent.as_deref())
                } else {
                    app.folder_of(&item)
                };
                let mut rows = tree(app);
                // A folder can't go inside itself.
                rows.retain(|(folder, _)| !is_folder || !within(folders, &folder.id, &item));
                // Which folder was chosen; the outer `None` is no choice yet.
                let mut chosen: Option<Option<String>> = None;
                let mut new = false;
                let mut cancel = false;
                modal(ctx, Id::new("move-to-folder"), &mut open, width, |ui| {
                    ui.subheading(tr("Move to Folder"));
                    ui.secondary(&title);
                    let height = (rows.len() + 1).min(7) as f32 * 40.0;
                    ScrollArea::new()
                        .id("folders")
                        .height(height)
                        .show(ui, |ui| {
                            if ui
                                .add(MenuItem::new(tr("No Folder")).checked(now.is_none()))
                                .clicked()
                            {
                                chosen = Some(None);
                            }
                            for (folder, depth) in &rows {
                                let id = ui.make_id(folder.id.as_str());
                                let (row, _) = ui.scope_id(id, |ui| {
                                    let indent = "    ".repeat((*depth).min(4));
                                    let room = 230.0 - 14.0 * (*depth).min(4) as f32;
                                    let name = widgets::fitted(&folder.name, room, 17.0);
                                    let here = now == Some(folder.id.as_str());
                                    ui.add(MenuItem::new(&format!("{indent}{name}")).checked(here))
                                });
                                if row.clicked() {
                                    chosen = Some(Some(folder.id.clone()));
                                }
                            }
                        });
                    let width = ui.available_width();
                    new = !is_folder
                        && ui
                            .add(Button::new(tr("New Folder…")).width(width))
                            .clicked();
                    cancel = ui.add(Button::new(tr("Cancel")).width(width)).clicked();
                });
                if new {
                    self.ask_new_folder(None, Some(item));
                } else if let Some(folder) = chosen {
                    self.folder_question = None;
                    if is_folder {
                        self.change_folder(item, Change::Into(folder));
                    } else {
                        self.send(Message::PlaylistFolder(FolderMessage::Move {
                            playlist: item,
                            folder,
                        }));
                    }
                } else if cancel || !open {
                    self.folder_question = None;
                }
            }
        }
        self.folder_question.is_some()
    }

    /// The field of a question that was just asked can be written in at once.
    fn take_keyboard(&mut self, ui: &mut Ui, field: &Response) {
        if std::mem::take(&mut self.folder_fresh) {
            TextEdit::select_all(ui.ctx, field.id);
        }
        self.text_editing |= field.focused;
    }

    fn change_folder(&self, folder: String, change: Change) {
        self.send(Message::PlaylistFolder(FolderMessage::Change {
            folder,
            change,
        }));
    }

    /// The menu of a folder.
    pub(super) fn folder_menu(&mut self, ui: &mut Ui, target: &Response, app: &App, folder: &str) {
        if app.account_mark() == 0 {
            return;
        }
        let Some(known) = app.playlist_folders.iter().find(|it| it.id == folder) else {
            return;
        };
        let (id, name) = (known.id.clone(), known.name.clone());
        let menu = target.id.with("ctx");
        context_menu(ui.ctx, target, 240.0, |ui| {
            let entry = |ui: &mut Ui, title: &str, icon| {
                let clicked = ui.add(MenuItem::new(title).icon(icon)).clicked();
                if clicked {
                    ui.ctx.set_popup(menu, false);
                }
                clicked
            };
            if entry(ui, tr("New Playlist Inside…"), Icon::Plus) {
                self.send(Message::Navigate(Screen::NewPlaylist));
                // After it: the page opens with no folder.
                let change = NewPlaylistMessage::Folder(Some(id.clone()));
                self.send(Message::NewPlaylist(change));
                self.send(Message::NewPlaylist(NewPlaylistMessage::OnlyHere(false)));
            }
            if entry(ui, tr("New Folder Inside…"), Icon::Folder) {
                self.ask_new_folder(Some(id.clone()), None);
            }
            if entry(ui, tr("Rename…"), Icon::Pencil) {
                self.folder_fresh = true;
                self.folder_question = Some(FolderQuestion::Rename {
                    folder: id.clone(),
                    name: name.clone(),
                });
            }
            if entry(ui, tr("Move to Folder…"), Icon::Folder) {
                self.folder_question = Some(FolderQuestion::Move {
                    item: id.clone(),
                    title: name.clone(),
                    folder: true,
                });
            }
            ui.separator();
            let delete = MenuItem::new(tr("Delete Folder…"))
                .icon(Icon::Trash)
                .destructive();
            if ui.add(delete).clicked() {
                self.folder_question = Some(FolderQuestion::Delete {
                    folder: id.clone(),
                    name: name.clone(),
                });
                ui.ctx.set_popup(menu, false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::preview_tests::{filed_playlists, preview_app, save_preview, services};
    use rust_glass::headless::Headless;
    use rust_glass::input::Event;
    use rust_glass::App as _;

    #[tokio::test]
    #[ignore = "requires a GPU; writes previews under target/ui-previews"]
    async fn folders_are_made_and_filled_from_the_questions() {
        let services = services().await;
        *services.apple.write() = Some(std::sync::Arc::new(
            am_applemusic::AppleClient::new(Default::default()).expect("client"),
        ));
        for (w, h) in [(1280, 800), (390, 844)] {
            let mut app = preview_app(services.clone());
            {
                let mut state = app.app.lock();
                (state.playlists, state.playlist_folders) = filed_playlists();
                state.dark = w == 390;
                state.screen = crate::Screen::Playlists;
            }
            let (input, mut messages) = tokio::sync::mpsc::unbounded_channel();
            app.input = input;
            let mut host = Headless::new(w, h, 1.0).expect("GPU");
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            let mut sent = || loop {
                match messages.try_recv() {
                    Ok(Message::PlaylistFolder(message)) => break Some(message),
                    Ok(_) => {}
                    Err(_) => break None,
                }
            };
            let click = |host: &mut Headless, app: &mut GlassApp, label: &str| {
                let nodes = host.ctx.access_nodes();
                let found = nodes.iter().rev().find(|node| node.label.trim() == label);
                let at = found.unwrap_or_else(|| panic!("no {label}")).rect.center();
                for event in [
                    Event::PointerMoved(at),
                    Event::PointerDown,
                    Event::PointerUp,
                ] {
                    host.step(app, 1.0 / 60.0, &[event]);
                }
                host.settle(app, 0.6);
            };
            app.ask_new_folder(None, None);
            host.settle(&mut app, 0.8);
            // The field is ready to be written in.
            host.step(&mut app, 1.0 / 60.0, &[Event::Text("Trip".into())]);
            host.settle(&mut app, 0.3);
            save_preview(&host, w, h, &format!("folder-new-{w}"));
            click(&mut host, &mut app, tr("Create Folder"));
            assert!(matches!(
                sent(),
                Some(FolderMessage::Create { name, parent: None, playlist: None }) if name == "Trip"
            ));
            app.ask_folder_of("p.3", "Loose");
            host.settle(&mut app, 0.8);
            save_preview(&host, w, h, &format!("folder-move-{w}"));
            click(&mut host, &mut app, "2000");
            assert!(matches!(
                sent(),
                Some(FolderMessage::Move { playlist, folder: Some(folder) })
                    if playlist == "p.3" && folder == "p.2000"
            ));
            assert!(app.folder_question.is_none());
            // The other questions about a folder.
            app.folder_fresh = true;
            app.folder_question = Some(FolderQuestion::Rename {
                folder: "p.decades".into(),
                name: "Decades".into(),
            });
            host.settle(&mut app, 0.8);
            host.step(&mut app, 1.0 / 60.0, &[Event::Text("Years".into())]);
            host.settle(&mut app, 0.3);
            save_preview(&host, w, h, &format!("folder-rename-{w}"));
            click(&mut host, &mut app, tr("Rename"));
            assert!(matches!(
                sent(),
                Some(FolderMessage::Change { change: Change::Name(name), .. }) if name == "Years"
            ));
            app.folder_question = Some(FolderQuestion::Delete {
                folder: "p.decades".into(),
                name: "Decades".into(),
            });
            host.settle(&mut app, 0.8);
            save_preview(&host, w, h, &format!("folder-delete-{w}"));
            click(&mut host, &mut app, tr("Delete"));
            assert!(matches!(
                sent(),
                Some(FolderMessage::Change { folder, change: Change::Delete })
                    if folder == "p.decades"
            ));
            app.ask_playlist_name("p.3", "Loose");
            host.settle(&mut app, 0.8);
            host.step(&mut app, 1.0 / 60.0, &[Event::Text("Summer".into())]);
            host.settle(&mut app, 0.3);
            save_preview(&host, w, h, &format!("playlist-rename-{w}"));
            click(&mut host, &mut app, tr("Rename"));
            assert!(app.folder_question.is_none());
            let renamed = std::iter::from_fn(|| messages.try_recv().ok()).any(|it| {
                matches!(it, Message::PlaylistRename(RenameMessage::Ask { playlist, name })
                    if playlist == "p.3" && name == "Summer")
            });
            assert!(renamed);
            // A right click on the folder in the sidebar.
            if w == 1280 {
                let at = vec2(74.0, 711.0);
                host.step(&mut app, 1.0 / 60.0, &[Event::PointerMoved(at)]);
                host.step(&mut app, 1.0 / 60.0, &[Event::SecondaryDown]);
                host.settle(&mut app, 0.6);
                save_preview(&host, w, h, "folder-menu");
                click(&mut host, &mut app, tr("Move to Folder…"));
                assert!(matches!(
                    &app.folder_question,
                    Some(FolderQuestion::Move { item, folder: true, .. }) if item == "p.decades"
                ));
                save_preview(&host, w, h, "folder-into");
            }
        }
        services.engine.shutdown();
    }
}
