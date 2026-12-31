//! Club mixes of dance songs made here, from the sound to the sound: analysed,
//! planned and rendered as the player does.

use am_analysis::{shape, Shape, Small};
use am_automix::{
    plan, render, Club, Drive, Length, Mix, Pcm, Piece, Rendered, Request, Score, Style,
};
use std::f64::consts::TAU;
use std::sync::OnceLock;

const RATE: u32 = 44_100;

/// Bars, and whether the kick, the bass line, the chords and the hats play.
type Part = (usize, [bool; 4]);

/// A club track: 16 bars of drums, 16 more with bass, 32 in full, a break of
/// 16, a drop of 32, then out the way it came in.
const EXTENDED: [Part; 7] = [
    (16, [true, false, false, true]),
    (16, [true, true, false, true]),
    (32, [true, true, true, true]),
    (16, [false, false, true, false]),
    (32, [true, true, true, true]),
    (16, [true, true, false, true]),
    (16, [true, false, false, true]),
];

/// `root` is the note of the bass, in half tones from A.
fn track(bpm: f64, root: i32, parts: &[Part], size: f64) -> Pcm {
    const LEAD: f64 = 0.35;
    let beat = 60.0 / bpm;
    let plays: Vec<[bool; 4]> = parts
        .iter()
        .flat_map(|(bars, on)| std::iter::repeat_n(*on, *bars))
        .collect();
    let seconds = LEAD + plays.len() as f64 * 4.0 * beat;
    let note = |half: i32| 55.0 * 2f64.powf(f64::from(root + half) / 12.0);
    let mut noise = 7u32;
    let samples = (0..(seconds * f64::from(RATE)) as usize).map(|index| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let time = index as f64 / f64::from(RATE) - LEAD;
        if time < 0.0 {
            return 0.0;
        }
        let (count, into) = ((time / beat) as usize, time % beat);
        let [kick, bass, chords, hats] = plays.get(count / 4).copied().unwrap_or_default();
        let on = |on: bool| f64::from(u8::from(on));
        let hiss = noise as f64 / f64::from(u32::MAX) * 2.0 - 1.0;
        let off = (into - beat * 0.5).max(0.0);
        // Down on A, up on the third bar of four.
        let step = [0, 0, 3, -2][count / 4 % 4];
        let sound = on(kick)
            * ((TAU * 52.0 * into).sin() * 0.55 * (-into * 13.0).exp()
                + (TAU * 1_900.0 * into).cos() * 0.25 * (-into * 120.0).exp())
            + on(bass) * (TAU * note(step) * time).sin() * 0.18 * (off * 40.0).min(1.0)
            + on(chords)
                * [0, 7, 12, 15]
                    .map(|half| (TAU * note(step + half + 24) * time).sin() * 0.035)
                    .iter()
                    .sum::<f64>()
            + on(hats && into >= beat * 0.5) * hiss * 0.16 * (-off * 35.0).exp();
        (sound * size) as f32
    });
    Pcm::new(RATE, 1, samples.collect())
}

fn study(song: &Pcm) -> Shape {
    let mut small = Small::new(song.rate, song.channels);
    small.push(&song.samples);
    shape(&small)
}

/// Two songs that go well together, made and studied once.
fn songs() -> &'static [(Pcm, Shape); 2] {
    static SONGS: OnceLock<[(Pcm, Shape); 2]> = OnceLock::new();
    SONGS.get_or_init(|| {
        [
            track(126.0, 0, &EXTENDED, 0.8),
            track(128.0, 0, &EXTENDED, 0.8),
        ]
        .map(|pcm| {
            let shape = study(&pcm);
            (pcm, shape)
        })
    })
}

fn request<'a>(current: &'a Shape, next: &'a Shape, drive: Drive) -> Request<'a> {
    Request {
        current,
        next,
        current_words: None,
        next_words: None,
        earliest: 20.0,
        untouched: false,
        length: Length::Club(Club {
            drive,
            ..Default::default()
        }),
        last: None,
    }
}

