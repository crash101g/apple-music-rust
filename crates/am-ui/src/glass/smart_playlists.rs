//! A local Smart Playlist and its rule editor, reached from My Playlists
//! or the sidebar. They share the same live result.

use super::{form, playlists::track_count, GlassApp};
use crate::lang::{fill, tr};
use crate::smart_playlists::{
    queue, Change, Comparison, Matches, Order, Playlist, Rule, Rules, Tag,
};
use crate::theme::spacing;
use crate::{widgets, App, Message, Screen};
use rust_glass::input::Key;
use rust_glass::prelude::*;

fn waiting(app: &App, rules: &Rules) -> Option<&'static str> {
    let favourites = rules
        .rows
        .iter()
        .any(|rule| matches!(rule, Rule::Favourite(_)));
    app.library_wait(app.account_songs_read && (!favourites || app.account_favourites.is_some()))
}

pub(super) struct Page {
    login: u64,
    revision: u64,
    id: Option<u64>,
    draft: Option<Playlist>,
    matches: Matches,
    pub(super) deleting: bool,
    typing: bool,
}

impl Page {
    fn change(&self, edit: Option<Playlist>) -> Message {
        Message::SmartPlaylist(Change {
            login: self.login,
            revision: self.revision,
            id: self.id,
            edit,
        })
    }
}

impl GlassApp {
    pub(super) fn draw_smart_playlist(&mut self, ui: &mut Ui, app: &App, id: Option<u64>) {
        let login = app.library_cache.login;
        let revision = app.smart.revision;
        let saved = app.smart.lists.iter().find(|list| Some(list.id) == id);
        if !app.smart.available() || (id.is_some() && saved.is_none()) {
            widgets::page_title(ui, tr("Smart Playlist Unavailable"), None, app.dark);
            if ui.button(tr("My Playlists")).clicked() {
                self.send(Message::Navigate(Screen::Playlists));
            }
            return;
        }
        let mut page = self
            .smart_page
            .take()
            .filter(|p| p.login == login && p.revision == revision && p.id == id)
            .unwrap_or_else(|| {
                Box::new(Page {
                    login,
                    revision,
                    id,
                    draft: id.is_none().then(Playlist::default),
                    matches: Matches::default(),
                    deleting: false,
                    typing: false,
                })
            });
        if page.draft.is_some() {
            ui.vertical(ui.available_width().min(super::settings::PAGE), |ui| {
                self.smart_editor(ui, app, &mut page);
            });
        } else if let Some(list) = saved {
            let (order, playing) = page.matches.rows(app, &list.rules);
            let subtitle = format!(
                "{} · {} · {}",
                tr("Smart Playlist"),
                tr("Only on This PC"),
                track_count(order.len())
            );
            widgets::page_title(ui, &list.name, Some(&subtitle), app.dark);
            ui.horizontal(|ui| {
                ui.add_enabled(!order.is_empty(), |ui| {
                    if ui
                        .add(
                            Button::new(tr("Play"))
                                .icon(Icon::Play)
                                .prominent()
                                .min_width(120.0),
                        )
                        .clicked()
                    {
                        if app.shuffle {
                            self.send(Message::ToggleShuffle);
                        }
                        self.send(Message::PlayTracks {
                            tracks: queue(app, order),
                            start: 0,
                        });
                    }
                    if ui
                        .add(
                            Button::new(tr("Shuffle"))
                                .icon(Icon::Flash)
                                .clear()
                                .min_width(120.0),
                        )
                        .clicked()
                    {
                        self.send(Message::PlayShuffled(queue(app, order)));
                    }
                });
                if widgets::plain_button(ui, tr("Edit Rules"), Icon::Sliders).clicked() {
                    page.draft = Some(list.clone());
                }
                let remove = ui.add(Button::icon_only(Icon::Trash).plain());
                ui.ctx.access_label(remove.id, tr("Delete Playlist"));
                if remove.clicked() {
                    page.deleting = true;
                }
            });
            ui.space(spacing::LG);
            if order.is_empty() {
                if let Some(wait) = waiting(app, &list.rules) {
                    ui.secondary(wait);
                } else {
                    widgets::section_title(ui, tr("No Matching Songs"), app.dark);
                    ui.secondary(tr("Edit the rules or add matching songs to your library."));
                }
            } else {
                self.smart_rows(ui, app, order, playing);
            }
            if page.deleting {
                let choice = alert(
                    ui.ctx,
                    Id::new(("delete-smart-playlist", id)),
                    &mut page.deleting,
                    tr("Delete Playlist"),
                    &fill(
                        "Delete “{0}” from this PC? Your songs will stay in the library.",
                        &[&list.name],
                    ),
                    &[tr("Cancel"), tr("Delete")],
                );
                self.text_editing = true;
                if choice == Some(1) {
                    self.send(page.change(None));
                }
                page.deleting &= choice.is_none();
            }
        }
        self.smart_page = Some(page);
    }

