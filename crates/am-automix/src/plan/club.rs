//! AutoMix for dance music: mixes of 4 to 64 bars that begin, change hands and
//! end where the phrases of both songs do.
//!
//! What cannot be done well is left out first, whatever else is good about it.
//! The rest is given a mark from 0 to 1 for each thing a DJ listens to, and the
//! best sum of them, each with its [`Weights`], is the mix.

use am_analysis::key::{self, Key};
use am_analysis::{Bar, Phrases};

use super::{
    alike, empty, gone, marked, on_grids, speeds, trusted, Idea, Request, Style, View, RINGS,
};
use crate::moves;
use crate::plan::{drifts, leading, moment_of, Mix};
use crate::render::Score;
use crate::stretch::Path;

/// How much is done to pass from a song to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Drive {
    /// Long blends, almost without effects.
    Smooth,
    #[default]
    Balanced,
    /// Shorter ones that arrive on the drops, with filters and reverb.
    Energetic,
}

/// How much each thing counts, in parts of their sum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weights {
    pub phrases: u8,
    pub harmony: u8,
    pub voices: u8,
    pub energy: u8,
    pub tempo: u8,
    pub bass: u8,
    pub loudness: u8,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            phrases: 25,
            harmony: 20,
            voices: 15,
            energy: 15,
            tempo: 10,
            bass: 10,
            loudness: 5,
        }
    }
}

/// What the plan is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Club {
    pub drive: Drive,
    /// Seconds no mix gets to: it is all kept in memory.
    pub longest: u16,
    pub weights: Weights,
    /// Only mixes of so many bars, to compare them with the one chosen.
    pub only: Option<u8>,
}

impl Default for Club {
    fn default() -> Self {
        Self {
            drive: Drive::default(),
            longest: 125,
            weights: Weights::default(),
            only: None,
        }
    }
}

/// The marks of a mix, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Marks {
    pub phrases: f32,
    pub harmony: f32,
    pub voices: f32,
    pub energy: f32,
    pub tempo: f32,
    pub bass: f32,
    pub loudness: f32,
}

impl Marks {
    fn sum(&self, weights: &Weights) -> f32 {
        let pairs = [
            (self.phrases, weights.phrases),
            (self.harmony, weights.harmony),
            (self.voices, weights.voices),
            (self.energy, weights.energy),
            (self.tempo, weights.tempo),
            (self.bass, weights.bass),
            (self.loudness, weights.loudness),
        ];
        let all: f32 = pairs.iter().map(|pair| f32::from(pair.1)).sum();
        let sum: f32 = pairs.iter().map(|pair| pair.0 * f32::from(pair.1)).sum();
        sum / all.max(1.0)
    }
}

/// How many ideas were left out, and for which fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Refused {
    pub phrases: u32,
    pub voices: u32,
    pub notes: u32,
    pub music: u32,
}

/// The best mix of some other length, that was not chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Other {
    pub bars: i64,
    pub swap: i64,
    pub current: i64,
    pub next: i64,
    pub marks: Marks,
    pub worth: f32,
}

/// Why a mix is as it is, for who works on AutoMix.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub style: Style,
    pub bars: i64,
    /// The bar of each song with which the mix begins, and those until the
    /// next one leads.
    pub current: i64,
    pub next: i64,
    pub swap: i64,
    /// Seconds: where the current song begins to leave and the next one is
    /// entered, how long the mix is and when in it the bass passes.
    pub leaves: f64,
    pub enters: f64,
    pub length: f64,
    pub passes: f64,
    /// Beats per minute of each song and how steadily it keeps them.
    pub tempo: [(f64, f32); 2],
    /// The key of each song in the bars that are mixed, when it is clear.
    pub keys: [Option<Key>; 2],
    /// How clear the phrases of each are.
    pub phrases: [f32; 2],
    pub speed: f64,
    pub shift: i64,
    pub marks: Marks,
    /// The sum of the marks, less what is lost for its length, for what is
    /// left out of the songs and for the sound.
    pub worth: f32,
    /// From 0 to 1: also how much of the above is to be believed.
    pub trust: f32,
    pub tried: u32,
    pub refused: Refused,
    /// From the best to the worst.
    pub others: Vec<Other>,
}

