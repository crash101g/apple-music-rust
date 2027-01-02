# Bigger controls. Better mixes.

**Dance tracks that flow into each other like a DJ set. A player you can use from across the room. Lyrics in full screen, a lounge for late nights, and now all of it on your TV.**

This is what's new in this fork of [apple-music-rust](https://github.com/cheditx/apple-music-rust), the player for your own Apple Music subscription.

## New: it's on your TV

<img src="media/player-tv.webp" alt="The full-screen player of the TV app, with a mark where the next mix begins" width="100%"/>

Your music belongs on the biggest screen and the best speakers in the house. The app now runs on **Google TV and Android TV**, built for the remote in your hand.

- **The same app:** AutoMix EDM, the club equalizer, lyrics and Lounge Mode are all there.
- **A mouse in your remote:** hold **Back** and a pointer appears. Point at the progress line and click to skip ahead.
- **See the mix coming:** a mark on the progress line shows where the next song blends in.
- **Exit means exit:** one button closes the app and frees the TV's memory.

It has been used on an onn 4K Pro. Fire TV and phones have not been tried yet.

## New: send it to your speakers

<img src="media/player-tv-airplay.webp" alt="The list of AirPlay speakers on the TV, with the volume of the speaker" width="100%"/>

The original app brought AirPlay to computers. This fork brings it to the TV, and adds classic AirPlay for speakers that refuse the newer kind.

- **Pick a speaker:** the AirPlay button is in the player bar, and in full screen on the TV.
- **No surprises:** a speaker starts at a quarter of its volume, and you change it from the list.
- **The music comes back:** if a speaker fails, the song returns to your device.

**What to know:** it has been played from the TV to Shairport Sync, a free AirPlay receiver for computers. Receivers that only take sound protected by Apple, such as UxPlay, are marked *Not supported*. Those that ask for a code don't work yet.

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
- **Only the controls:** the clock, the queue and the covers step aside.
- **New, sing in the dark:** keep the full lyrics over the lights, show one quiet line, or hide them.
- **One click back:** everything returns as you had it.

<img src="media/player-lounge-lyrics.webp" alt="Lounge Mode with the line being sung in the middle of the lights" width="100%"/>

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

## And everything in version 0.3.2

The [original project's latest version](https://github.com/cheditx/apple-music-rust/releases/tag/v0.3.2) is in here too: the Listening Calendar, a new Mini Player, the choice of the graphics card, Arabic and many fixes.

## Get it

This is an early preview that you build yourself. You need your own active Apple Music subscription. On Linux:

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
bash scripts/install-linux.sh
```

The steps for [Windows, macOS, Google TV and updates](../README.md#build-it-with-everything-above) are in the README.

The mixes, the bigger player, the equalizer and Lounge Mode are off until you choose them. If you stay with Classic AutoMix, its mixes keep their style and get tighter drums.

## Good to know

- The pictures show the real interface with a made-up song and artist.
- AutoMix EDM works best on dance music with a steady beat and similar tempos, with **Bit-perfect** off.
- All of them are available in all 12 languages of the app.
- The original app is by cheditx and its contributors. These features live in this fork and are not part of the original project yet.
- This is an unofficial project, not made, endorsed or supported by Apple.
