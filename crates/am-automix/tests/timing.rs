//! Whole songs, made here, whose drummers do not keep exactly one tempo: how
//! far apart the hits of the two are heard during the mix.

use am_analysis::{shape, Shape, Small};
use am_automix::{plan, render, Length, Mix, Pcm, Piece, Request, Score, Style};
use std::f64::consts::TAU;

const RATE: u32 = 44_100;

/// A kick and a click on each beat, over a chord that changes at each bar.
/// `sway` is how far the drummer goes from the tempo and back, in seconds.
fn song(bpm: f64, seconds: f64, sway: f64) -> Pcm {
    let beat = 60.0 / bpm;
    let place = |count: f64| 0.4 + count * beat + sway * (TAU * count / 220.0).sin();
    let mut samples = vec![0.0f32; (seconds * f64::from(RATE)) as usize];
    for (index, sample) in samples.iter_mut().enumerate() {
        let time = index as f64 / f64::from(RATE);
        let mut count = ((time - 0.4) / beat).floor().max(0.0);
        if place(count) > time {
            count -= 1.0;
        } else if place(count + 1.0) <= time {
            count += 1.0;
        }
        if count < 0.0 {
            continue;
        }
        let into = time - place(count);
        let size = if (count as usize).is_multiple_of(4) {
            1.0
        } else {
            0.8
        };
        let hit = (TAU * 1_900.0 * into).cos() * (-into * 90.0).exp() * 0.5
            + (TAU * 60.0 * into).sin() * (-into * 14.0).exp() * 0.3;
        let root = [220.0, 174.6, 261.6, 196.0][count as usize / 4 % 4];
        let chord = (TAU * root * time).sin() + (TAU * root * 1.5 * time).sin();
        *sample = (hit * size + chord * 0.03) as f32;
    }
    Pcm::new(RATE, 1, samples)
}

fn study(song: &Pcm) -> Shape {
    let mut small = Small::new(song.rate, song.channels);
    small.push(&song.samples);
    shape(&small)
}

/// When the hits of a song are heard in the mix, with the other one silent.
fn hits(current: &Pcm, next: &Pcm, mix: &Mix, score: &Score) -> Vec<f64> {
    let piece = |pcm| Piece { pcm, from: 0.0 };
    // With what is held or repeated, but without the hands on the knobs.
    let score = Score {
        cuts: score.cuts.clone(),
        ..Default::default()
    };
    let made = render(piece(current), piece(next), mix, &score).samples;
    let mut found: Vec<usize> = Vec::new();
    for at in 1..made.len() - 2 {
        let far = found.last().is_none_or(|last| at - last > 4_000);
        if far && (made[at + 2] - made[at - 1]).abs() > 0.2 {
            found.push(at);
        }
    }
    let times = found.into_iter().map(|at| at as f64 / f64::from(RATE));
    times.filter(|time| *time < mix.length).collect()
}

#[test]
fn the_drums_of_the_two_songs_are_heard_as_one() {
    for (bpm, sways) in [
        ((120.0, 120.0), (0.0, 0.0)),
        ((124.0, 119.0), (0.0, 0.0)),
        ((120.0, 126.0), (0.02, -0.02)),
        ((104.0, 100.0), (0.03, 0.025)),
    ] {
        let (current, next) = (song(bpm.0, 170.0, sways.0), song(bpm.1, 170.0, sways.1));
        let shapes = (study(&current), study(&next));
        let (mix, score) = plan(&Request {
            current: &shapes.0,
            next: &shapes.1,
            current_words: Some(&[]),
            next_words: Some(&[]),
            earliest: 10.0,
            untouched: false,
            length: Length::Medium,
            last: None,
        })
        .expect("a mix");
        assert_ne!(mix.style, Style::Fade, "{bpm:?} {sways:?}");
        let silent = |pcm: &Pcm| Pcm::new(RATE, 1, vec![0.0; pcm.samples.len()]);
        let old = hits(&current, &silent(&next), &mix, &score);
        let new = hits(&silent(&current), &next, &mix, &score);
        let mut off: Vec<f64> = new
            .iter()
            .filter_map(|time| {
                let far = old.iter().map(|other| (time - other).abs() * 1_000.0);
                far.min_by(f64::total_cmp).filter(|far| *far < 120.0)
            })
            .collect();
        assert!(off.len() > 15, "{} hits together", off.len());
        off.sort_by(f64::total_cmp);
        let (middle, worst) = (off[off.len() / 2], off[off.len() - 1]);
        eprintln!("{bpm:?} {sways:?}: usually {middle:.1} ms apart, at most {worst:.1}");
        assert!(middle < 5.0 && worst < 10.0, "{middle} {worst} ms");
    }
}
