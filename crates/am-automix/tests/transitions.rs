//! Measured AutoMix transitions using only synthetic grids, timestamps and noise.

use am_analysis::{Bar, Grid, Pulse, Shape};
use am_automix::{plan, render, Length, Mix, Pcm, Piece, Request, Score, Style};

fn shape(seconds: f64, bpm: f64, trust: f32) -> Shape {
    let pulse = Pulse {
        beat: 60.0 / bpm,
        bar: 0.0,
        trust,
    };
    let grid = Grid {
        pulse,
        bars: (0..(seconds / (4.0 * pulse.beat)) as usize)
            .map(|n| {
                let seam = if n % 8 == 0 { 1.0 } else { 0.1 };
                Bar {
                    beat: 1.0,
                    turn: seam,
                    seam,
                    ..Default::default()
                }
            })
            .collect(),
    };
    Shape {
        length: seconds,
        start: 0.0,
        end: seconds,
        full_until: seconds,
        head: Some(grid.clone()),
        tail: Some(grid),
        levels: vec![-14.0; (seconds * 10.0) as usize],
        loudness: None,
        onsets: vec![],
        every: 170.0,
    }
}

fn pair<'a>(current: &'a Shape, next: &'a Shape) -> Request<'a> {
    Request {
        current,
        next,
        current_words: None,
        next_words: None,
        earliest: 10.0,
        untouched: false,
        length: Length::Medium,
        last: None,
    }
}

#[test]
fn short_songs_leave_room_for_the_next_song_and_the_effects() {
    let current = shape(120.0, 120.0, 0.9);
    let mut overruns = 0;
    let mut cases = 0;
    for seconds in [
        0.5, 1.0, 3.5, 4.0, 6.0, 8.0, 10.0, 11.0, 12.0, 13.0, 16.0, 19.0, 20.0, 24.0, 32.0, 48.0,
    ] {
        let mut next = shape(seconds, 116.0, 0.9);
        next.start = 0.1;
        for length in [Length::Short, Length::Medium, Length::Long] {
            let (mix, score) = plan(&Request {
                length,
                ..pair(&current, &next)
            })
            .unwrap();
            let end = score.parts(&mix)[1].1;
            if end > next.end {
                eprintln!("{seconds}s {length:?} {:?} needs {end:.2}s", mix.style);
                overruns += 1;
            }
            cases += 1;
            assert!(mix.leaves >= 10.0 && mix.length > 0.0);
        }
    }
    eprintln!("overruns: {overruns}/{cases}");
    assert_eq!(overruns, 0);
}

#[test]
fn an_uncertain_pulse_cannot_drive_a_large_tempo_change() {
    let old = shape(104.0, 120.0, 0.9);
    let mut next = shape(120.0, 88.0, 0.4);
    let (mix, _) = plan(&pair(&old, &next)).unwrap();
    eprintln!(
        "uncertain: {:?}, initial speed {:.4}",
        mix.style, mix.path.speed
    );
    assert_eq!((mix.style, mix.path.speed), (Style::Fade, 1.0));
    assert!(mix.length <= 2.0, "at most one outgoing bar");
    next.head.as_mut().unwrap().pulse.trust = 0.9;
    let (strong, _) = plan(&pair(&old, &next)).unwrap();
    assert!(strong.tempo.is_some());

    // The same pulse counted twice as fast needs no stretching.
    let fast = shape(128.0, 144.0, 0.4);
    let slow = shape(128.0, 72.0, 0.9);
    for request in [pair(&fast, &slow), pair(&slow, &fast)] {
        let (mix, _) = plan(&request).unwrap();
        assert!(mix.tempo.is_some());
        assert!((mix.path.speed - 1.).abs() < 1e-8);
    }
}

#[test]
fn back_to_back_lyrics_get_a_clean_handoff_even_on_a_grid() {
    let old = shape(112.0, 120.0, 0.9);
    let lines: Vec<_> = (0..32)
        .map(|line| {
            let start = f64::from(line * 4);
            (start, start + 3.95)
        })
        .collect();
    for trust in [0.9, 0.0] {
        let next = shape(128.0, 124.0, trust);
        let (mix, score) = plan(&Request {
            current_words: Some(&lines[..28]),
            next_words: Some(&lines),
            ..pair(&old, &next)
        })
        .unwrap();
        eprintln!(
            "both voiced {trust}: {:?}, {:.2}s plus {:.2}s tail",
            mix.style,
            mix.length,
            score.lasts(&mix) - mix.length
        );
        assert!(mix.length <= 1.0);
        assert_eq!(score.lasts(&mix), mix.length);
        assert_eq!(mix.path.enters, next.start);
    }
}

