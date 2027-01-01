//! Save or reopen a queue from the same list button used for playlists.
use super::GlassApp;
use crate::glass::{form, playlists::track_count};
use crate::lang::{fill, tr};
use crate::saved_queues::{Action, Failure, Goal, Page};
use crate::{App, Message};
use rust_glass::{accessibility::Role, input::Key, prelude::*};

impl GlassApp {
    pub(super) fn saved_button(&self, ui: &mut Ui, app: &App) {
        if app.saved_queues_available()
            && ui
                .add(
                    Button::new(tr("Saved Queues"))
                        .plain()
                        .width(ui.available_width()),
                )
                .clicked()
        {
            self.send(app.saved_action(Action::Open(Goal::Open)));
        }
    }

    pub(super) fn queue_options(
        &self,
        ui: &mut Ui,
        app: &App,
        response: &Response,
        playlist: Option<&str>,
    ) {
        let id = response.id.with("save");
        if response.clicked() {
            ui.ctx.toggle_popup(id);
        }
        popup(
            ui.ctx,
            id,
            response.rect,
            (ui.ctx.screen.width() - 32.).min(306.),
            |ui| {
                let mut chosen = None;
                if let Some(label) = playlist {
                    if ui
                        .add(MenuItem::new(label).icon(Icon::MusicLibrary))
                        .clicked()
                    {
                        chosen = Some(Message::QueueToPlaylist);
                    }
                    if ui
                        .add(MenuItem::new(tr("Save Queue on This Device…")).icon(Icon::Plus))
                        .clicked()
                    {
                        chosen = Some(app.saved_action(Action::Open(Goal::Name)));
                    }
                    ui.separator();
                }
                if ui
                    .add(MenuItem::new(tr("Saved Queues")).icon(Icon::Layers))
                    .clicked()
                {
                    chosen = Some(app.saved_action(Action::Open(Goal::Open)));
                }
                if let Some(action) = chosen {
                    self.send(action);
                    ui.ctx.set_popup(id, false);
                }
            },
        );
    }

