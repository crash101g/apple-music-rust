//! Exercise analysis, planning and the decoder's actual range checks entirely
//! in memory. This never opens an output device.

use std::io::Cursor;
use std::sync::Arc;

use am_audio::{
    blend, plan, source::FileTrackSource, study, BlendRequest, MixLength, MixRequest, MixStyle,
    TrackSource,
};

fn noise(seconds: usize, mut seed: u32) -> Box<dyn TrackSource> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 22_050,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut data = Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut data, spec).unwrap();
    for _ in 0..seconds * spec.sample_rate as usize {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        writer.write_sample((seed as i32 >> 18) as i16).unwrap();
    }
    writer.finalize().unwrap();
    data.set_position(0);
    Box::new(FileTrackSource::from_media_source(Box::new(data), "synthetic", None, None).unwrap())
}

#[test]
fn a_short_interlude_survives_analysis_and_blending() {
    let current = || noise(8, 77);
    let next = || noise(3, 23);
    let old = Arc::new(study(current()).unwrap());
    let new = Arc::new(study(next()).unwrap());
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
        current: current(),
        next: next(),
        shapes: [old, new],
        mix,
        score,
    })
    .unwrap()
    .expect("the incoming track must outlast its mix");
    assert_eq!(made.style(), MixStyle::Fade);
    assert!(made.mix.length <= 1.5 && made.mix.leaves >= 6.5);
}
