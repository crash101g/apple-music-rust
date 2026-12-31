# Your playlist, mixed like a DJ set

**AutoMix EDM is a new way for apple-music-rust to move from one dance track to the next. It lines up the beats, waits for the right phrase, hands over the bass and keeps the energy going.**

Most players end one song and start another. Some fade between them. A DJ does something better: they listen for the moment when two tracks fit, then make them one.

That is what AutoMix EDM sets out to do with the dance music in your own Apple Music subscription, on your own computer.

## What you'll hear

- **Mixes that follow the music.** Blends run 4, 8, 16, 32 or 64 bars, depending on the room the two songs leave for each other.
- **Changes that land on the phrase.** It looks for the 8, 16 and 32-bar blocks dance music is built from, along with its breaks and drops.
- **One bassline at a time.** The highs arrive first, the mids follow, and the bass changes hands at a musical moment.
- **Tighter drums.** The beats of both songs are kept together through the whole blend.
- **Steady energy.** Loudness is matched between songs, so a quieter track doesn't sink the room.

## Three moods

- **Smooth:** long blends with almost no effects. Put it on and forget it.
- **Balanced:** around 16 bars, with a touch of filter.
- **Energetic:** shorter mixes that aim for the drop, with more effects.

Prefer things as they were? **Classic** AutoMix is still there, and still the default.

## It knows when not to mix

AutoMix EDM considers thousands of possible mixes for each pair of songs. It first throws out those with tempos too far apart, clashing notes or voices known to overlap. It scores the rest on phrasing, harmony, vocals, energy, tempo, bass and loudness.

If nothing is good enough, it doesn't force it. You get a Classic mix or a simple fade.

## Built in Rust, runs on your machine

- The analysis and mixing happen on your computer, with no extra cloud service and no machine-learning framework.
- Mixes are prepared ahead of time, away from the audio thread.
- In our test with two generated 96 kHz tracks, choosing a mix took about 2 milliseconds and rendering it took about 2 seconds.
- In our synthetic timing tests, the worst gap between the two songs' drum hits fell from 19 to 8 milliseconds.
- Every EDM mix can explain itself: the log shows its scores, its reasons and the alternatives it passed over.

## Don't take our word for it

A [blind listening test](AUTOMIX.md#listening-test) is included. Give it two of your own audio files and it makes two unlabeled mixes, one Classic and one EDM. Pick your favorite, then open the answers.

## Try it

AutoMix EDM is an early preview for people comfortable building from source. You need your own active Apple Music subscription.

```bash
git clone -b automix-edm https://github.com/crash101g/apple-music-rust
cd apple-music-rust
cargo build --release -p am-app
```

Then open **Settings → Playback**, set **Transition Between Songs** to **AutoMix**, and choose **EDM** as the **Mix Style**. Keep **Bit-perfect** off, because mixing two songs always changes the sound.

Tell us which transitions gave you chills, and which ones missed. That's how it gets better.

[See the code on GitHub](https://github.com/crash101g/apple-music-rust/tree/automix-edm)

## Good to know

- It works best on dance music with a steady beat and similar tempos.
- Vocal detection is most reliable when a song has timed lyrics.
- 64-bar mixes aren't available with Hi-Res Lossless, where mixes stay under 65 seconds.
- Built on [apple-music-rust](https://github.com/cheditx/apple-music-rust) by cheditx and its contributors. This work lives in a fork and is not yet part of the original project.
- This is an unofficial project, not made, endorsed or supported by Apple.