    fn smart_editor(&mut self, ui: &mut Ui, app: &App, page: &mut Page) {
        let Some(draft) = &mut page.draft else { return };
        ui.spacing = 5.0;
        let title = if page.id.is_some() {
            tr("Edit Rules")
        } else {
            tr("New Smart Playlist")
        };
        widgets::page_title(
            ui,
            title,
            Some(tr("Updates automatically on this PC only.")),
            app.dark,
        );
        let field = form::field(ui, tr("Name"), &mut draft.name, tr("My Playlist"));
        ui.ctx.access_label(field.id, tr("Name"));
        self.text_editing |= field.focused;
        ui.space(spacing::SM);
        let rules = &mut draft.rules;
        if rules.rows.len() > 1 {
            ui.vertical(ui.available_width().min(420.0), |ui| {
                let mut mode = usize::from(rules.any);
                ui.segmented(&mut mode, &[tr("Match All"), tr("Match Any")]);
                rules.any = mode != 0;
            });
            ui.space(spacing::MD);
        }
        let single = rules.rows.len() == 1;
        let mut remove = None;
        for (index, row) in rules.rows.iter_mut().enumerate() {
            let old = std::mem::replace(&mut ui.ctx.theme.control_height, form::FIELD);
            if self.smart_rule(ui, index, row, single) {
                remove = Some(index);
            }
            ui.ctx.theme.control_height = old;
            ui.space(spacing::SM);
        }
        if let Some(index) = remove {
            rules.rows.remove(index);
        }
        if widgets::plain_button(ui, tr("Add Rule"), Icon::Plus).clicked() {
            rules
                .rows
                .push(Rule::Text(Tag::Artist, Comparison::Contains, String::new()));
        }
        let old = std::mem::replace(&mut ui.ctx.theme.control_height, form::FIELD);
        form::columns(ui, "smart-options", &[1.35, 1.0], |ui, column| {
            ui.spacing = 5.0;
            if column == 0 {
                ui.secondary(tr("Sort By"));
                choose(
                    ui,
                    &mut rules.order,
                    [
                        (Order::Library, tr("As in Songs")),
                        (Order::Artist, tr("Artist")),
                        (Order::Album, tr("Album")),
                        (Order::Title, tr("Title")),
                        (Order::Shortest, tr("Shortest First")),
                        (Order::Longest, tr("Longest First")),
                    ],
                );
            } else {
                ui.secondary(tr("Song Limit"));
                let mut number = rules.limit.map(|n| n.to_string()).unwrap_or_default();
                let field = form::field(ui, "", &mut number, tr("No Limit"));
                self.text_editing |= field.focused;
                ui.ctx.access_label(field.id, tr("Song Limit"));
                number.retain(|c| c.is_ascii_digit());
                number.truncate(6);
                rules.limit = number.parse().ok();
            }
        });
        ui.ctx.theme.control_height = old;
        ui.space(spacing::SM);
        let valid = rules.valid();
        let (order, _) = page.matches.rows(app, rules);
        let count = if !valid {
            tr("Complete the rules to see matches.").into()
        } else if let Some(message) = waiting(app, rules).filter(|_| order.is_empty()) {
            message.into()
        } else {
            track_count(order.len())
        };
        let can_save = valid && !draft.name.trim().is_empty();
        let mut save = false;
        let mut cancel = false;
        let separate = !valid || ui.available_width() < 500.0;
        if separate {
            ui.secondary(&count);
        }
        ui.horizontal(|ui| {
            ui.spacing = spacing::MD;
            ui.add_enabled(can_save, |ui| {
                save = ui
                    .add(Button::new(tr("Save")).prominent().min_width(96.0))
                    .clicked();
            });
            cancel = ui.button(tr("Cancel")).clicked();
            if !separate {
                ui.space(spacing::SM);
                ui.secondary(&count);
            }
        });
        // A single-line TextEdit gives up focus on Enter before returning.
        if page.typing
            && !self.text_editing
            && ui.ctx.input.preedit.is_none()
            && !ui.ctx.popup_shown()
        {
            save |= ui.ctx.input.take_key(Key::Enter);
        }
        page.typing = self.text_editing;
        if save && can_save {
            self.send(page.change(page.draft.clone()));
        } else if cancel {
            if page.id.is_some() {
                page.draft = None;
            } else if app.history.is_empty() {
                self.send(Message::Navigate(Screen::Playlists));
            } else {
                self.send(Message::Back);
            }
        }
    }