impl Report {
    /// What speaks for the mix, and what against it.
    fn reasons(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let marks = &self.marks;
        let named = [
            (
                marks.phrases,
                "phrases line up",
                "phrases do not line up well",
            ),
            (marks.harmony, "notes go together", "notes may clash"),
            (
                marks.voices,
                "no voices over each other",
                "voices may overlap",
            ),
            (marks.energy, "energy goes on", "energy changes"),
            (marks.tempo, "tempos are near", "tempos are far"),
            (marks.bass, "one bass at a time", "bass is missing"),
            (marks.loudness, "same loudness", "loudness differs"),
        ];
        let good = named.iter().filter(|one| one.0 >= 0.8).map(|one| one.1);
        let bad = named.iter().filter(|one| one.0 < 0.6).map(|one| one.2);
        (good.collect(), bad.collect())
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let clock = |time: f64| format!("{}:{:04.1}", (time / 60.0) as i64, time.rem_euclid(60.0));
        let key = |key: &Option<Key>| {
            key.map_or("unclear".to_owned(), |key| {
                format!("{} {} ({:.2})", key.name(), key.camelot(), key.confidence)
            })
        };
        let marks = |marks: &Marks| {
            format!(
                "phrases {:.2}, harmony {:.2}, voices {:.2}, energy {:.2}, tempo {:.2}, \
                 bass {:.2}, loudness {:.2}",
                marks.phrases,
                marks.harmony,
                marks.voices,
                marks.energy,
                marks.tempo,
                marks.bass,
                marks.loudness,
            )
        };
        let [old, new] = &self.tempo;
        let (good, bad) = self.reasons();
        writeln!(
            f,
            "{:?} of {} bars, {:.1} s; bass passes after {} bars, {:.1} s",
            self.style, self.bars, self.length, self.swap, self.passes
        )?;
        writeln!(
            f,
            "  leaves at {} (bar {}), enters at {} (bar {})",
            clock(self.leaves),
            self.current,
            clock(self.enters.max(0.0)),
            self.next
        )?;
        writeln!(
            f,
            "  tempo {:.1} ({:.2}) to {:.1} ({:.2}), next song at {:.1}% of its speed",
            old.0,
            old.1,
            new.0,
            new.1,
            self.speed * 100.0
        )?;
        writeln!(
            f,
            "  key {} to {}, moved by {}; phrases clear {:.2} and {:.2}",
            key(&self.keys[0]),
            key(&self.keys[1]),
            self.shift,
            self.phrases[0],
            self.phrases[1]
        )?;
        writeln!(f, "  marks: {}", marks(&self.marks))?;
        writeln!(
            f,
            "  worth {:.3}, trust {:.2}; for: {}; against: {}",
            self.worth,
            self.trust,
            good.join(", "),
            if bad.is_empty() {
                "nothing".to_owned()
            } else {
                bad.join(", ")
            }
        )?;
        write!(
            f,
            "  {} tried; refused: {} off the phrases, {} for voices, {} for notes, {} for lack of music",
            self.tried,
            self.refused.phrases,
            self.refused.voices,
            self.refused.notes,
            self.refused.music
        )?;
        for other in &self.others {
            write!(
                f,
                "\n  instead: {} bars, bass after {}, from bar {} into {}: worth {:.3} ({})",
                other.bars,
                other.swap,
                other.current,
                other.next,
                other.worth,
                marks(&other.marks)
            )?;
        }
        Ok(())
    }
}

/// Bars of a mix, and those after which the next song takes the bass.
const SHAPES: [(i64, i64); 10] = [
    (4, 4),
    (8, 4),
    (8, 8),
    (16, 8),
    (16, 12),
    (16, 16),
    (32, 16),
    (32, 24),
    (64, 32),
    (64, 48),
];
/// Worse than this, the usual AutoMix or a fade is better.
const LEAST: f32 = 0.58;
/// With phrases this clear, a mix that ignores them is not made.
const CLEAR: f32 = 0.4;

