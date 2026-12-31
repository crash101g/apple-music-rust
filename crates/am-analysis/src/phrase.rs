//! The parts a song is made of: where its phrases of 8, 16 and 32 bars begin,
//! and what each stretch of it is for.

use crate::shape::Bar;

/// What a stretch of a song is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Intro,
    /// Everybody plays.
    Main,
    /// The bass is gone, for a while.
    Break,
    /// It grows without its bass, up to a drop.
    Build,
    /// Everybody plays again, after a break.
    Drop,
    Outro,
}

/// The phrases of some bars, all of the same song.
#[derive(Debug, Clone, PartialEq)]
pub struct Phrases {
    /// How likely a phrase begins at each bar, from 0 to 1.
    starts: Vec<f32>,
    parts: Vec<Part>,
    /// The first bar of the phrases of eight.
    eight: usize,
    /// How clearly phrases of eight bars are told apart, from 0 to 1.
    pub trust: f32,
}

/// Bars without this much of the usual bass, in dB, have none.
const NO_BASS: f32 = -7.0;

impl Phrases {
    pub fn of(bars: &[Bar]) -> Self {
        let count = bars.len();
        // The first of so many bars that changes most of the times.
        let phase = |long: usize, among: &[usize]| -> (usize, f32) {
            let mean = |first: usize| {
                let turns: Vec<f32> = (first..count).step_by(long).map(|i| bars[i].turn).collect();
                turns.iter().sum::<f32>() / turns.len().max(1) as f32
            };
            let all: Vec<(usize, f32)> = among.iter().map(|at| (*at, mean(*at))).collect();
            let best = all.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
            let best = best.unwrap_or((0, 0.0));
            let others = all.iter().filter(|one| one.0 != best.0).map(|one| one.1);
            let next = others.fold(0.0, f32::max);
            (best.0, ((best.1 - next) / best.1.max(0.05)).clamp(0.0, 1.0))
        };
        let (eight, trust) = phase(8, &[0, 1, 2, 3, 4, 5, 6, 7]);
        let (sixteen, more) = phase(16, &[eight, eight + 8]);
        let (whole, most) = phase(32, &[sixteen, sixteen + 16]);
        // Too few of them say nothing.
        let trust = trust * (count as f32 / 48.0).min(1.0);
        let starts = (0..count).map(|index| {
            let on = |long: usize, first: usize| index % long == first % long;
            let grid = if on(32, whole) && most > 0.2 {
                1.0
            } else if on(16, sixteen) && more > 0.2 {
                0.9
            } else if on(8, eight) {
                0.75
            } else if on(4, eight) {
                0.35
            } else {
                0.0
            };
            // Songs with some bars more in the middle go by what is heard there.
            let here = 0.5 * bars[index].seam + 0.5 * bars[index].turn.max(bars[index].drop);
            (grid * trust + here * (1.0 - trust)).clamp(0.0, 1.0)
        });
        Self {
            starts: starts.collect(),
            parts: parts(bars),
            eight,
            trust,
        }
    }

    /// How likely a phrase begins at a bar. The end of the song, up to a bar
    /// after the last whole one, is such a place if phrases get there.
    pub fn starts(&self, bar: i64) -> f32 {
        match usize::try_from(bar) {
            Ok(bar) if (self.starts.len()..self.starts.len() + 2).contains(&bar) => {
                if bar % 8 == self.eight {
                    1.0
                } else {
                    0.6 * (1.0 - self.trust)
                }
            }
            Ok(bar) => self.starts.get(bar).copied().unwrap_or(0.0),
            Err(_) => 0.0,
        }
    }

    pub fn part(&self, bar: i64) -> Option<Part> {
        self.parts.get(usize::try_from(bar).ok()?).copied()
    }

    /// The bars at which a drop begins.
    pub fn drops(&self) -> impl Iterator<Item = i64> + '_ {
        (0..self.parts.len())
            .filter(|at| {
                self.parts[*at] == Part::Drop && (*at == 0 || self.parts[*at - 1] != Part::Drop)
            })
            .map(|at| at as i64)
    }
}

