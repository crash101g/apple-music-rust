//! Mixes two files of yours in both ways of AutoMix, to hear which is better
//! without knowing which is which. See docs/AUTOMIX.md.
//!
//! cargo run --release -p am-audio --example automix -- a.flac b.flac folder
//!     [smooth|balanced|energetic] [bars]
//!
//! With `bars`, the two are the mix of the EDM profile and its best one of so
//! many bars.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use am_audio::source::FileTrackSource;
use am_audio::{
    blend, plan, study, BlendRequest, Club, MixDrive, MixLength, MixRequest, Shape, TrackSource,
};
use anyhow::{bail, Context, Result};

/// Seconds of the first song before the mix, and of the next one after it.
const AROUND: f64 = 12.0;

fn open(path: &Path) -> Result<Box<dyn TrackSource>> {
    let opened = FileTrackSource::open(path);
    Ok(Box::new(
        opened.with_context(|| path.display().to_string())?,
    ))
}

struct Songs {
    paths: [PathBuf; 2],
    shapes: [Arc<Shape>; 2],
}

impl Songs {
    /// Makes a mix and writes it with what is around it. Tells what it is.
    fn write(&self, length: MixLength, to: &Path) -> Result<String> {
        let started = Instant::now();
        let (mix, score) = plan(&MixRequest {
            current: &self.shapes[0],
            next: &self.shapes[1],
            current_words: None,
            next_words: None,
            earliest: 10.0,
            untouched: false,
            length,
            last: None,
        })
        .context("no room for a mix")?;
        let planned = started.elapsed();
        let why = score.why.as_ref().map(ToString::to_string);
        let made = blend(BlendRequest {
            current: open(&self.paths[0])?,
            next: open(&self.paths[1])?,
            shapes: self.shapes.clone(),
            mix,
            score,
        })?
        .context("the next song is too short")?;
        let rendered = started.elapsed() - planned;
        let mix = made.write_wav(to, mix.length + AROUND)?;
        self.put_before(mix.leaves, to)?;
        Ok(format!(
            "{}\n  planned in {planned:.1?}, made in {rendered:.1?}",
            why.unwrap_or_else(|| format!(
                "{:?} of {} bars, {:.1} s, leaves at {:.1} s",
                mix.style, mix.bars, mix.length, mix.leaves
            ))
        ))
    }

    /// Adds the end of what is heard before the mix, if it has the same rate.
    fn put_before(&self, leaves: f64, to: &Path) -> Result<()> {
        let mut reader = hound::WavReader::open(to)?;
        let spec = reader.spec();
        let mixed = reader.samples::<i16>().collect::<Result<Vec<_>, _>>()?;
        let mut first = open(&self.paths[0])?;
        let from = (leaves - AROUND).max(0.0);
        first.seek(Duration::from_secs_f64(from))?;
        let before = blend::listen(first.as_mut(), leaves - from)?;
        if (before.rate, before.channels) != (spec.sample_rate, usize::from(spec.channels)) {
            return Ok(());
        }
        let frames = ((leaves - from) * f64::from(before.rate)).round() as usize;
        let mut writer = hound::WavWriter::create(to, spec)?;
        for sample in before.samples.iter().take(frames * before.channels) {
            writer.write_sample((sample.clamp(-1.0, 1.0) * 32_767.0) as i16)?;
        }
        for sample in mixed {
            writer.write_sample(sample)?;
        }
        writer.finalize()?;
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [first, second, folder, rest @ ..] = &args[..] else {
        bail!("automix <first song> <next song> <folder> [smooth|balanced|energetic] [bars]");
    };
    let mut club = Club::default();
    let mut only = None;
    for word in rest {
        match word.as_str() {
            "smooth" => club.drive = MixDrive::Smooth,
            "balanced" => club.drive = MixDrive::Balanced,
            "energetic" => club.drive = MixDrive::Energetic,
            bars => only = Some(bars.parse::<u8>().context("not a number of bars")?),
        }
    }
    let paths = [PathBuf::from(first), PathBuf::from(second)];
    let shapes = [study(open(&paths[0])?)?, study(open(&paths[1])?)?].map(Arc::new);
    let songs = Songs { paths, shapes };
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder)?;
    let other = match only {
        Some(_) => MixLength::Club(Club { only, ..club }),
        None => MixLength::Medium,
    };
    let mut mixes = [("EDM profile", MixLength::Club(club)), ("the other", other)];
    // Nobody knows which is the first.
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    if now.subsec_micros() % 2 == 1 {
        mixes.reverse();
    }
    let mut answers = String::new();
    for ((name, length), file) in mixes.into_iter().zip(["1.wav", "2.wav"]) {
        let told = songs.write(length, &folder.join(file))?;
        answers.push_str(&format!("{file}: {name}\n{told}\n\n"));
    }
    std::fs::write(folder.join("answers.txt"), answers)?;
    println!("Listen to 1.wav and 2.wav, choose, then read answers.txt.");
    Ok(())
}