impl Drive {
    /// The largest change of tempo that is not heard as one.
    fn fastest(self) -> f64 {
        match self {
            Drive::Smooth => 0.06,
            Drive::Balanced => 0.08,
            Drive::Energetic => 0.10,
        }
    }

    /// The usual length, as a power of two, and how much another one costs.
    fn usual(self) -> (f32, f32) {
        match self {
            Drive::Smooth => (4.6, 0.04),
            Drive::Balanced => (4.0, 0.045),
            Drive::Energetic => (3.4, 0.05),
        }
    }
}

/// The two songs and what is known of their parts.
struct Pair<'a> {
    request: &'a Request<'a>,
    club: &'a Club,
    old: View,
    new: View,
    parts: [Phrases; 2],
    speed: f64,
    louder: f32,
    /// How long a mix these songs have room for, as a power of two.
    room: f32,
}

pub(super) fn plan(request: &Request, club: &Club) -> Option<(Mix, Score)> {
    let (old, new) = (
        trusted(&request.current.tail)?,
        trusted(&request.next.head)?,
    );
    let tempo = [&old.pulse, &new.pulse].map(|pulse| (pulse.bpm(), pulse.trust));
    let (speed, _) = speeds(&old.pulse, &new.pulse);
    if (speed - 1.0).abs() > club.drive.fastest() {
        tracing::debug!(speed, "too far for a club mix");
        return None;
    }
    let (old, new, speed) = on_grids(request, old, new);
    let parts = [&old, &new].map(|view| Phrases::of(&view.grid.bars));
    let louder = louder(request);
    let mut pair = Pair {
        request,
        club,
        old,
        new,
        parts,
        speed,
        louder,
        room: 0.0,
    };
    pair.room = pair.room();
    let (best, mut report) = pair.best()?;
    report.tempo = tempo;
    let Idea { swap, bars, .. } = best;
    let (old, new) = (&pair.old, &pair.new.from(best.begins));
    let (mut mix, time) = super::placed(&best, old, new, speed);
    // It leads once it has the bass, also for what the player shows.
    mix.swap = time(swap.min(bars) as f64);
    let moment = moment_of(&best, old, new, &time);
    let score = moves::club(&moment, club.drive);
    let mut score = Score {
        shift: report.shift as f64,
        echo: time(0.75 / 4.0),
        louder,
        ..score
    };
    let (late, other) = drifts(&best, request, old, new);
    mix.moved(&mut score, late, other);
    (report.leaves, report.enters) = (mix.leaves, mix.path.enters);
    (report.length, report.passes) = (mix.length, mix.swap);
    score.why = Some(Box::new(report));
    Some((mix, score))
}

/// How much louder the next song is to the ear, in dB.
fn louder(request: &Request) -> f32 {
    let (old, new) = (request.current, request.next);
    match (old.loudness, new.loudness) {
        (Some(old), Some(new)) => new - old,
        _ => new.usual() - old.usual(),
    }
}

/// How much a bar plays, in dB from the usual of its song.
fn strength(bar: &Bar) -> f32 {
    (0.45 * bar.bass + 0.35 * bar.middle + 0.2 * bar.high).max(-20.0)
}

