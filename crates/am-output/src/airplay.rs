//! AirPlay receivers as outputs. The sound goes over the network, so it is never
//! bit-perfect and it is heard a moment after it is played.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use am_airplay::{Stream, FRAMES_PER_PACKET, LATENCY_MS, SAMPLE_RATE};
use am_core::SampleKind;

use super::{
    AudioSink, DeviceFormat, DeviceInfo, OpenMode, OpenRequest, OutputError, Packer, SinkCaps,
};

/// What begins the key of a receiver, and no key of a sound card.
const KEY: &str = "airplay:";

fn format() -> DeviceFormat {
    DeviceFormat::new(SampleKind::S16, SAMPLE_RATE, 2)
}

/// The receivers of the network. The first call waits a moment for them to answer.
pub(crate) fn devices() -> Vec<DeviceInfo> {
    let found = am_airplay::receivers();
    let device = |receiver: am_airplay::Receiver| DeviceInfo {
        key: format!("{KEY}{}", receiver.id),
        name: format!("{} (AirPlay)", receiver.name),
        is_default: false,
        formats: vec![format()],
        max_channels: 2,
        exclusive_capable: false,
        // None for one that only takes what this app can't send.
        open_modes: if receiver.protected {
            Vec::new()
        } else {
            vec![OpenMode::Shared]
        },
    };
    found.into_iter().map(device).collect()
}

pub(crate) fn open(
    key: &str,
    request: &OpenRequest,
    mut packer: Box<dyn Packer>,
) -> Result<Box<dyn AudioSink>, OutputError> {
    if request.mode != OpenMode::Shared {
        let mode = request.mode;
        return Err(OutputError::ModeUnsupported(key.to_string(), mode));
    }
    let id = key.strip_prefix(KEY).unwrap_or(key);
    let receiver = am_airplay::receivers().into_iter().find(|r| r.id == id);
    let receiver = receiver.ok_or_else(|| OutputError::DeviceNotFound(key.to_string()))?;

    if receiver.protected {
        return Err(failed(&am_airplay::Error::Protected));
    }

    let frames = Arc::new(AtomicU64::new(0));
    let underruns = Arc::new(AtomicU64::new(0));
    let (written, missed) = (frames.clone(), underruns.clone());
    let kind = request.samples;
    let mut bytes = vec![0; FRAMES_PER_PACKET * 2 * kind.bytes()];
    let fill = Box::new(move |out: &mut [i16]| {
        let wanted = out.len() / 2;
        bytes.resize(out.len() * kind.bytes(), 0);
        let got = packer.fill(&mut bytes, wanted).min(wanted);
        convert(&bytes[..got * 2 * kind.bytes()], kind, out);
        written.fetch_add(got as u64, Ordering::Relaxed);
        missed.fetch_add((wanted - got) as u64, Ordering::Relaxed);
        got
    });
    // The volume is the receiver's own: the samples are sent as they are.
    let stream = Stream::open(
        receiver.modern,
        receiver.classic,
        request.volume.clone(),
        fill,
    );
    let stream = stream.map_err(|error| {
        // What it announces tells why better than the number does.
        failed(&match error {
            am_airplay::Error::Refused { status: 470, .. } => {
                am_airplay::Error::NotAllowed(receiver.access.clone())
            }
            other => other,
        })
    })?;
    Ok(Box::new(AirplaySink {
        stream,
        name: receiver.name,
        frames,
        underruns,
    }))
}

fn failed(error: &am_airplay::Error) -> OutputError {
    OutputError::Backend {
        backend: "airplay",
        message: error.to_string(),
    }
}

fn convert(bytes: &[u8], kind: SampleKind, out: &mut [i16]) {
    for (slot, sample) in out.iter_mut().zip(bytes.chunks_exact(kind.bytes())) {
        let sample = super::fmt::to_f32(sample, kind).clamp(-1.0, 1.0);
        *slot = (sample * f32::from(i16::MAX)).round() as i16;
    }
}

struct AirplaySink {
    stream: Stream,
    name: String,
    frames: Arc<AtomicU64>,
    underruns: Arc<AtomicU64>,
}

impl AudioSink for AirplaySink {
    fn format(&self) -> DeviceFormat {
        format()
    }

    fn caps(&self) -> SinkCaps {
        SinkCaps {
            format_matches_source: false,
            path_untouched: false,
            exclusive: false,
            open_mode: OpenMode::Shared,
        }
    }

    fn latency_ms(&self) -> f32 {
        LATENCY_MS
    }

    fn is_running(&self) -> bool {
        self.stream.is_playing()
    }

    fn start(&mut self) -> Result<(), OutputError> {
        self.stream.set_playing(true);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.stream.set_playing(false);
        Ok(())
    }

    fn frames_written(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    fn describe(&self) -> String {
        format!("AirPlay · {} · ALAC 44.1 kHz 16 bit", self.name)
    }

    fn last_error(&self) -> Option<String> {
        self.stream.last_error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_of_the_mixer_become_16_bit() {
        let samples = [1.5f32, -1.0, 0.0, 0.5];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = [1i16; 4];
        convert(&bytes, SampleKind::F32, &mut out);
        assert_eq!(out, [32767, -32767, 0, 16384]);
    }
}
