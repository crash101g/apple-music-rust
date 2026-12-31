# AutoMix

How AutoMix chooses and makes the passage between two songs, what was weak in it, and how to
compare two mixes by ear.

## The path of a mix

1. Some seconds into a song, `transition.rs` (`am-ui`) has both songs read in the background, in
   their smallest copy, and `am-analysis` measures them: beat, bars, bass, voices, notes, loudness.
   The last 40 songs are remembered.
2. `am-automix::plan` chooses the mix. It takes some milliseconds, away from the audio thread.
3. About 45 seconds before it begins, `am-audio::blend` reads the two parts again in full quality
   and renders the mix. The engine only passes from the song to the finished sound.
4. A change of the queue, of the settings or of the place in the song drops the plan. If a mix
   fails there is a second attempt, then a short fade.

Outside a mix nothing is touched. During one the sound is processed, so it is never bit-perfect;
with **Bit-perfect** on there are no mixes at all.

## Audit

What was found before the EDM profile was added.

| Part | State | Finding |
|---|---|---|
| Beat and tempo | works | Exact to 0.05 BPM on test songs, half and double tempo are handled |
| Beats during the mix | **was inaccurate** | Hits of the two songs up to 19 ms apart, now 8 ms at most |
| Downbeat | **was weak** | With a kick on every beat and one chord it was a guess. It now also follows where instruments come in |
| Phrases | partial | Only a likelihood every 8 bars. 16 and 32 bars, breaks, builds and drops are new |
| Length | rigid | Three lengths in seconds. The EDM profile chooses 4 to 64 bars |
| Voices | partial | Good with the times of the lyrics. Without them it is a guess from the middle sounds, and is now marked as one |
| Harmony | works | Compares the notes bar by bar. The Camelot code existed but nothing used it |
| Equalizer | partial | Bass and one filter. Middle and high are new |
| Loudness | partial | Plain power. The EDM profile compares it as BS.1770 does |
| Peaks | partial | Only of the samples. What lies between them is now watched too |
| `[automix]` settings | **not functional** | `profile`, `beat_match`, `max_tempo_delta`, `harmonic_only`, `crossfade_secs` and `prefetch_analysis` are read by nothing. Use the keys below |

## The EDM profile

Settings → Playback → Transition Between Songs → **AutoMix**, then Mix Style → **EDM**.
*Classic*, the default, keeps the choices AutoMix always made.

| Key in `[audio]` | Default | Meaning |
|---|---|---|
| `mix_profile` | `classic` | `classic` or `edm` |
| `mix_drive` | `balanced` | `smooth`, `balanced` or `energetic` |
| `[audio.mix_weights]` | see below | how much each mark counts |

Every mix of 4, 8, 16, 32 and 64 bars is tried at every bar of both songs. These are left out,
whatever else is good about them:

- a tempo more than 6, 8 or 10% away (smooth, balanced, energetic);
- a change of hands away from a phrase, when the phrases are clear;
- a bar or more of two voices, when the times of the lyrics are known;
- notes that fight for more than 8 bars;
- a current song that is already fading, or a next one that is not there yet.

The rest get seven marks from 0 to 1: `phrases` 25, `harmony` 20, `voices` 15, `energy` 15,
`tempo` 10, `bass` 10, `loudness` 5. Then something is taken away for an unusual length, for a drop
that nobody would hear, for a line cut in the middle and for stretching. The usual length moves
towards what the songs have room for: the bars without voices at the end of the one and before the
first drop of the other. If the best is worth less than 0.58, the classic mixes are used, and then
a fade.

The weights are a starting point, not a truth. A higher sum does not mean a better sound: compare
by ear before changing them.

**Limits.** With Hi-Res Lossless a mix stays under 65 seconds, so 64 bars are possible only in the
other formats: two minutes at 192 kHz would take too much memory. The genre is not used. Songs in
three, and those without a steady beat, are left to the classic mixes. Voices are not separated.

## Why a mix is as it is

With `AM_LOG=info` each EDM mix writes a report: the IDs of the songs, tempo and key with how sure
they are, where it leaves and enters, bars and seconds, when the bass passes, the seven marks, what
speaks for and against it, how many ideas were refused and why, and the best mix of every other
length. Look at a log before sharing it.

## Listening test

Only with files of your own that the app can read:

```bash
cargo run --release -p am-audio --example automix -- first.flac next.flac out balanced
```

It writes `1.wav` and `2.wav`, one with the EDM profile and one with the classic mix, in an order
nobody knows, with 12 seconds before and after. Add a number of bars to compare the mix with the
best one of that length: `… out balanced 32`.

1. Use ten pairs or more: of the same genre, of different ones, sung and instrumental.
2. Listen to both at the same volume and write from 1 to 5: rhythm, phrases, bass, voices, energy,
   and which one you would keep.
3. Only then open `answers.txt`.
4. Count how many times each was kept. Eight of ten is a sign, six of ten is not.

What the tests measure (`cargo test -p am-automix`), on songs made by the tests themselves: distance between hits,
phrases, half tempo, length, one bass at a time, voices, loudness bar by bar, peaks and continuity.
None of them says that a mix sounds good.
