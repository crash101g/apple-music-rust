<div align="center">

<img src="crates/am-ui/assets/app-icon.png" width="128" alt="The app icon"/>

# apple-music-rust

### *Apple Music on your PC, the way it feels on an iPhone.*

A native desktop player for **your own Apple Music subscription**, written in **Rust**:<br/>
**lossless up to 24-bit / 192 kHz on Windows, Linux and macOS**, animated lyrics, liquid glass that takes the colours<br/>
of the song, a studio equalizer, DJ-style transitions and sped up / slowed + reverb, live.

[![CI](https://github.com/cheditx/apple-music-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/cheditx/apple-music-rust/actions/workflows/ci.yml)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Linux](https://img.shields.io/badge/Linux-Wayland%20%7C%20X11-FCC624)
![Lossless up to 24-bit 192 kHz](https://img.shields.io/badge/Lossless-24--bit%20%2F%20192%20kHz-1DB9A0)
![Rust 1.90+](https://img.shields.io/badge/Rust-1.90%2B-B7410E?logo=rust)
![12 languages](https://img.shields.io/badge/Languages-12-8A2BE2)
![Status: alpha](https://img.shields.io/badge/Status-alpha-orange)

[AutoMix EDM](#new-in-this-fork-automix-edm) · [Lossless](#lossless-on-windows-linux-and-macos) · [Bit-perfect](#bit-perfect-output) · [See it](#see-it) · [Always in sync](#always-in-sync-with-apples-apps) · [Why](#why-this-exists) · [Is it safe?](#is-it-safe) · [Build this fork](#build-it-with-everything-above) · [Install it](#install-it)

<img src="docs/media/19-colors.webp" alt="The whole window changes colour with each song" width="100%"/>

<sub>Real recordings of the app with a real Apple Music account. The profile, the sample playlist and the lyrics shown are made up.</sub>

</div>

> [!IMPORTANT]
> This is an **unofficial** project, not made, endorsed or supported by Apple. You need your own active
> Apple Music subscription.

## New in this fork: AutoMix EDM

**[See what is new](docs/WHATS-NEW.md)**: dance music mixed like a DJ set, a player you can make
bigger, the lyrics in full screen, a lounge for late nights, an app for Google TV, and AirPlay from the TV.

**[Your playlist, mixed like a DJ set](docs/AUTOMIX-EDM.md).** This is a fork of
[cheditx/apple-music-rust](https://github.com/cheditx/apple-music-rust) with a second way of AutoMix, made for dance
music. It is an early preview, and is not part of the original project yet.

| | Original AutoMix (**Classic**) | **EDM**, new here |
|---|---|---|
| **Length** | About 10, 20 or 30 seconds | 4, 8, 16, 32 or 64 bars, from the room the two songs leave |
| **Where it mixes** | Likely phrase starts, every 8 bars | Phrases of 8, 16 and 32 bars, breaks and drops |
| **Equalizer** | Bass and one filter | Bass, middle and high, each on its own |
| **How it chooses** | The same way for any music | Leaves out what would clash, then scores phrases, harmony, voices, energy, tempo, bass and loudness |
| **Choices** | Length | Smooth, Balanced or Energetic |
| **When nothing fits** | A fade | A Classic mix, then a fade |

**Better in both**

- The drums of the two songs stay closer together: 8 ms apart at worst instead of 19, on songs made for the test.
- The first beat of a bar is also found from where instruments come in.
- Peaks between the samples are watched too, to keep a mix from clipping.

**Added**

- **Mix Style** and **Intensity** in Settings → Playback, in all 12 languages. Classic stays the default.
- A report in the log for each EDM mix: its scores, its reasons and the alternatives.
- A [blind listening test](docs/AUTOMIX.md#listening-test) with two files of yours.
- [How it works, its settings and its limits](docs/AUTOMIX.md).

### A bigger player

<img src="docs/media/player-bar-size.webp" alt="The player bar in its three sizes: Normal, Large and Extra Large" width="100%"/>

**Player Bar Size**, in Settings → Appearance, makes the playback controls 25% or 50% larger and leaves the rest of the
app as it is. The immersive player follows it too, also in full screen.

### Lyrics in full screen

<img src="docs/media/player-lyrics.webp" alt="The immersive player with the lyrics in the middle" width="100%"/>

The Lyrics button of the immersive player offers **Full Lyrics**, that follow the song and take you to the line you
click, or **Lyrics in the Middle**, the few words being sung.

### A 12-hour clock

The clock of the immersive player shows 3:45 instead of 15:45. To go back, turn on **24-Hour Clock** in **Customize the Player**.

### Lounge Mode

<img src="docs/media/player-lounge.webp" alt="Lounge Mode: lights out of focus over a dark room, with the playback controls" width="100%"/>

The sparkles in the immersive player leave only floating lights and the controls. The same button brings the rest back.
The lyrics can stay: choose **Full Lyrics** or **Lyrics in the Middle** with the Lyrics button, or **Hide Lyrics** for
the lights alone.

### On Google TV and Android TV

<img src="docs/media/player-tv.webp" alt="The full-screen player of the TV app, with a mark where the next mix begins" width="100%"/>

The whole app, with the remote: AutoMix EDM, the equalizer, the lyrics and Lounge Mode are in it. Hold **Back** for a
mouse pointer, click the progress line to skip through a song, and see the mark where the next mix begins. **Exit**
closes the app for good. Used on an onn 4K Pro. Fire TV and phones have not been tried yet.

### AirPlay, from the TV too

<img src="docs/media/player-tv-airplay.webp" alt="The list of AirPlay speakers on the TV, with the volume of the speaker" width="100%"/>

The original app plays to AirPlay speakers from a computer. Here the TV app does too, and both can use classic AirPlay,
for speakers that refuse AirPlay 2. A speaker starts at 25% of its volume, and if it fails the music comes back to your
device.

It has been played on [Shairport Sync](https://github.com/mikebrady/shairport-sync), from the TV. Receivers that only
take sound protected by Apple, such as UxPlay, are marked **Not supported**. Those that ask for a code or a password
don't work yet.

### Everything in version 0.3.2

This fork has what the [original project added up to 0.3.2](https://github.com/cheditx/apple-music-rust/releases/tag/v0.3.2):
AirPlay from computers, the Listening Calendar, a new Mini Player, the choice of the graphics card, and Arabic.

### An equalizer for the club

Two new presets for house, trance and festival EDM. They leave the preamp where you have it.

- **EDM - Main Room** follows how engineers tune large sound systems: flat, with
  [a step up in the deep bass](https://www.prosoundweb.com/tuning-optimizing-large-scale-concert-sound-systems/3/).
- **EDM - Vegas Club** is brighter: deep bass and punchy kicks, less mud in the middle and crisp highs.

| Hz | 32 | 64 | 125 | 250 | 500 | 1k | 2k | 4k | 8k | 16k |
|---|---|---|---|---|---|---|---|---|---|---|
| **Main Room**, dB | +6 | +6 | +2 | 0 | 0 | 0 | −1 | 0 | 0 | 0 |
| **Vegas Club**, dB | +5 | +6 | +3 | −1 | −2 | 0 | +2 | +3 | +4 | +3 |

With so much bass, **Make room for peaks** keeps the kicks of loud songs whole.

### Build it with everything above

There is no file to download for this fork yet: you build it on your computer. You need an active Apple Music
subscription and `git`. The first build takes several minutes.

**Linux**: Ubuntu, Debian, Linux Mint, Pop!_OS, Fedora, Arch, Manjaro and openSUSE

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
bash scripts/install-linux.sh
```

The script installs what is missing, Rust too, builds the app and adds **Apple Music Rust** to your apps, with its icon.
It asks for your password only to install the packages.

**Windows 10 and 11**: first install [Rust](https://rustup.rs) and, from Visual Studio, *Desktop development with C++*

```powershell
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
cargo build --release -p am-app
.\target\release\apple-music-rust.exe
```

**macOS 11 or newer**, with an Apple or an Intel processor: first run `xcode-select --install`, then install
[Rust](https://rustup.rs)

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
cargo build --release -p am-app
bash scripts/package-macos.sh target/release/apple-music-rust mac
open dist/apple-music-rust-mac.zip
```

Move **Apple Music Rust** from the opened zip to Applications. It builds and opens on both kinds of Mac in an automatic
test, and the original app is [known to play on a Mac](https://github.com/cheditx/apple-music-rust/issues/11), but nobody has
reported playing music with this fork on one yet.

**Google TV and Android TV**: built on a Linux computer with the Android SDK (platform 35 and build-tools 35.0.0), the
NDK, a JDK and [Rust](https://rustup.rs). `ANDROID_HOME` and `ANDROID_NDK_HOME` say where the first two are

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
rustup target add aarch64-linux-android armv7-linux-androideabi
bash scripts/package-android.sh
adb connect TV_ADDRESS:PORT
adb install -r dist/apple-music-rust-android.apk
```

Turn on wireless debugging in the developer options of the TV first: it shows the address and the port. The package is
signed with a test key unless `ANDROID_KEYSTORE` names one of yours. Keep the same key, or the next version won't
install over this one.

**To update**, close the app. In the `apple-music-rust` folder run `git pull`, then the commands above from the third
line on. The app looks for new versions in this fork, which has not published one yet.

### Where to find each one

| Feature | Where it is |
|---|---|
| **AutoMix EDM** | Settings → Playback: set **Transition Between Songs** to **AutoMix** and **Mix Style** to **EDM**. **Bit-perfect**, in Settings → Audio Quality, has to be off |
| **Smooth, Balanced or Energetic** | Settings → Playback → **Intensity**, once the style is EDM |
| **EDM - Main Room** and **EDM - Vegas Club** | Settings → Audio Effects: turn **Equalizer** on and choose one under **Preset**, with **Bit-perfect** off |
| **A bigger player** | Settings → Appearance → **Player Bar Size** |
| **Full Lyrics, or Lyrics in the Middle** | Click the cover in the player bar, then the speech bubble above the controls |
| **Lounge Mode** | In the same place, the sparkles |
| **AirPlay** | The AirPlay button in the player bar, and in the full-screen player of the TV |
| **A mouse pointer on the TV** | Hold **Back** on the remote |

## Lossless, on Windows, Linux and macOS

<img src="docs/media/24-lossless.webp" alt="Choosing Lossless and Hi-Res in the settings, then the badge that shows ALAC, 24 bit, 96 kHz" width="100%"/>

**Every detail of the recording, on Linux too.** Apple has no Apple Music app for Linux, and
[its page about lossless](https://support.apple.com/en-us/118295) doesn't list it. Here lossless has the same place
on every system: pick it once and every song that has it plays that way.

| Format | What you hear |
|---|---|
| **Normal** | AAC at 256 kbps, light on your connection |
| **Lossless** | ALAC up to 24-bit / 48 kHz, like a CD or better |
| **Hi-Res Lossless** | ALAC up to 24-bit / 192 kHz, the best Apple Music has |

- **No guessing.** Click the badge in the player bar and read the codec, bits and frequency really playing, not the ones promised.
- **Never a silent song.** If a song doesn't exist in the format you chose, the best one available plays, and the badge says so.
- **Your DAC gets its due.** Above 48 kHz you need headphones or a DAC that support it.
- **On a Mac** it is the same code, but 192 kHz has only been tried on a virtual sound device there, where the test sometimes fails.

### Bit-perfect output

With **Bit-perfect** on, the app takes the sound card for itself, sets it to the rate of each song and hands it the
decoded samples unchanged, with no system mixer in between. It works on Windows (WASAPI exclusive mode), Linux
(the ALSA `hw:` device) and macOS (hog mode).

**How to turn it on**

1. Open **Settings** and go to **Audio Output**.
2. Choose your DAC or sound card, or leave **System Default**.
3. Switch **Bit-perfect** on.
4. Keep the volume of the app at **100%** and set the loudness on your DAC or amplifier. Start with it low.
5. For the original samples, choose **Lossless** or **Hi-Res Lossless** as the song format.

While a song plays, the line under the switch says **Intact** or **Not intact**, and why.

**While it is on**

- The equalizer, effects, even volume and transitions are skipped.
- Other apps are silent while music plays. The device is given back when you pause.
- On macOS, Bluetooth headphones and speakers are not taken: Bluetooth compresses the sound anyway, so the song plays
  through the system mixer.
- If the device can't be taken, the song plays through the system mixer and the app tells you why. On Windows, check
  that the device's properties, under *Advanced*, allow applications to take exclusive control.

It has been checked sample by sample on virtual devices on all three systems, at 44.1, 96 and 192 kHz in 16 and
24 bit, but not yet on a physical sound card. On macOS, songs with 32-bit samples are not exact.

### Dolby Atmos, on headphones

Pick **Dolby** as the song format and songs with a Dolby Atmos mix play in the version Apple prepares for headphones:
the sound opens up around you, on any pair, with no extra app to install. Songs without that mix play in the best quality available.

It is a two-channel mix made for headphones, so it doesn't send separate sound to the speakers of a home theatre.
Your own surround files, up to 7.1, are folded down properly on stereo speakers and headphones, voices included.

## Why this exists

Apple Music is beautiful on an iPhone. On Windows, frankly, it isn't, and on Linux there is no app at all.
This is what living with Apple's Windows app has been like for us:

- **It's ugly.** It looks like an afterthought next to the iPhone app.
- **It's buggy.** More than once it signed us out and wouldn't let us back in until we uninstalled and reinstalled it.
- **It's heavy.** It takes more memory than a music player should, even when nothing is playing.

So we made our own: **the care of the iPhone app on the computer**, plus the things listeners do today that
Apple's app doesn't offer.

**Memory and processor, side by side**

| Memory in use | apple-music-rust | Apple Music for Windows |
|---|:---:|:---:|
| Open on Home, nothing playing | **136 MB** | 214 MB |
| Playing, normal quality | **136 MB** | 257 MB |
| Playing, lossless | **213 MB** | 382 MB |
| Playing, lossless, minimized | **179 MB** | 418 MB |

- **It streams, it doesn't stockpile.** Our player fetches a song piece by piece as it plays and keeps only a few
  pieces in memory. In normal quality, Apple's app downloaded the whole song at once and left two copies of it on the disk.
- **It's light in the background.** Minimized, it stops drawing and used 0.26% of the processor, against 0.35% for
  Apple's app. With the window open it's the other way round, 1.3% against 0.2%: that's the price of everything that moves.

<sub>Measured on 29 December 2026 on one PC (Windows 11, Ryzen 7 9850X3D, RTX 4070), with the same song playing in both apps. Memory is what Task Manager shows, adding up all the processes of each app; the processor figure is a share of the whole CPU. These are single, short runs (the minimized one lasted about 15 seconds) with Apple Music 1.1795.15106, so your numbers will vary.</sub>

### How it was made

By **reverse engineering Apple's native Windows app**: we studied how it signs in, syncs the library and talks to
Apple's services, then wrote our own client in Rust. A few parts build on the work of other open-source projects,
credited in [LICENSE-THIRD-PARTY.md](LICENSE-THIRD-PARTY.md).

| It looks alive | It sounds the way you want | It stays yours |
|---|---|---|
| Covers move, lyrics are sung word by word, and the glass takes the colours of what is playing. | Free-form equalizer, transitions like a DJ's, speed and reverb while the song plays. | Native Rust, no browser running the interface, no tracking of ours, and every line can be read. |

<sub>AI provided a tremendous amount of help in the creation of this splendid program.</sub>

## See it

From the first start to the last page, in order.

### First start

<table>
<tr>
<td width="55%"><img src="docs/media/01-welcome.webp" alt="Hello screen, language, light or dark, sign in"/></td>
<td><b>Hello.</b><br/>Swipe up, pick one of 12 languages, light or dark, and sign in with your Apple Account. Two-factor codes are supported.</td>
</tr>
</table>

### Find music

<img src="docs/media/02-home.webp" alt="Home of a real account, with moving covers" width="100%"/>

**Home.** The same as in Apple's apps: your picks, your mixes and what you played last, with covers that move.

<table>
<tr>
<td width="50%"><img src="docs/media/03-browse-radio.webp" alt="New and Radio pages"/><br/><b>New and Radio.</b> New releases, charts, music videos, live channels and stations.</td>
<td width="50%"><img src="docs/media/04-search.webp" alt="Search"/><br/><b>Search.</b> Songs, artists, albums and playlists, with filters and recent searches. Play a result and music with the same feel follows it.</td>
</tr>
<tr>
<td><img src="docs/media/08-artist.webp" alt="Artist page"/><br/><b>Artists.</b> Moving portrait, latest release, top songs and albums.</td>
<td><img src="docs/media/05-album.webp" alt="Album page and its menu"/><br/><b>Albums.</b> The page melts into the cover. Every option is behind the three dots.</td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/media/06-playlist.webp" alt="A song dragged inside a playlist" width="70%"/><br/><b>Playlists.</b> Search, sort, and drag songs into place.</td>
</tr>
</table>

### Your library

<table>
<tr>
<td width="50%"><img src="docs/media/09-library.webp" alt="Library pages"/><br/><b>Library.</b> Albums, songs, recently added, favourites and history.</td>
<td width="50%"><img src="docs/media/07-new-playlist.webp" alt="Creating a playlist"/><br/><b>New playlist.</b> Name, songs and a cover, even one pasted from the clipboard. On all your devices or only on this PC.</td>
</tr>
<tr>
<td><img src="docs/media/10-song-options.webp" alt="Song menu and properties"/><br/><b>Every song, your way.</b> Fix its title, cover and lyrics; give it a volume, an equalizer, a start and an end of its own.</td>
<td><img src="docs/media/20-your-files.webp" alt="Adding a file from the computer"/><br/><b>Your files.</b> Drop in an MP3, M4A, FLAC, WAV, AIFF, OGG or Opus. Keep it on this PC or send it to your Apple Music library.</td>
</tr>
</table>

### The player

<img src="docs/media/14-lyrics.webp" alt="Animated lyrics page with three songs" width="100%"/>

**Lyrics.** They light up word by word, over the moving cover, when Apple Music has the timing for the song.<br/>
<sub>The songs are real; the words in the clip are ours, because the lyrics belong to their authors.</sub>

<table>
<tr>
<td width="50%"><img src="docs/media/11-mini-player.webp" alt="Player bar"/><br/><b>Player bar.</b> Songs slide in and out. Click the badge to see the format you are really hearing.</td>
<td width="50%"><img src="docs/media/13-immersive.webp" alt="Immersive player"/><br/><b>Immersive player.</b> The cover fills the window, the words arrive as they are sung and the edges glow. It opens from the cover in the player bar.</td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/media/15-queue.webp" alt="Queue and sleep timer" width="70%"/><br/><b>Queue.</b> Drag to reorder, let similar songs go on when it ends, or set a sleep timer. Use the list with a plus to make a playlist from the current song and the songs you queued.</td>
</tr>
</table>

### The sound

<table>
<tr>
<td width="50%"><img src="docs/media/16-effects.webp" alt="Speed and reverb"/><br/><b>Sped up, slowed, reverb.</b> Change them while the song plays, save your own mixes, or keep one for a single song.</td>
<td width="50%"><img src="docs/media/17-equalizer.webp" alt="Equalizer"/><br/><b>Equalizer.</b> Ten bands with the 22 presets of Apple Music and [two for clubs](#an-equalizer-for-the-club), or a professional one with up to 24 free filters. It opens Equalizer APO, AutoEq and Peace profiles.</td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/media/18-automix.webp" alt="AutoMix" width="70%"/><br/><b>AutoMix.</b> Finds the right spot in both songs and blends them: bass swaps, filters, loops, tempo and key. About 10, 20 or 30 seconds, or <a href="#new-in-this-fork-automix-edm">4 to 64 bars for dance music</a>; or a plain fade.<br/><br/><sub><b>Honestly?</b> It isn't great yet, and it doesn't compare to Apple's own AutoMix. But we gave it a try! If you know how to make it better, your help is very welcome: <a href="https://github.com/cheditx/apple-music-rust/pulls">open a pull request</a>.</sub></td>
</tr>
</table>

### Light, too

<img src="docs/media/02-home-light.webp" alt="Home in the light appearance" width="100%"/>

**Light or dark, your choice.** The light appearance takes the colours of the song as well.

<table>
<tr>
<td width="50%"><img src="docs/media/05-album-light.webp" alt="Album page, light"/><br/><b>Albums.</b></td>
<td width="50%"><img src="docs/media/08-artist-light.webp" alt="Artist page, light"/><br/><b>Artists.</b></td>
</tr>
<tr>
<td><img src="docs/media/03-browse-radio-light.webp" alt="New and Radio pages, light"/><br/><b>New and Radio.</b></td>
<td><img src="docs/media/04-search-light.webp" alt="Search, light"/><br/><b>Search.</b></td>
</tr>
<tr>
<td><img src="docs/media/09-library-light.webp" alt="Library pages, light"/><br/><b>Library.</b></td>
<td><img src="docs/media/21-settings-light.webp" alt="Settings, light"/><br/><b>Settings.</b></td>
</tr>
</table>

### Make it yours

**Discord Rich Presence** is optional. Preview the text, artwork, progress and links
in Settings before sharing. Choose what to hide and how long to show a paused song.
[Setup](docs/DEVELOPMENT.md#discord) needs only the Discord desktop app.

<table>
<tr>
<td width="50%"><img src="docs/media/21-settings.webp" alt="Settings and languages"/><br/><b>Settings.</b> Theme, size of the app from 80% to 225%, font and emoji, song format, transitions, sound, output and language, all in one page.</td>
<td width="50%"><img src="docs/media/22-account.webp" alt="Account page"/><br/><b>Account.</b> See your play count, how many different songs you heard and your top five on this PC for this month, this year or all time.</td>
</tr>
<tr>
<td align="center"><img src="docs/media/23-compact.webp" alt="Narrow window" width="60%"/></td>
<td><b>Any size.</b> In a narrow window the app rearranges itself like a phone.<br/><br/><b>Also inside:</b> media keys, the Windows media panel and MPRIS on Linux (`playerctl`, desktop bars, lock screen), buttons on the taskbar preview, Apple Music links that open here, music videos in the app with a choice of quality.</td>
</tr>
</table>

### Last.fm

Last.fm is off by default. Open **Settings → Integrations** and find **Last.fm**.

- If you see **Connect**, choose it and approve access in your browser. The player shows
  your Last.fm account name when sign-in is complete.
- If you see **Set Up**, enter your own API key and shared secret. Choose **Get API Key**
  to [register a new application](https://www.last.fm/api/account/create) if you need one.
  Then choose **Connect** and approve access in your browser.

If an older registration can’t return to the player automatically, enable **Manual Finish**
before connecting. After approval, return to the player and choose **Finish**.

[Last.fm allows existing keys to scrobble without Pro](https://support.last.fm/t/api-update-pro-will-not-be-required-to-use-scrobbling-methods/121188).
The application owner needs Pro to create a key or use **Love** and **Unlove**.

**Love Favourites** is on for new connections. Adding a favourite or listening to one
for two seconds marks it as loved on Last.fm. You can turn this off before connecting.
Removing a favourite keeps the Last.fm love. You can choose **Unlove** in the player.

**Now Playing** and **Scrobble Songs** work independently. To leave one play out of your history,
right-click the song title in the player and choose **Skip This Scrobble** before it counts.
For a longer break, choose **Pause Last.fm** in the same menu or in Settings. This pauses
all Last.fm sharing and keeps pending scrobbles until you resume, even after a restart.
Settings shows how much more listening time a song needs and when Last.fm has accepted it.
Local files stay private unless you enable **Include Local Files**. **Disconnect** removes the
connection and pending scrobbles from this computer. [Setup and privacy details](docs/DEVELOPMENT.md#lastfm)

## Always in sync with Apple's apps

**Remember Library** shows your last saved playlists and songs while Apple Music checks
for changes. It saves song details on this computer. Music for offline listening still
needs to be downloaded separately. Turn it off in Settings to clear the saved details.

<img src="docs/media/25-in-sync.webp" alt="A song is liked and a playlist is pinned from the sidebar" width="100%"/>

**It is the same library, not a copy.** Pin a playlist here and it is pinned on your iPhone. These changes are saved
on your Apple Music account, so Apple's apps show them too:

| Goes to your account | Stays on this PC |
|---|---|
| Pinned playlists and songs, and their order | Speed, reverb and equalizer |
| Favourites | Effects you save, and settings |
| Playlists you create, reorder or give a cover | Anything you mark *Only on This PC* |
| Songs and albums you add, songs you remove | Animated lyrics you write yourself |
| Your own files, if you send them to *All Devices* | |
| Title, cover, stars, volume, start and end of the songs in your library | |

What you play here also shows up in Recently Played. Changes can take a moment to reach the other devices.

## Is it safe?

A fair question for anything that asks for your Apple password. Here is what the app does, and what it can't promise.

**What protects you**

- **Your password goes to nobody but Apple, and never as plain text.** Sign-in uses SRP, a method that proves you know the password without sending it. The app doesn't save it.
- **It checks who it is talking to.** Every connection has its certificate verified, so nobody on the same Wi-Fi can pose as Apple.
- **Two-factor authentication stays on.** Apple still asks for your code.
- **No accounts, servers, ads or analytics of ours.** The app reports plays to Apple Music for Recently Played. Sharing with [Last.fm](#lastfm) starts only if you connect it.
- **You can check.** The source is all here, and automatic tests run on every change for Windows and Linux.

**What you should know**

- **It isn't an official app.** It relies on Apple services that aren't documented for others. They can change and break it, and using it may go against [Apple's terms](https://www.apple.com/legal/internet-services/itunes/). We can't rule out consequences for your account.
- **Your session is stored on your computer**, in your user folder. Windows encrypts it for your user; on Linux and macOS it isn't encrypted, and only your user can read the file. Programs you run could still use it: don't sign in on a shared PC, and never share the app's data folder. Signing out from the Account page removes the session; the identifiers Apple gave to this device stay.
- **Logs can contain your email address.** Look before attaching one to an issue.
- **Only trust this repository.** The official downloads are only in its [Releases](https://github.com/cheditx/apple-music-rust/releases): an `.exe` found elsewhere isn't ours.

## Install it

### Download

> [!NOTE]
> These files are those of the original project, without [what is new in this fork](#new-in-this-fork-automix-edm). To
> have it, [build the app](#build-it-with-everything-above).

Take the file for your system from the [latest release](https://github.com/cheditx/apple-music-rust/releases/latest).

| System | File | How to start it |
|---|---|---|
| **Windows 10 and 11**, with an installer | `windows-x64-setup.exe` | Double-click it. It adds the app to the Start menu and to *Installed apps*, for your user only and without administrator rights. Removing it there leaves your settings and downloads |
| **Windows 10 and 11**, one file | `windows-x64.exe` | Double-click it: there is nothing to install. If it doesn't open from Downloads, copy it to another folder and open the copy |
| **Windows 11 on ARM**, such as Snapdragon laptops | `windows-arm64-setup.exe` or `windows-arm64.exe` | The same |
| **Ubuntu, Debian, Linux Mint, Pop!_OS** | `linux-x64.deb` | `sudo apt install ./apple-music-rust-linux-x64.deb`, then open it from your apps |
| **Fedora** | `linux-x64.rpm` | `sudo dnf install ./apple-music-rust-linux-x64.rpm`, then open it from your apps |
| **Arch Linux**, Manjaro, EndeavourOS | `linux-x64.pkg.tar.zst` | `sudo pacman -U ./apple-music-rust-linux-x64.pkg.tar.zst`, then open it from your apps. From version 0.2.4; [more here](packaging/aur/README.md) |
| **Any Linux (AppImage)** | `linux-x64.AppImage` | `chmod +x apple-music-rust-linux-x64.AppImage && ./apple-music-rust-linux-x64.AppImage` |
| **Any other Linux** | `linux-x64.tar.gz` | `tar -xzf apple-music-rust-linux-x64.tar.gz && ./apple-music-rust` |
| **Linux on ARM** | the same, with `linux-arm64` | The same |
| **Mac** with an Apple processor | `macos-arm64.zip` | Open the zip and move the app to Applications |
| **Mac** with an Intel processor | `macos-x64.zip` | The same |

- **The ARM and Mac files are new and have not been tried on a real computer yet.** If one doesn't work, open an issue. A release may leave out a system that could not be built.
- **You can check where a file comes from.** `SHA256SUMS.txt` has the checksums, and from version 0.3.1 `gh attestation verify <file> --repo cheditx/apple-music-rust` tells whether GitHub built it from this repository.
- **The programs aren't signed.** Windows may show a warning the first time. On a Mac, after the first attempt, allow the app in System Settings, Privacy & Security.
- **The font.** If San Francisco isn't on your computer, the app takes it from Apple's site the first time it starts, about 14 MB, and shows the system font until then. It isn't included in the downloads because Apple doesn't let others hand it out, and [its licence](https://developer.apple.com/fonts/) is Apple's own. Settings also has other fonts, or one from a file of yours.
- **Emoji** are those of your system. If you have Apple's, as an installed font or as `AppleColorEmoji.ttf` among your downloads, the app finds and uses them by itself; Settings can take them from any other file.
- **Linux** needs glibc 2.35 or newer, as in Ubuntu 22.04, Debian 12 and any recent Fedora or Arch, with a Vulkan driver, which desktop systems normally have.
- **AppImage** still uses your system's glibc 2.35+, Vulkan, and xkbcommon; on NixOS, run it with `appimage-run`.

### Build it on Linux

The same commands work on **Fedora**, **Ubuntu**, **Debian**, **Linux Mint**, **Pop!_OS**, **Arch**, **Manjaro** and **openSUSE**. You only need `git`.

```bash
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
bash scripts/install-linux.sh
```

The script finds out which distribution you have, installs what is missing (Rust too), builds the app and adds it to your apps menu. It asks for your password only to install the packages.

| | |
|---|---|
| **Update** | `git pull && bash scripts/install-linux.sh` |
| **Remove** | `bash scripts/install-linux.sh --uninstall` |

<details>
<summary><b>Prefer to do it by hand?</b></summary>

<br/>

Install [Rust](https://rustup.rs) 1.90 or newer and the packages of your distribution, then run `cargo build --release -p am-app`.

**Fedora**

```bash
sudo dnf install gcc git pkgconf-pkg-config alsa-lib-devel libxkbcommon-devel libxkbcommon-x11 \
  wayland-devel libX11-devel libXi-devel libXcursor-devel libXrandr-devel \
  vulkan-loader mesa-vulkan-drivers
```

**Ubuntu, Debian, Linux Mint, Pop!_OS**

```bash
sudo apt install build-essential git pkg-config libasound2-dev libxkbcommon-dev libxkbcommon-x11-0 \
  libwayland-dev libx11-dev libxi-dev libxcursor-dev libxrandr-dev \
  libvulkan1 mesa-vulkan-drivers
```

**Arch, Manjaro**

```bash
sudo pacman -S --needed base-devel git alsa-lib libxkbcommon libxkbcommon-x11 wayland \
  libx11 libxi libxcursor libxrandr vulkan-icd-loader
```

**openSUSE**

```bash
sudo zypper install gcc git pkgconf-pkg-config alsa-devel libxkbcommon-devel libxkbcommon-x11-0 \
  wayland-devel libX11-devel libXi-devel libXcursor-devel libXrandr-devel libvulkan1
```

</details>

### Build it on Windows

You need [Rust](https://rustup.rs) 1.90 or newer and the *Desktop development with C++* tools of Visual Studio.

```powershell
git clone https://github.com/crash101g/apple-music-rust.git
cd apple-music-rust
cargo build --release -p am-app
```

The app is `target\release\apple-music-rust.exe`.

Found a problem that the original app has too? [Open an issue](https://github.com/cheditx/apple-music-rust/issues) there.
What is new in this fork is not theirs to fix.

## Keyboard

| Key | Does | Key | Does |
|---|---|---|---|
| `Space` | Play or pause | `S` | Shuffle |
| `N` / `P` | Next / previous | `R` | Repeat |
| `←` / `→` | Back / forward 5 seconds | `M` | Mute |
| `+` / `-` | Volume | `Ctrl` + `F` | Search |

You can also use **Ctrl + Space** to play or pause, **Ctrl + ←/→** to change songs,
**Ctrl + ↑/↓** to adjust the volume and **Ctrl + Alt + ←/→** to seek by five seconds.
On macOS use Command and Option in place of Ctrl and Alt. **Control + Command + F** or the green button
fills the screen, and the green button with Option only makes the window larger. **Shift + Command + M**
opens and closes the mini player, which stays above the other apps; a double click on it changes its size.

## Community

Questions, ideas, or something that doesn't work? **[Join the Discord server](https://discord.gg/cckAG9cT9R)**.
For bugs, an [issue](https://github.com/cheditx/apple-music-rust/issues) is still the best place: it doesn't get lost.

## License

[MIT or Apache-2.0](LICENSE), at your choice, for this project's own code. Some parts come from other projects with their own terms, including AGPL-3.0, which then apply to the app as a whole: see [LICENSE-THIRD-PARTY.md](LICENSE-THIRD-PARTY.md).

<sub>Apple, Apple Music, iPhone and Dolby Atmos are trademarks of their owners, named here only to say what the app works with.</sub>