fn parts(bars: &[Bar]) -> Vec<Part> {
    let count = bars.len();
    let mut parts = vec![Part::Main; count];
    // A bar alone without bass is only a rest.
    let empty = |at: usize| {
        let near = at.saturating_sub(1)..(at + 2).min(count);
        let without = near.clone().filter(|i| bars[*i].bass < NO_BASS).count();
        bars[at].bass < NO_BASS && without * 2 >= near.len()
    };
    let mut at = 0;
    while at < count {
        if !empty(at) {
            at += 1;
            continue;
        }
        let from = at;
        while at < count && empty(at) {
            at += 1;
        }
        let part = match (from, at) {
            (0, _) => Part::Intro,
            (_, end) if end == count => Part::Outro,
            _ => Part::Break,
        };
        parts[from..at].fill(part);
        if at == count || bars[at].drop < 0.5 {
            continue;
        }
        // The last bars before a drop that get louder are its build.
        let level = |i: usize| bars[i].middle.max(bars[i].high);
        let long = (at - from).min(8);
        let half = |range: std::ops::Range<usize>| {
            let count = range.len().max(1) as f32;
            range.map(level).sum::<f32>() / count
        };
        if long >= 4 && half(at - long / 2..at) > half(at - long..at - long / 2) + 1.0 {
            parts[at - long..at].fill(Part::Build);
        }
        let end = (at..count).find(|i| empty(*i)).unwrap_or(count);
        parts[at..end.min(at + 16)].fill(Part::Drop);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parts of so many bars, each as loud in the bass and in the rest.
    fn bars(parts: &[(usize, f32, f32)]) -> Vec<Bar> {
        let mut out: Vec<Bar> = Vec::new();
        for (long, bass, rest) in parts {
            for index in 0..*long {
                let first = index == 0;
                let was = out.last().map_or(-40.0, |bar| bar.bass);
                out.push(Bar {
                    bass: *bass,
                    middle: *rest,
                    high: *rest,
                    beat: 1.0,
                    turn: if first { 1.0 } else { 0.05 },
                    seam: if first { 1.0 } else { 0.2 },
                    drop: if first && bass - was > 10.0 { 1.0 } else { 0.0 },
                    ..Default::default()
                });
            }
        }
        out
    }

    #[test]
    fn phrases_begin_where_the_song_changes() {
        // Three bars before the first phrase: a song seldom begins on it.
        let song = bars(&[
            (3, -20.0, -9.0),
            (16, 0.0, 0.0),
            (16, -20.0, -3.0),
            (32, 0.0, 0.0),
            (16, 0.0, -3.0),
        ]);
        let phrases = Phrases::of(&song);
        assert!(phrases.trust > 0.5, "{}", phrases.trust);
        for bar in [3, 19, 35, 67] {
            assert!(phrases.starts(bar) > 0.7, "{bar}: {}", phrases.starts(bar));
            assert!(phrases.starts(bar + 3) < 0.3 && phrases.starts(bar + 4) < 0.6);
        }
    }

    #[test]
    fn every_part_is_told_from_the_others() {
        let song = bars(&[
            (8, -20.0, -4.0),
            (16, 0.0, 0.0),
            (8, -20.0, -8.0),
            (4, -20.0, -4.0),
            (4, -20.0, 0.0),
            (16, 0.0, 0.0),
            (8, 0.0, -1.0),
            (8, -20.0, -4.0),
        ]);
        let phrases = Phrases::of(&song);
        let part = |bar| phrases.part(bar).expect("a bar");
        assert_eq!(part(2), Part::Intro);
        assert_eq!(part(26), Part::Break);
        assert_eq!(part(38), Part::Build);
        assert_eq!((part(40), part(50)), (Part::Drop, Part::Drop));
        assert_eq!((part(60), part(68)), (Part::Main, Part::Outro));
        assert!(phrases.drops().any(|bar| bar == 40));
        assert_eq!(phrases.part(500), None);
    }

    #[test]
    fn bars_all_alike_are_not_trusted() {
        let flat = vec![Bar::default(); 64];
        assert!(Phrases::of(&flat).trust < 0.1);
        assert_eq!(Phrases::of(&[]).starts(4), 0.0);
    }
}
