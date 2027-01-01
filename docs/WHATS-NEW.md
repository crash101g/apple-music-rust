# Bigger controls. Better mixes.

**Four new reasons to press play: dance tracks that flow into each other like a DJ set, a player you can use from across the room, the lyrics in full screen, and a lounge for late nights.**

This is what's new in this fork of [apple-music-rust](https://github.com/cheditx/apple-music-rust), the desktop player for your own Apple Music subscription.

## A player you can see from the couch

<img src="media/player-bar-size.webp" alt="The player bar in its three sizes: Normal, Large and Extra Large" width="100%"/>

Sometimes the computer is on your desk. Sometimes it's plugged into the TV and you're on the other side of the room. Now the controls can keep up.

**Player Bar Size** makes the part you use most bigger, and leaves everything else alone:

- **Three sizes:** Normal, Large (25% bigger) and Extra Large (50% bigger).
- **Everything grows together:** the buttons, song title, cover and progress bar, with a bigger area to click.
- **Sharp at every size:** text and icons are drawn at the size you choose, not stretched.
- **It adapts:** in a smaller window, the main controls stay and the extras step aside.

### In full screen, too

<img src="media/player-full-screen.webp" alt="The immersive player with Extra Large controls" width="100%"/>

Open the immersive player and the controls match the size you picked. The artwork moves up to make room.

**Find it in** Settings → Appearance → **Player Bar Size**.

## Sing along, in full screen

<img src="media/player-lyrics.webp" alt="The immersive player with the lyrics in the middle, the line being sung lit up" width="100%"/>

The Lyrics button of the immersive player gives you two ways to follow a song:

- **Full Lyrics:** all the lines, scrolling with the song. The line being sung lights up, word by word when the song has the timing. Click a line to go there.
- **Lyrics in the Middle:** only the few words being sung, large, with the covers when nobody sings.

<img src="media/player-lyrics-words.webp" alt="The immersive player with the few words being sung, large in the middle" width="100%"/>

Choose **Hide Lyrics** for none. The app remembers what you choose.

**Find it in** the immersive player: the speech bubble above the bar. Songs without lyrics show the button in grey, and lyrics without timing are scrolled by hand.

## Lounge Mode, for after hours

<img src="media/player-lounge.webp" alt="Lounge Mode: gold, pink and violet lights out of focus over a dark room, with the playback controls" width="100%"/>

Put it on the big screen and let it glow. **Lounge Mode** clears everything away but the music.

- **Floating lights:** gold, pink, violet and orange circles drift slowly through a soft haze, with a few sparkles.
- **Only the controls:** the clock, the queue, the covers and the lyrics step aside.
- **One click back:** everything returns as you had it.

**Find it in** the immersive player: the sparkles above the bar.

## Your playlist, mixed like a DJ set

Most players end one song and start another. **AutoMix EDM** looks for the moment when two dance tracks fit, and blends them there.

- **On the phrase:** blends of 4 to 64 bars, following the way dance music is built.
- **One bassline at a time:** highs first, then mids, then the bass changes hands.
- **Your kind of energy:** Smooth, Balanced or Energetic.
- **It knows when not to mix:** if two songs don't fit, it falls back to a simpler mix or a fade.

**Find it in** Settings → Playback: set Transition Between Songs to **AutoMix**, and Mix Style to **EDM**. [Read the full story](AUTOMIX-EDM.md).

## An equalizer for the club

Two new equalizer presets for house, trance and festival EDM:

- **EDM - Main Room:** tuned the way engineers set up large sound systems, flat with a step up in the deep bass.
- **EDM - Vegas Club:** brighter, with punchy kicks, less mud in the middle and crisp highs.

**Find them in** Settings → Audio Effects: turn **Equalizer** on and choose one under **Preset**, with **Bit-perfect** off.

## Get it

This is an early preview that you build yourself. You need your own active Apple Music subscription. On Linux:

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
bash scripts/install-linux.sh
```

The steps for [Windows, macOS and updates](../README.md#build-it-with-everything-above) are in the README. Update only that way: the update the app offers is the original, without these features.

All are off until you choose them. If you stay with Classic AutoMix, its mixes keep their style and get tighter drums.

## Good to know

- The pictures show the real interface with a made-up song and artist.
- AutoMix EDM works best on dance music with a steady beat and similar tempos, with **Bit-perfect** off.
- All of them are available in all 11 languages of the app.
- The original app is by cheditx and its contributors. These features live in this fork and are not part of the original project yet.
- This is an unofficial project, not made, endorsed or supported by Apple.
