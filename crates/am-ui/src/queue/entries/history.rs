//! Reversible edits to Playing Next. A drag stores positions and occurrence
//! keys. Only a removal retains a track, plus its original when shuffled.
//! Neither stack is allocated until an edit or saved in a session.
use super::{Entries, Track};
use std::collections::VecDeque;

const LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    revision: u64,
    pub(crate) redo: bool,
}

#[derive(Default)]
pub(crate) struct History {
    revision: u64,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
}

enum Direction {
    Record,
    Undo,
    Redo,
}

struct Step {
    requests: std::ops::Range<usize>,
    playing: u64,
    len: usize,
    edit: Edit,
}

struct Removed {
    song: Track,
    original: Option<(usize, Track)>,
}

struct Edit {
    key: u64,
    at: usize,
    action: Action,
}

enum Action {
    Remove,
    Insert(Box<Removed>, bool),
    Move { to: usize, suggested: bool },
}

impl History {
    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(in crate::queue) fn forget_requests(&mut self) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            step.requests = 0..0;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }

    pub(crate) fn command(&self, redo: bool) -> Option<Command> {
        let available = if redo {
            !self.redo.is_empty()
        } else {
            !self.undo.is_empty()
        };
        available.then_some(Command {
            revision: self.revision,
            redo,
        })
    }

    pub(in crate::queue) fn remove(
        &mut self,
        entries: &mut Entries,
        queue: &mut Vec<Track>,
        original: Option<&mut Vec<Track>>,
        current: usize,
        at: usize,
    ) -> bool {
        let Some(&key) = entries.current.get(at) else {
            return false;
        };
        self.perform(
            entries,
            queue,
            original,
            current,
            Edit {
                key,
                at,
                action: Action::Remove,
            },
            Direction::Record,
        )
    }

    pub(in crate::queue) fn move_row(
        &mut self,
        entries: &mut Entries,
        queue: &mut Vec<Track>,
        current: usize,
        from: usize,
        to: usize,
        suggested: bool,
    ) -> bool {
        let Some(&key) = entries.current.get(from) else {
            return false;
        };
        self.perform(
            entries,
            queue,
            None,
            current,
            Edit {
                key,
                at: from,
                action: Action::Move { to, suggested },
            },
            Direction::Record,
        )
    }

    pub(in crate::queue) fn run(
        &mut self,
        command: Command,
        entries: &mut Entries,
        queue: &mut Vec<Track>,
        original: Option<&mut Vec<Track>>,
        current: usize,
    ) -> bool {
        if self.command(command.redo) != Some(command) {
            return false;
        }
        let (step, direction) = if command.redo {
            (self.redo.pop(), Direction::Redo)
        } else {
            (self.undo.pop_back(), Direction::Undo)
        };
        let Some(step) = step else { return false };
        if queue.len() != step.len
            || entries.key_at(current) != Some(step.playing)
            || !self.perform(entries, queue, original, current, step.edit, direction)
        {
            self.clear();
            return false;
        }
        entries.requests = step.requests;
        true
    }

    // Every successful operation produces its exact inverse. Never infer
    // which section the row used to belong to from its new neighbours.
    fn perform(
        &mut self,
        entries: &mut Entries,
        queue: &mut Vec<Track>,
        original: Option<&mut Vec<Track>>,
        current: usize,
        edit: Edit,
        direction: Direction,
    ) -> bool {
        let Edit { key, at, action } = edit;
        let Some(playing) = entries.key_at(current) else {
            return false;
        };
        if at <= current || queue.len() != entries.current.len() {
            return false;
        }
        let requests = entries.requests.clone();
        let inverse = match action {
            Action::Insert(removed, suggested) => {
                if at > queue.len() {
                    return false;
                }
                let Removed {
                    song,
                    original: saved,
                } = *removed;
                match (original, saved) {
                    (Some(tracks), Some((slot, track)))
                        if slot <= tracks.len() && tracks.len() == entries.original.len() =>
                    {
                        tracks.insert(slot, track);
                        entries.original.insert(slot, key);
                    }
                    (None, None) if entries.original.is_empty() => {}
                    _ => return false,
                }
                queue.insert(at, song);
                entries.current.insert(at, key);
                entries.move_suggestion(at, suggested);
                Edit {
                    key,
                    at,
                    action: Action::Remove,
                }
            }
            _ if entries.key_at(at) != Some(key) => return false,
            Action::Remove => {
                let suggested = entries.suggested_at(at);
                let original = entries.remove(at, original);
                let removed = Removed {
                    song: queue.remove(at),
                    original,
                };
                Edit {
                    key,
                    at,
                    action: Action::Insert(Box::new(removed), suggested),
                }
            }
            Action::Move { to, suggested } => {
                if to <= current || to >= queue.len() || to == at {
                    return false;
                }
                let was = entries.suggested_at(at);
                let song = queue.remove(at);
                queue.insert(to, song);
                entries.move_to(at, to);
                if was != suggested {
                    entries.move_suggestion(to, suggested);
                }
                Edit {
                    key,
                    at: to,
                    action: Action::Move {
                        to: at,
                        suggested: was,
                    },
                }
            }
        };
        self.revision = self.revision.wrapping_add(1);
        let step = Step {
            requests,
            playing,
            len: queue.len(),
            edit: inverse,
        };
        match direction {
            Direction::Undo => self.redo.push(step),
            Direction::Redo => self.undo.push_back(step),
            Direction::Record => {
                self.redo.clear();
                if self.undo.len() == LIMIT {
                    self.undo.pop_front();
                }
                self.undo.push_back(step);
            }
        }
        true
    }
}