/// Bars from the first of the song, as it was written.
fn bar(time: f64, bpm: f64) -> f64 {
    (time - 0.35) / (240.0 / bpm)
}

fn near(value: f64, every: f64) -> bool {
    let turns = value / every;
    (turns - turns.round()).abs() * every < 0.06
}

fn made(current: &Pcm, next: &Pcm, mix: &Mix, score: &Score) -> Rendered {
    let piece = |pcm| Piece { pcm, from: 0.0 };
    render(piece(current), piece(next), mix, score)
}

fn db(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32;
    10.0 * power.max(1e-12).log10()
}

#[test]
fn a_mix_changes_hands_where_both_songs_begin_a_phrase() {
    let [(_, old), (_, new)] = songs();
    for drive in [Drive::Smooth, Drive::Balanced, Drive::Energetic] {
        let (mix, score) = plan(&request(old, new, drive)).expect("a mix");
        let why = score.why.expect("a club mix");
        eprintln!("{drive:?}: {why}");
        assert_eq!(mix.style, Style::Swap);
        let swap = [
            bar(mix.leaving.at(mix.swap), 126.0),
            bar(mix.path.at(mix.swap), 128.0),
        ];
        assert!(swap.iter().all(|bar| near(*bar, 8.0)), "{drive:?} {swap:?}");
        assert!([4, 8, 16, 32, 64].contains(&why.bars));
        assert!(!why.others.is_empty() && why.others.iter().all(|other| other.worth <= why.worth));
        assert!((why.passes - mix.swap).abs() < 1e-9 && why.leaves == mix.leaves);
        assert!((0.3..=1.0).contains(&why.trust));
        // None of the drop of the current song is thrown away.
        assert!(bar(mix.leaving.at(mix.swap), 126.0) > 111.0, "{swap:?}");
    }
}

#[test]
fn the_length_follows_the_songs_and_the_wish() {
    let [(_, old), (_, new)] = songs();
    let bars = |old: &Shape, new: &Shape, drive| {
        let (_, score) = plan(&request(old, new, drive)).expect("a mix");
        score.why.map(|why| why.bars)
    };
    let [smooth, balanced, energetic] =
        [Drive::Smooth, Drive::Balanced, Drive::Energetic].map(|drive| bars(old, new, drive));
    assert!(smooth >= balanced && balanced >= energetic);
    assert!(balanced >= Some(16), "{balanced:?}");
    // A short edit has no room for as much.
    let short = [
        (4, [true, false, false, true]),
        (32, [true, true, true, true]),
        (8, [false, false, true, false]),
        (24, [true, true, true, true]),
        (4, [true, false, false, true]),
    ];
    let (first, second) = (
        study(&track(126.0, 0, &short, 0.8)),
        study(&track(128.0, 0, &short, 0.8)),
    );
    let edits = bars(&first, &second, Drive::Balanced);
    assert!(edits <= balanced, "{edits:?} {balanced:?}");
}

#[test]
fn one_length_can_be_asked_for_to_compare() {
    let [(_, old), (_, new)] = songs();
    for bars in [8, 16, 32] {
        let mut request = request(old, new, Drive::Balanced);
        request.length = Length::Club(Club {
            only: Some(bars),
            ..Default::default()
        });
        let (mix, _) = plan(&request).expect("a mix");
        assert_eq!(mix.bars, u32::from(bars));
    }
}

#[test]
fn what_cannot_be_done_well_is_not_done() {
    let [(_, old), (_, new)] = songs();
    // A tempo too far.
    let far = study(&track(100.0, 0, &EXTENDED, 0.8));
    let (_, score) = plan(&request(old, &far, Drive::Energetic)).expect("some mix");
    assert_eq!(score.why, None);
    // Words from the beginning to the end of both.
    let words: Vec<(f64, f64)> = (0..70)
        .map(|line| (f64::from(line) * 4.0, f64::from(line) * 4.0 + 3.8))
        .collect();
    let mut sung = request(old, new, Drive::Balanced);
    sung.current_words = Some(&words);
    sung.next_words = Some(&words);
    let (mix, score) = plan(&sung).expect("some mix");
    assert_eq!(score.why, None, "{mix:?}");
    // Words only where nothing is mixed leave it alone.
    let middle = [(70.0, 110.0)];
    sung.current_words = Some(&middle);
    sung.next_words = Some(&middle);
    let (_, score) = plan(&sung).expect("a mix");
    assert_eq!(score.why.expect("a club mix").marks.voices, 1.0);
}