    pub(in crate::glass) fn draw_saved_queues(&mut self, ctx: &mut Context, app: &App) -> bool {
        let Some((sheet, revision)) = app.saved_sheet() else {
            return false;
        };
        let id = Id::new(("saved-queues", app.library_cache.login, revision));
        let mut open = true;
        let mut answer = None;
        let checking = sheet.checking();
        if let (Page::Remove(index), Some(book)) = (&sheet.page, sheet.book.as_ref()) {
            let title = fill("Delete “{0}” from this PC?", &[&book.lists[*index].name]);
            let choice = alert(
                ctx,
                id,
                &mut open,
                &title,
                tr("Your queue and library will stay the same."),
                // Enter without a focused action chooses the last button.
                &[tr("Delete"), tr("Cancel")],
            );
            if choice.is_some() || !open {
                answer = Some(if choice == Some(0) {
                    Action::Confirm
                } else {
                    Action::Back
                });
            }
        } else {
            let width = (ctx.screen.width() - 44.).min(418.);
            let list_height = (ctx.screen.height() - 268.).clamp(106., 386.);
            modal(ctx, id, &mut open, width, |ui| {
                let width = ui.available_width();
                let close = match (&sheet.page, sheet.book.as_deref()) {
                    (Page::Name(count), Some(book)) => {
                        ui.subheading(tr("Save Queue"));
                        ui.secondary(&track_count(*count));
                        ui.secondary(tr("Includes the current song and your choices in order, including repeats. Suggestions are left out."));
                        let key = id.with("name");
                        let mut name = ui.ctx.get::<Option<String>>(key);
                        let first = name.is_none();
                        let name = name.get_or_insert_default();
                        let response = form::field(ui, tr("Name"), name, "");
                        ui.ctx.access_label(response.id, tr("Name"));
                        if first {
                            TextEdit::select_all(ui.ctx, response.id);
                        }
                        self.text_editing |= response.focused;
                        name.truncate(name.char_indices().nth(64).map_or(name.len(), |(at, _)| at));
                        let can_save = book.can_name(name);
                        if !can_save && !name.trim().is_empty() {
                            ui.secondary(problem(Failure::Name));
                        }
                        // TextEdit releases focus on Enter. Explicit Cancel below
                        // still wins when the keyboard is on that button.
                        let enter =
                            ui.ctx.input.preedit.is_none() && ui.ctx.input.key_once(Key::Enter);
                        if primary(ui, tr("Save"), can_save) || (enter && can_save) {
                            answer = Some(Action::Save(name.clone()));
                        }
                        ui.ctx.set(key, Some(std::mem::take(name)));
                        tr("Cancel")
                    }
                    (Page::List, Some(book)) => {
                        ui.subheading(tr("Saved Queues"));
                        if book.lists.is_empty() {
                            ui.secondary(tr("Save a queue here to return to it later."));
                        } else {
                            ScrollArea::new()
                                .id("saved-lists")
                                .max_height(list_height)
                                .show(ui, |ui| {
                                    for (index, list) in book.lists.iter().enumerate() {
                                        let count = track_count(list.count());
                                        let label = if checking == Some(index) {
                                            tr("Loading…")
                                        } else {
                                            &count
                                        };
                                        let row =
                                            MenuItem::new(&list.name).shortcut(label).chevron();
                                        if ui
                                            .add_enabled(checking.is_none(), |ui| ui.add(row))
                                            .clicked()
                                        {
                                            answer = Some(Action::Inspect(index));
                                        }
                                    }
                                });
                        }
                        tr("Close")
                    }
                    (Page::Preview(index, tracks), Some(book)) => {
                        let list = &book.lists[*index];
                        let total = list.count();
                        let count = if total == tracks.len() {
                            track_count(total)
                        } else {
                            fill("{0} of {1} songs available", &[&tracks.len(), &total])
                        };
                        let title = ui.layout_text(
                            &list.name,
                            &TextStyle::new(19.).weight(Weight::Bold).truncate(width),
                        );
                        let at = ui.allocate(vec2(width, title.size.y));
                        let ink = ui.surface.text_color();
                        ui.painter().text(at.min, &title, ink);
                        if let Some(node) = ui.access(ui.make_id("saved-title"), Role::Label, at) {
                            node.label(&list.name);
                        }
                        ui.secondary(&count);
                        if !tracks.is_empty() {
                            ScrollArea::new()
                                .id("queue-preview")
                                .max_height(list_height)
                                .show_rows(ui, 42., tracks.len(), |ui, range| {
                                    ui.spacing = 0.;
                                    for index in range {
                                        let track = &tracks[index];
                                        let line = ui.allocate(vec2(ui.available_width(), 42.));
                                        let visible = line.intersect(ui.clip);
                                        if visible.height() <= 0.0 {
                                            continue;
                                        }
                                        if let Some(node) = ui.access(
                                            ui.make_id(("saved-row", index)),
                                            Role::Label,
                                            visible,
                                        ) {
                                            node.label(format!(
                                                "{} — {}",
                                                track.title, track.artist
                                            ));
                                        }
                                        let title = ui.layout_text(
                                            &track.title,
                                            &TextStyle::new(14.)
                                                .weight(Weight::Semibold)
                                                .truncate(line.width()),
                                        );
                                        let artist = ui.layout_text(
                                            &track.artist,
                                            &TextStyle::new(12.5).truncate(line.width()),
                                        );
                                        let soft = ui.surface.secondary_color();
                                        ui.painter().text(line.min, &title, ink);
                                        ui.painter().text(line.min + vec2(0., 18.), &artist, soft);
                                    }
                                });
                            let label = if app.now.is_none() && app.queue.is_empty() {
                                tr("Load Queue")
                            } else {
                                tr("Add to Queue")
                            };
                            let label = if checking.is_some() {
                                tr("Loading…")
                            } else {
                                label
                            };
                            if primary(ui, label, checking.is_none()) {
                                answer = Some(Action::Add);
                            }
                        }
                        if ui
                            .add_enabled(checking.is_none(), |ui| {
                                ui.add(Button::new(tr("Delete")).plain().width(width))
                            })
                            .clicked()
                        {
                            answer = Some(Action::Remove);
                        }
                        tr("Back")
                    }
                    (Page::Failed(reason), _) => {
                        ui.subheading(tr("Saved Queues"));
                        ui.secondary(problem(*reason));
                        tr("Close")
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("Loading…"));
                        });
                        if matches!(sheet.page, Page::Writing) {
                            tr("Close")
                        } else {
                            tr("Cancel")
                        }
                    }
                };
                if ui.add(Button::new(close).plain().width(width)).clicked() {
                    answer = Some(if matches!(sheet.page, Page::Preview(..)) {
                        Action::Back
                    } else {
                        Action::Close
                    });
                }
            });
            if !open {
                answer = Some(Action::Close);
            }
        }
        if let Some(action) = answer {
            self.send(app.saved_action(action));
        }
        true
    }
}

fn primary(ui: &mut Ui, title: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, |ui| {
        ui.add(
            Button::new(title)
                .kind(ButtonKind::Prominent)
                .width(ui.available_width()),
        )
        .clicked()
    }) && enabled
}

fn problem(failure: Failure) -> &'static str {
    match failure {
        Failure::Private => tr("Protected storage is unavailable. Nothing was saved."),
        Failure::Data => tr("Couldn’t open or save this queue. The original is unchanged."),
        Failure::Changed => tr("The queue changed. Open it again to see the latest songs."),
        Failure::Name => tr("Choose a different name."),
        Failure::Full => tr("This queue is too large or storage for saved queues is full."),
        Failure::Unsupported => tr("Some songs can’t be saved on this device."),
    }
}