    fn smart_rule(&mut self, ui: &mut Ui, index: usize, row: &mut Rule, single: bool) -> bool {
        let compact = ui.available_width() < 540.0;
        let mut remove = false;
        let width = ui.available_width();
        let button = if single { 0.0 } else { form::FIELD + form::GAP };
        let was_input = matches!(row, Rule::Text(..) | Rule::Duration { .. });
        let tools = if compact {
            if was_input {
                width
            } else {
                width - button
            }
        } else {
            (width - button) * 0.61
        };
        let key = format!("smart-rule-{index}");
        let start = ui.next_pos();
        let area = Rect::from_min_size(start, vec2(tools, form::FIELD));
        ui.in_rect((&key, "choices"), area, |ui| {
            form::columns(ui, "choices", &[1.0, 1.15], |ui, column| {
                if column == 0 {
                    field_picker(ui, row);
                } else {
                    condition_picker(ui, row);
                }
            });
        });
        let input = matches!(row, Rule::Text(..) | Rule::Duration { .. });
        let below = compact && (input || (was_input && !single));
        let height = if below {
            2.0 * form::FIELD + form::GAP
        } else {
            form::FIELD
        };
        if input {
            let left = if compact { 0.0 } else { tools + form::GAP };
            let origin = start + vec2(left, height - form::FIELD);
            let area = Rect::from_min_size(origin, vec2(width - left - button, form::FIELD));
            ui.in_rect((&key, "value"), area, |ui| {
                let (field, label) = match row {
                    Rule::Text(tag, _, text) => {
                        let label = tag_label(*tag);
                        (form::field(ui, "", text, label), label)
                    }
                    Rule::Duration { seconds, .. } => {
                        let mut text = if *seconds == 0 {
                            String::new()
                        } else {
                            seconds.to_string()
                        };
                        let field = form::field(ui, "", &mut text, tr("Seconds"));
                        text.retain(|c| c.is_ascii_digit());
                        text.truncate(6);
                        *seconds = text.parse().unwrap_or_default();
                        (field, tr("Seconds"))
                    }
                    _ => return,
                };
                self.text_editing |= field.focused;
                ui.ctx.access_label(field.id, label);
            });
        }
        if !single {
            let end = start + vec2(width, height);
            let area =
                Rect::from_min_size(end - Vec2::splat(form::FIELD), Vec2::splat(form::FIELD));
            ui.in_rect((&key, "remove"), area, |ui| {
                let button = ui.add(Button::icon_only(Icon::Minus).clear());
                ui.ctx.access_label(button.id, tr("Remove Rule"));
                remove = button.clicked();
            });
        }
        ui.allocate(vec2(width, height));
        remove
    }