#[test]
fn half_the_tempo_is_no_obstacle() {
    let [(_, old), _] = songs();
    let mut slow = study(&track(128.0, 0, &EXTENDED, 0.8));
    // The same song, counted at half its tempo.
    for grid in [&mut slow.head, &mut slow.tail] {
        let grid = grid.as_mut().expect("a beat");
        grid.pulse.beat *= 2.0;
        grid.bars = grid.bars.iter().step_by(2).copied().collect();
    }
    let (mix, score) = plan(&request(old, &slow, Drive::Balanced)).expect("a mix");
    assert!((mix.path.speed - 126.0 / 128.0).abs() < 0.002, "{mix:?}");
    assert!(score.why.is_some());
}

#[test]
fn keys_that_fight_get_a_worse_mark() {
    let [(_, old), (_, new)] = songs();
    let clash = study(&track(128.0, 6, &EXTENDED, 0.8));
    let harmony = |next: &Shape| {
        let mut request = request(old, next, Drive::Balanced);
        // Early enough for the chords of the current one to be in it.
        request.earliest = 20.0;
        let why = plan(&request).expect("a mix").1.why;
        why.map(|why| (why.marks.harmony, why.shift))
    };
    let (good, bad) = (harmony(new), harmony(&clash));
    eprintln!("harmony {good:?}, a tritone away {bad:?}");
    let (good, shift) = good.expect("a club mix");
    assert_eq!(shift, 0, "nothing to gain from moving the key");
    assert!(bad.is_none_or(|(mark, _)| mark <= good));
}

#[test]
fn the_groove_never_stops_nor_jumps() {
    let [(first, old), (second, new)] = songs();
    for drive in [Drive::Smooth, Drive::Balanced, Drive::Energetic] {
        let (mix, score) = plan(&request(old, new, drive)).expect("a mix");
        let made = made(first, second, &mix, &score);
        let peak = made
            .samples
            .iter()
            .fold(0.0f32, |peak, x| peak.max(x.abs()));
        assert!(peak <= 0.981, "{peak}");
        // Four beats at a time, against the drums alone of either song.
        let beats = (4.0 * 60.0 / 127.0 * f64::from(RATE)) as usize;
        let end = (mix.length * f64::from(RATE)) as usize;
        let levels: Vec<f32> = made.samples[..end].chunks_exact(beats).map(db).collect();
        let (low, high) = levels.iter().fold((f32::MAX, f32::MIN), |all, x| {
            (all.0.min(*x), all.1.max(*x))
        });
        let jump = levels
            .windows(2)
            .map(|two| (two[1] - two[0]).abs())
            .fold(0.0, f32::max);
        eprintln!(
            "{drive:?}: {} bars, {low:.1} to {high:.1} dB, at most {jump:.1} in a bar",
            mix.bars
        );
        assert!(high - low < 6.0 && jump < 3.5, "{levels:?}");
    }
}

#[test]
fn a_quieter_song_comes_in_as_loud() {
    let [(first, old), _] = songs();
    let second = track(128.0, 0, &EXTENDED, 0.4);
    let new = study(&second);
    let (mix, score) = plan(&request(old, &new, Drive::Balanced)).expect("a mix");
    assert!((score.louder + 6.0).abs() < 0.6, "{}", score.louder);
    let made = made(first, &second, &mix, &score);
    // At the swap neither the full 6 dB are missing nor is there a step.
    let at = |time: f64| {
        let from = (time * f64::from(RATE)) as usize;
        db(&made.samples[from..from + 80_000])
    };
    let step = at(mix.swap - 2.0) - at(mix.swap + 0.1);
    assert!(step.abs() < 4.0, "{step} dB");
}