fn noise(seed: u32, rate: u32, channels: usize, seconds: usize) -> Pcm {
    let mut state = seed;
    let samples = (0..rate as usize * channels * seconds).map(|_| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state as f32 / u32::MAX as f32 - 0.5) * 0.5
    });
    Pcm::new(rate, channels, samples.collect())
}

fn deviation(mix: &Mix, score: &Score, current: &Pcm, next: &Pcm) -> f64 {
    let old = Piece {
        pcm: current,
        from: mix.leaves,
    };
    let new = Piece {
        pcm: next,
        from: mix.path.enters,
    };
    let made = render(old, new, mix, score);
    let power = |samples: &[f32]| {
        samples.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / samples.len() as f64
    };
    let nominal = power(&current.samples);
    let deviation = |part: &[f32]| (10.0 * (power(part) / nominal).log10()).abs();
    assert!(made
        .samples
        .iter()
        .all(|x| x.is_finite() && x.abs() <= 0.981));
    assert_eq!(made.next, made.samples.len() / current.channels);
    let block = current.rate as usize / 10 * current.channels;
    made.samples
        .chunks_exact(block)
        .map(deviation)
        .fold(0.0, f64::max)
}

#[test]
fn a_late_fade_keeps_the_level_of_independent_and_identical_inputs() {
    let old = shape(120.0, 120.0, 0.0);
    let next = shape(120.0, 128.0, 0.0);
    let (mix, score) = plan(&Request {
        earliest: old.end - 1.0,
        ..pair(&old, &next)
    })
    .unwrap();
    let mut worst: f64 = 0.;
    for (rate, channels) in [(44_100, 2), (48_000, 1), (96_000, 2)] {
        let a = noise(23, rate, channels, 1);
        let b = noise(49, rate, channels, 1);
        let different = deviation(&mix, &score, &a, &b);
        let same = deviation(&mix, &score, &a, &a);
        let mut related = b;
        for (y, x) in related.samples.iter_mut().zip(&a.samples) {
            *y = 0.8 * *y + 0.6 * x;
        }
        let partial = deviation(&mix, &score, &a, &related);
        eprintln!("{rate} Hz, {channels} ch, max change in dB: unrelated {different:.3}, related {partial:.3}, identical {same:.3}");
        worst = worst.max(different).max(same).max(partial);
    }
    assert!(worst < 0.4, "largest deviation {worst:.3} dB");
}

#[test]
fn harmonically_unrelated_signals_do_not_look_identical_on_a_regular_stride() {
    let old = shape(120.0, 120.0, 0.0);
    let next = shape(120.0, 128.0, 0.0);
    let (mix, score) = plan(&Request {
        earliest: old.end - 1.0,
        ..pair(&old, &next)
    })
    .unwrap();
    // At 48 kHz these test tones agree on every twelfth frame but are independent.
    let tone = |hz: f64| {
        let samples = (0..48_000).map(|n| {
            let phase = f64::from(n) * std::f64::consts::TAU * hz / 48_000.;
            phase.sin() as f32 * 0.25
        });
        Pcm::new(48_000, 1, samples.collect())
    };
    let error = deviation(&mix, &score, &tone(713.), &tone(4_713.));
    assert!(error < 0.2, "{error:.3} dB");
}

#[test]
fn a_steady_middle_is_not_a_beat_on_a_quiet_ending() {
    let mut old = shape(128.0, 120.0, 0.9);
    let next = shape(128.0, 123.0, 0.9);
    let late = |current: &Shape| {
        plan(&Request {
            earliest: 94.0,
            ..pair(current, &next)
        })
        .unwrap()
        .0
    };
    assert!(late(&old).tempo.is_some());
    // The tail still has energy, but no longer marks time on this grid.
    for bar in &mut old.tail.as_mut().unwrap().bars[46..] {
        bar.beat = 0.0;
    }
    assert_eq!(late(&old).style, Style::Fade);
}

#[test]
fn a_known_vocal_gap_bounds_the_fade_and_the_beat_snap() {
    let old = shape(120.0, 120.0, 0.9);
    let next = shape(120.0, 120.0, 0.0);
    let (mix, score) = plan(&Request {
        current_words: Some(&[(110., 119.9)]),
        next_words: Some(&[(2.3, 4.)]),
        ..pair(&old, &next)
    })
    .unwrap();
    assert!((mix.leaves - 118.).abs() < 1e-8);
    assert!(score.lasts(&mix) <= 2.4);
}