impl Pair<'_> {
    /// The bars both songs have to be mixed: at the end of the one and before
    /// the next one gets to its voice or to its first drop.
    fn room(&self) -> f32 {
        let (old, new) = (&self.old, &self.new);
        let last = old.grid.when(old.end).floor() as i64;
        let free = |view: &View, bar: i64| {
            view.voice(bar) < 0.3 && gone(view, bar) < 0.5 && view.bar(bar).beat > super::MARKED
        };
        let ending = (0..last).rev().take_while(|bar| free(old, *bar)).count();
        let drop = self.parts[1].drops().find(|bar| *bar >= 4);
        let beginning = (0..drop.unwrap_or(64))
            .take_while(|bar| free(new, *bar))
            .count();
        (ending.min(beginning).clamp(4, 64) as f32).log2()
    }

    fn best(&self) -> Option<(Idea, Report)> {
        let (old, new) = (&self.old, &self.new);
        let bar = old.grid.bar();
        // At least half of the song is heard before anything happens to it.
        let half = old.start + (old.end - old.start) * 0.5;
        let first = old.grid.when(self.request.earliest.max(half)).ceil() as i64;
        // The last bar may end a moment before its time.
        let last = (old.grid.when(old.end) + 0.1).floor() as i64;
        let farthest =
            new.grid
                .when(new.start + ((new.end - new.start) * 0.4).min(100.0)) as i64;
        let (mut tried, mut refused) = (0, Refused::default());
        // The best of each shape.
        let mut found: Vec<(Idea, Marks, f32, i64)> = Vec::new();
        for (bars, swap) in SHAPES {
            if self.club.only.is_some_and(|only| i64::from(only) != bars) {
                continue;
            }
            let mut best: Option<(Idea, Marks, f32, i64)> = None;
            let leaving = leading(swap, bars, bar, self.speed);
            let length = leaving.when(bars as f64 * bar);
            // Most of each song is heard alone.
            let most = 0.45 * (old.end - old.start).min(new.end - new.start);
            if length > f64::from(self.club.longest).min(most) {
                continue;
            }
            let path = Path {
                speed: self.speed,
                ends: 1.0,
                ..leaving
            };
            let need = path.at((length + RINGS).max(path.settled()));
            let entry = farthest.min(new.grid.when(new.end - need).floor() as i64);
            for current in first..=last - bars {
                for next in -swap / 2..=entry {
                    tried += 1;
                    let idea = Idea {
                        style: Style::Swap,
                        swap,
                        bars,
                        current,
                        next,
                        begins: 0,
                        held: None,
                        worth: 0.0,
                    };
                    let Some((marks, worth, shift)) = self.marks(&idea, &mut refused) else {
                        continue;
                    };
                    if best.is_none_or(|best| worth > best.2) {
                        best = Some((idea, marks, worth, shift));
                    }
                }
            }
            found.extend(best);
        }
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        let Some((&(idea, marks, worth, shift), rest)) = found.split_first() else {
            tracing::debug!(tried, ?refused, "no club mix can be done");
            return None;
        };
        let mut report = self.report(&idea, marks, worth, shift);
        (report.tried, report.refused) = (tried, refused);
        report.others = rest
            .iter()
            .map(|(idea, marks, worth, _)| Other {
                bars: idea.bars,
                swap: idea.swap,
                current: idea.current,
                next: idea.next,
                marks: *marks,
                worth: *worth,
            })
            .collect();
        if report.worth < LEAST {
            tracing::debug!("no club mix is good enough: {report}");
            return None;
        }
        Some((idea, report))
    }

    /// The marks of an idea, what they are worth and the half tones the
    /// current song is moved by. `None` when it has a fault nothing makes up for.
    fn marks(&self, idea: &Idea, refused: &mut Refused) -> Option<(Marks, f32, i64)> {
        let (old, new, weights) = (&self.old, &self.new, &self.club.weights);
        let [own, other] = &self.parts;
        let &Idea {
            swap,
            bars,
            current,
            next,
            ..
        } = idea;
        let (swaps, takes, ends) = (current + swap, next + swap, current + bars);

        // The phrases: the new one of the next song begins with one of the
        // current, which is what makes it sound meant.
        let (leaves, arrives) = (own.starts(swaps), other.starts(takes));
        let lost = |phrases: &Phrases, start: f32| phrases.trust > CLEAR && start < 0.5;
        if lost(own, leaves) || lost(other, arrives) || takes < 0 {
            refused.phrases += 1;
            return None;
        }
        // Without a clear one on either side, by fours at least.
        if own.trust.max(other.trust) <= CLEAR && leaves.max(arrives) < 0.2 {
            refused.phrases += 1;
            return None;
        }
        let steady = old.grid.pulse.trust.min(new.grid.pulse.trust);
        let phrases = 0.35 * leaves
            + 0.35 * arrives
            + 0.1 * own.starts(current)
            + 0.05 * own.starts(ends)
            + 0.15 * steady;

        // Something to mix: the beat of the current song until the other has
        // its own, then that one, alone and in full.
        let missing = old.mean(current, swaps, gone);
        let after = new.mean(takes, takes + 8, gone);
        let beats = marked(&old.grid, current) && marked(&new.grid, takes);
        if missing > 0.35 || after > 0.5 || !beats || new.waits(next) * 2 > swap {
            refused.music += 1;
            return None;
        }

        // The voices, less sure when they are only guessed.
        let sung = |bar: i64| {
            let shown = (bar as f32 / swap as f32).clamp(0.35, 1.0);
            let stays = 1.0 - ((bar - swap) as f32 / (bars - swap).max(1) as f32).clamp(0.0, 1.0);
            old.voice(current + bar) * stays * new.voice(next + bar) * shown
        };
        let both: f32 = (0..bars).map(sung).sum();
        let sure = old.first_line.is_some() && new.first_line.is_some();
        if sure && both >= 1.0 {
            refused.voices += 1;
            return None;
        }
        let voices = if sure {
            1.0 - both
        } else {
            // Loud middle sounds may be anything: some doubt, not a verdict.
            (0.8 - 0.5 * both / bars as f32 * 6.0).clamp(0.3, 0.8)
        };

        let (harmony, shift) = self.harmony(idea);
        if harmony < 0.2 && bars > 8 {
            refused.notes += 1;
            return None;
        }

        // As strong after as it was before, and never empty in between.
        let before = old.mean(current - 8, current.max(1), |view, at| {
            strength(view.bar(at))
        });
        let then = new.mean(takes, takes + 8, |view, at| strength(view.bar(at)));
        let grows = f32::from(self.club.drive == Drive::Energetic) * 2.0;
        let step = then - before - grows;
        // Falling is worse than rising.
        let step = if step < 0.0 { -step } else { step * 0.6 };
        let energy = (1.0 - step / 10.0).clamp(0.0, 1.0) * (1.0 - missing);

        let much = (self.speed - 1.0).abs() / self.club.drive.fastest();
        let tempo = 1.0 - 0.8 * much as f32;

        // One bass until the swap and the other from there on.
        let holds = 1.0 - old.mean(current, swaps, empty);
        let gets = 1.0 - new.mean(takes, takes + 8, empty);
        let bass = 0.4 * holds + 0.6 * gets;
        let loudness = (1.0 - self.louder.abs() / 12.0).clamp(0.0, 1.0);
        let marks = Marks {
            phrases,
            harmony,
            voices,
            energy,
            tempo,
            bass,
            loudness,
        };

        let mut worth = marks.sum(weights);
        // How long: near the usual of who asked, and what the songs have room for.
        let (usual, costs) = self.club.drive.usual();
        let wanted = 0.6 * usual + 0.4 * self.room;
        worth -= costs * ((bars as f32).log2() - wanted).abs();
        // The next song lands on its drop, more so when that is what is wanted.
        let lands = new.bar(takes).drop;
        worth += lands
            * match self.club.drive {
                Drive::Smooth => 0.02,
                Drive::Balanced => 0.05,
                Drive::Energetic => 0.09,
            };
        // One song over the bass of the other is what a blend is made of; to go
        // at once, on the drop, is for who wants more of a jolt.
        if swap == bars {
            worth -= match self.club.drive {
                Drive::Smooth => 0.07,
                Drive::Balanced => 0.04,
                Drive::Energetic => 0.0,
            };
        }
        // The best moments are not to be thrown away.
        let lost_drops = own.drops().filter(|bar| *bar >= swaps).count()
            + other.drops().filter(|bar| *bar > 0 && *bar < takes).count();
        worth -= 0.06 * lost_drops as f32;
        let left = (old.full_until - old.grid.at(ends as f64)).max(0.0);
        let skipped = (new.grid.at(next.max(0) as f64) - new.start).max(0.0);
        worth -= (0.0015 * (left - 15.0).max(0.0) + 0.002 * (skipped - 8.0).max(0.0)) as f32;
        // Cutting a line in the middle.
        if ends < old.voice.len() as i64 {
            worth -= 0.05 * old.voice(ends - 1).min(old.voice(ends));
        }
        // What stretching, moving the key and repeating do to the sound.
        worth -= 0.03 * much as f32 * (bars as f32 / 32.0).min(1.5);
        worth -= 0.04 * shift.abs() as f32;
        worth -= if next < 0 { 0.04 } else { 0.0 };
        if self.request.last == Some(idea.style) && bars == 16 {
            // Not always the same.
            worth -= 0.005;
        }
        Some((marks, worth, shift))
    }

    /// How well the notes of the bars mixed go together, from 0 to 1, and the
    /// half tones that help: only one, when it changes much and nobody sings.
    fn harmony(&self, idea: &Idea) -> (f32, i64) {
        let (old, new) = (&self.old, &self.new);
        let together = |by: i64| {
            let (mut sum, mut weight) = (0.0, 1e-6);
            for bar in 0..idea.bars {
                let (a, b) = (old.bar(idea.current + bar), new.bar(idea.next + bar));
                let heard = ((a.middle.min(b.middle) + 14.0) / 10.0).clamp(0.0, 1.0);
                sum += heard * alike(&a.notes, by, &b.notes);
                weight += heard;
            }
            // Drums alone go with anything.
            let sure = (weight / idea.bars as f32 * 2.0).min(1.0);
            let own = ((sum / weight + 0.3) / 1.1).clamp(0.0, 1.0);
            own * sure + 0.75 * (1.0 - sure)
        };
        let plain = together(0);
        let keys = self.keys(idea);
        // The wheel counts as much as both keys are clear.
        let wheel = |own: f32| match keys {
            [Some(a), Some(b)] => {
                let sure = (a.confidence.min(b.confidence) - 0.6).clamp(0.0, 0.4);
                let mark = [1.0, 0.85, 0.25][usize::from(a.distance(&b).min(2))];
                own * (1.0 - sure) + mark * sure
            }
            _ => own,
        };
        let sings = old.mean(idea.current, idea.current + idea.bars, View::voice);
        if plain < 0.45 && sings < 0.2 {
            let moved = [1i64, -1].map(|by| (together(by), by));
            let best = moved.into_iter().max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((mark, by)) = best.filter(|best| best.0 > plain + 0.35) {
                return (mark, by);
            }
        }
        (wheel(plain), 0)
    }

    /// The keys of the bars that are mixed, not of the whole songs.
    fn keys(&self, idea: &Idea) -> [Option<Key>; 2] {
        [(&self.old, idea.current), (&self.new, idea.next)].map(|(view, from)| {
            let mut notes = [0.0f32; 12];
            for bar in from..from + idea.bars {
                let bar = view.bar(bar);
                let heard = ((bar.middle + 14.0) / 10.0).clamp(0.0, 1.0);
                for (sum, note) in notes.iter_mut().zip(bar.notes) {
                    *sum += note * heard;
                }
            }
            Some(key::estimate(&notes)).filter(|key| key.confidence > 0.6)
        })
    }

    fn report(&self, idea: &Idea, marks: Marks, worth: f32, shift: i64) -> Report {
        let phrases = [self.parts[0].trust, self.parts[1].trust];
        let pulse = |view: &View| view.grid.pulse.trust;
        let steady = pulse(&self.old).min(pulse(&self.new));
        let told = 0.5 + 0.5 * phrases[0].min(phrases[1]);
        Report {
            style: idea.style,
            bars: idea.bars,
            current: idea.current,
            next: idea.next,
            swap: idea.swap,
            leaves: 0.0,
            enters: 0.0,
            length: 0.0,
            passes: 0.0,
            tempo: Default::default(),
            keys: self.keys(idea),
            phrases,
            speed: self.speed,
            shift,
            marks,
            worth,
            trust: (worth * told * (0.6 + 0.4 * steady)).clamp(0.0, 1.0),
            tried: 0,
            refused: Refused::default(),
            others: Vec::new(),
        }
    }
}