    /// Allocate one virtual list, keeping stable row IDs across scrolls. Only
    /// build the visible window plus keyboard neighbours. Accessibility gets
    /// every row, and an open context menu keeps its owner alive.
    fn smart_rows(&mut self, ui: &mut Ui, app: &App, order: &[usize], playing: Option<usize>) {
        let stride = widgets::TRACK_ROW + 1.0;
        let area = ui.allocate(vec2(
            ui.available_width(),
            order.len() as f32 * stride - 1.0,
        ));
        let visible = if ui.ctx.accessibility() {
            0..order.len()
        } else {
            let first = ((ui.clip.min.y - area.min.y - 192.0) / stride) as usize;
            let end = ((ui.clip.max.y - area.min.y + 192.0) / stride).ceil() as usize;
            first..end.min(order.len())
        };
        let held = ui.make_id("smart-menu-owner");
        if ui.ctx.input.secondary_clicked {
            if let Some(at) = ui.ctx.input.pointer.filter(|at| area.contains(*at)) {
                ui.ctx.set(held, ((at.y - area.min.y) / stride) as usize);
            }
        }
        let menu = ui
            .ctx
            .popup_shown()
            .then(|| ui.ctx.get::<usize>(held))
            .filter(|&at| at < order.len() && !visible.contains(&at) && playing != Some(at));
        let extra = playing.filter(|index| !visible.contains(index));
        for index in visible.chain(extra).chain(menu) {
            let origin = area.min + vec2(0.0, index as f32 * stride);
            let slot = Rect::from_min_size(origin, vec2(area.width(), stride));
            let track = &app.library.tracks[order[index]];
            ui.in_rect(("smart-row", index, track.id.as_str()), slot, |ui| {
                ui.spacing = 0.0;
                self.draw_track_rows(
                    ui,
                    std::slice::from_ref(track),
                    1,
                    app,
                    Some((order, index)),
                );
                if index + 1 < order.len() {
                    widgets::track_divider(ui);
                }
            });
        }
    }
}

fn tag_label(tag: Tag) -> &'static str {
    match tag {
        Tag::Title => tr("Title"),
        Tag::Album => tr("Album"),
        Tag::Genre => tr("Genre"),
        Tag::Artist => tr("Artist"),
    }
}

fn choose<T: Copy + Eq, const N: usize>(ui: &mut Ui, value: &mut T, choices: [(T, &str); N]) {
    let mut index = choices
        .iter()
        .position(|(v, _)| v == value)
        .unwrap_or_default();
    let labels = choices.map(|(_, label)| label);
    if ComboBox::new(&mut index, &labels)
        .width(ui.available_width())
        .show(ui)
    {
        *value = choices[index].0;
    }
}

fn field_picker(ui: &mut Ui, rule: &mut Rule) {
    let mut selected = match rule {
        Rule::Text(Tag::Artist, ..) => 0,
        Rule::Text(Tag::Album, ..) => 1,
        Rule::Text(Tag::Genre, ..) => 2,
        Rule::Text(Tag::Title, ..) => 3,
        Rule::Favourite(_) => 4,
        Rule::Shared(_) => 5,
        Rule::Duration { .. } => 6,
    };
    let labels = [
        tr("Artist"),
        tr("Album"),
        tr("Genre"),
        tr("Title"),
        tr("Favourite"),
        tr("Source"),
        tr("Duration (s)"),
    ];
    if ComboBox::new(&mut selected, &labels)
        .width(ui.available_width())
        .show(ui)
    {
        *rule = match selected {
            4 => Rule::Favourite(true),
            5 => Rule::Shared(false),
            6 => Rule::Duration {
                longer: false,
                seconds: 240,
            },
            index => {
                let tag = [Tag::Artist, Tag::Album, Tag::Genre, Tag::Title][index];
                if let Rule::Text(_, op, value) = rule {
                    Rule::Text(tag, *op, std::mem::take(value))
                } else {
                    Rule::Text(tag, Comparison::Contains, String::new())
                }
            }
        }
    }
}

fn condition_picker(ui: &mut Ui, rule: &mut Rule) {
    match rule {
        Rule::Text(_, op, _) => choose(
            ui,
            op,
            [
                (Comparison::Contains, tr("Contains")),
                (Comparison::Excludes, tr("Doesn’t Contain")),
                (Comparison::Equals, tr("Is")),
                (Comparison::Differs, tr("Is Not")),
            ],
        ),
        Rule::Favourite(value) => choose(ui, value, [(true, tr("Yes")), (false, tr("No"))]),
        Rule::Shared(value) => choose(
            ui,
            value,
            [(false, tr("Only This PC")), (true, tr("All Devices"))],
        ),
        Rule::Duration { longer, .. } => choose(
            ui,
            longer,
            [(false, tr("Shorter Than")), (true, tr("Longer Than"))],
        ),
    }
}
