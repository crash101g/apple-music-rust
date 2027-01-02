//! Songs studied and mixed by AutoMix, and songs played or skipped, leave nothing
//! behind (#121). Alone in its binary, as the counter is of the whole process.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use am_audio::engine::{Deck, Mixer, MixerPacker};
use am_audio::{
    blend, plan, source::FileTrackSource, study, BlendRequest, MixLength, MixRequest, TrackSource,
};
use am_core::SampleKind;
use am_output::{DeviceFormat, Packer as _};
use parking_lot::Mutex;

static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;

// SAFETY: every call goes to the allocator of the system as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const SECONDS: u32 = 20;

fn noise(mut seed: u32) -> Box<dyn TrackSource> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 22_050,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut data = Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut data, spec).unwrap();
    for _ in 0..SECONDS * spec.sample_rate * 2 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        writer.write_sample((seed as i32 >> 18) as i16).unwrap();
    }
    writer.finalize().unwrap();
    data.set_position(0);
    Box::new(FileTrackSource::from_media_source(Box::new(data), "synthetic", None, None).unwrap())
}

/// Listens to two songs, mixes them and plays one; every third one is left in the
/// middle, as by somebody who skips it.
fn passage(turn: u32, mixer: &Arc<Mutex<Mixer>>, packer: &mut MixerPacker) {
    let (old, new) = (
        Arc::new(study(noise(turn + 1)).unwrap()),
        Arc::new(study(noise(turn + 2)).unwrap()),
    );
    let (mix, score) = plan(&MixRequest {
        current: &old,
        next: &new,
        current_words: None,
        next_words: None,
        earliest: 2.0,
        untouched: false,
        length: MixLength::Long,
        last: None,
    })
    .unwrap();
    let made = blend(BlendRequest {
        current: noise(turn + 1),
        next: noise(turn + 2),
        shapes: [old, new],
        mix,
        score,
    })
    .unwrap()
    .expect("a mix");
    drop(made);
    let deck = Deck::start(noise(turn), 2048 * 64);
    mixer.lock().a = Some(deck);
    let (mut out, mut heard) = (vec![0u8; 480 * 8], 0);
    let wanted = if turn.is_multiple_of(3) {
        48_000
    } else {
        480_000
    };
    let limit = Instant::now() + Duration::from_secs(10);
    while heard < wanted && Instant::now() < limit {
        let got = packer.fill(&mut out, 480);
        heard += got;
        if got == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(heard >= wanted, "only {heard} frames came");
    let left = mixer.lock().a.take();
    drop(left);
}

#[test]
fn mixes_and_songs_left_half_way_are_freed() {
    let mixer = Arc::new(Mutex::new(Mixer::new(1.0)));
    let sink = DeviceFormat::new(SampleKind::S24, 48_000, 2);
    let (mut packer, _slot) = MixerPacker::new(mixer.clone(), sink);
    let settled = || {
        // The decoders end by themselves, a moment later.
        std::thread::sleep(Duration::from_millis(300));
        LIVE.load(Ordering::Relaxed)
    };
    for turn in 0..3 {
        passage(turn, &mixer, &mut packer);
    }
    let level = settled();
    for turn in 3..15 {
        passage(turn, &mixer, &mut packer);
    }
    let grown = (settled() - level) / 12;
    println!("{level} bytes held, {grown} more for each song");
    assert!(grown < 20_000, "{grown} bytes stay behind for every song");
}
