//! Real-time Late Night dynamic range compressor with safety limiter.
//!
//! Tuned to tame loud peaks and gently lift quiet passages for low-volume listening:
//! - Threshold: -19 dBFS
//! - Ratio: 3.5:1
//! - Soft knee: 6 dB (C¹ quadratic transition)
//! - Attack: 10 ms | Release: 180 ms
//! - Makeup gain: +5 dB
//! - Safety limiter ceiling: -1.0 dBFS (zero lookahead, instant peak clamp)
//!
//! Holds only scalar state: zero heap allocations or deallocations on the audio thread.

/// Compressor threshold in dBFS.
pub const THRESHOLD_DB: f64 = -19.0;
/// Compression ratio above the threshold (3.5:1).
pub const RATIO: f64 = 3.5;
/// Soft-knee width centered on [`THRESHOLD_DB`], in dB.
pub const KNEE_DB: f64 = 6.0;
/// Gain-reduction attack time constant, in seconds.
pub const ATTACK_SECS: f64 = 0.010;
/// Gain-reduction release time constant, in seconds.
pub const RELEASE_SECS: f64 = 0.180;
/// Static makeup gain applied after compression, in dB.
pub const MAKEUP_DB: f64 = 5.0;
/// Hard safety limiter ceiling in dBFS.
pub const LIMITER_CEILING_DB: f64 = -1.0;
/// Release time constant for the safety limiter, in seconds.
const LIMITER_RELEASE_SECS: f64 = 0.080;
/// Crossfade duration when toggling on or off to prevent clicks, in seconds.
const GLIDE_SECS: f64 = 0.025;
/// Linear equivalent of [`LIMITER_CEILING_DB`].
pub const LIMITER_CEILING: f64 = 0.891_250_938_133_745_6;

const SLOPE: f64 = 1.0 - 1.0 / RATIO;
const HALF_KNEE: f64 = KNEE_DB * 0.5;
const MIN_PEAK: f64 = 1e-12;

/// Stereo-linked (all-channel-linked) soft-knee DRC with zero-latency safety limiter.
#[derive(Debug, Clone)]
pub(crate) struct LateNight {
    rate: u32,
    attack_coeff: f64,
    release_coeff: f64,
    lim_release_coeff: f64,
    mix_step: f64,
    /// Current smoothed compressor gain reduction in dB (`<= 0.0`).
    env_db: f64,
    /// Current safety limiter linear gain (`0.0 < lim_gain <= 1.0`).
    lim_gain: f64,
    /// Wet/dry crossfade state (`0.0` = bypassed, `1.0` = fully engaged).
    mix: f64,
}

impl Default for LateNight {
    fn default() -> Self {
        Self {
            rate: 0,
            attack_coeff: 0.0,
            release_coeff: 0.0,
            lim_release_coeff: 0.0,
            mix_step: 0.0,
            env_db: 0.0,
            lim_gain: 1.0,
            mix: 0.0,
        }
    }
}

impl LateNight {
    /// True while wet signal is audible (including bypass fade-out tail).
    pub(crate) fn is_active(&self) -> bool {
        self.mix > 0.0
    }

    /// Updates sample-rate-dependent coefficients without resetting envelopes,
    /// avoiding audible clicks when the sink sample rate changes.
    fn configure(&mut self, rate: u32) {
        let rate = rate.max(1);
        if self.rate == rate {
            return;
        }
        let fs = f64::from(rate);
        self.rate = rate;
        self.attack_coeff = (-1.0 / (ATTACK_SECS * fs)).exp();
        self.release_coeff = (-1.0 / (RELEASE_SECS * fs)).exp();
        self.lim_release_coeff = (-1.0 / (LIMITER_RELEASE_SECS * fs)).exp();
        self.mix_step = 1.0 / (GLIDE_SECS * fs);
    }

    /// Processes `got` interleaved 32-bit float frames in place.
    /// When disabled and already faded out, returns immediately without touching samples.
    pub(crate) fn apply(
        &mut self,
        sound: &mut [u8],
        got: usize,
        (channels, rate): (usize, u32),
        enabled: bool,
    ) {
        if channels == 0 || got == 0 || (!enabled && self.mix == 0.0) {
            return;
        }
        self.configure(rate);
        let width = channels * 4;
        let goal = if enabled { 1.0 } else { 0.0 };

        for frame in sound.chunks_exact_mut(width).take(got) {
            // Stereo/multichannel-linked peak detection keeps imaging intact.
            let mut peak = 0.0f64;
            for bytes in frame.chunks_exact(4) {
                let sample = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                let sample = if sample.is_finite() {
                    f64::from(sample)
                } else {
                    0.0
                };
                peak = peak.max(sample.abs());
            }

            let target_db = gain_reduction_db(peak);
            let coeff = if target_db < self.env_db {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.env_db = coeff * self.env_db + (1.0 - coeff) * target_db;
            let comp_gain = db_to_linear(self.env_db + MAKEUP_DB);

            // Safety limiter guarantees peaks never exceed -1.0 dBFS.
            let post_peak = peak * comp_gain;
            let needed_lim = if post_peak > LIMITER_CEILING {
                LIMITER_CEILING / post_peak
            } else {
                1.0
            };
            if needed_lim < self.lim_gain {
                self.lim_gain = needed_lim;
            } else {
                self.lim_gain =
                    self.lim_release_coeff * self.lim_gain + (1.0 - self.lim_release_coeff);
                if self.lim_gain > 1.0 {
                    self.lim_gain = 1.0;
                }
            }
            let total_gain = comp_gain * self.lim_gain;

            if (goal - self.mix).abs() <= self.mix_step {
                self.mix = goal;
            } else if goal > self.mix {
                self.mix += self.mix_step;
            } else {
                self.mix -= self.mix_step;
            }

            let mix = self.mix;
            for bytes in frame.chunks_exact_mut(4) {
                let raw = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                let dry = if raw.is_finite() { f64::from(raw) } else { 0.0 };
                let wet = (dry * total_gain).clamp(-LIMITER_CEILING, LIMITER_CEILING);
                let out = if mix >= 1.0 {
                    wet
                } else {
                    dry + (wet - dry) * mix
                };
                bytes.copy_from_slice(&(out as f32).to_le_bytes());
            }
        }

        if !enabled && self.mix == 0.0 {
            self.env_db = 0.0;
            self.lim_gain = 1.0;
        }
    }
}

/// Soft-knee compressor gain reduction in dB (`<= 0.0`) for a linear peak level.
fn gain_reduction_db(peak: f64) -> f64 {
    let x_db = 20.0 * peak.max(MIN_PEAK).log10();
    if x_db <= THRESHOLD_DB - HALF_KNEE {
        0.0
    } else if x_db >= THRESHOLD_DB + HALF_KNEE {
        -SLOPE * (x_db - THRESHOLD_DB)
    } else {
        let diff = x_db - THRESHOLD_DB + HALF_KNEE;
        -SLOPE * (diff * diff) / (2.0 * KNEE_DB)
    }
}

#[inline]
fn db_to_linear(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn to_bytes(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn from_bytes(bytes: &[u8]) -> Vec<f32> {
        bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect()
    }

    fn stereo_sine(amp: f32, freq: f32, frames: usize, rate: u32) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * amp;
            out.push(s);
            out.push(s);
        }
        out
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        (sum / samples.len().max(1) as f32).sqrt()
    }

    #[test]
    fn gain_computer_matches_soft_knee_boundaries() {
        assert_eq!(gain_reduction_db(db_to_linear(-40.0)), 0.0);
        assert_eq!(gain_reduction_db(db_to_linear(-22.0)), 0.0);
        let at_thresh = gain_reduction_db(db_to_linear(THRESHOLD_DB));
        assert!(at_thresh < 0.0 && at_thresh > -1.0, "{at_thresh}");
        let above = gain_reduction_db(db_to_linear(-5.0));
        let expected = -(1.0 - 1.0 / RATIO) * (-5.0 - THRESHOLD_DB);
        assert!((above - expected).abs() < 1e-9, "{above} vs {expected}");
    }

    #[test]
    fn loud_peaks_are_compressed_and_quiet_signals_lifted() {
        // Quiet signal (-35 dBFS, well below -22 dBFS knee start) should gain +5 dB.
        let quiet_amp = db_to_linear(-35.0) as f32;
        let quiet = stereo_sine(quiet_amp, 1_000.0, RATE as usize / 2, RATE);
        let mut bytes = to_bytes(&quiet);
        let mut drc = LateNight::default();
        drc.apply(&mut bytes, quiet.len() / 2, (2, RATE), true);
        let quiet_out = from_bytes(&bytes);
        let quiet_gain_db = 20.0
            * (rms(&quiet_out[RATE as usize / 2..]) / rms(&quiet[RATE as usize / 2..])).log10();
        assert!(
            (quiet_gain_db - MAKEUP_DB as f32).abs() < 0.2,
            "quiet_gain_db={quiet_gain_db}"
        );

        // Loud signal (-2 dBFS) should experience substantial gain reduction below +5 dB makeup.
        let loud_amp = db_to_linear(-2.0) as f32;
        let loud = stereo_sine(loud_amp, 1_000.0, RATE as usize, RATE);
        let mut bytes = to_bytes(&loud);
        let mut drc = LateNight::default();
        drc.apply(&mut bytes, loud.len() / 2, (2, RATE), true);
        let loud_out = from_bytes(&bytes);
        let loud_gain_db =
            20.0 * (rms(&loud_out[RATE as usize..]) / rms(&loud[RATE as usize..])).log10();
        assert!(
            loud_gain_db < 0.0,
            "expected net reduction on -2 dBFS, got {loud_gain_db}"
        );
        assert!(
            drc.env_db < -8.0,
            "expected strong GR, env_db={}",
            drc.env_db
        );
    }

    #[test]
    fn limiter_ceiling_never_exceeds_minus_1_dbfs() {
        let mut samples = vec![0.05f32; 4_800 * 2];
        // Inject sudden oversized stereo spike (+12 dBFS).
        samples[2_000 * 2..2_040 * 2].fill(4.0);
        let mut bytes = to_bytes(&samples);
        let mut drc = LateNight::default();
        // Pre-warm mix to 1.0 before the spike.
        drc.apply(&mut bytes, 1_900, (2, RATE), true);
        drc.apply(
            &mut bytes[1_900 * 8..],
            samples.len() / 2 - 1_900,
            (2, RATE),
            true,
        );
        let out = from_bytes(&bytes);
        let max_peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(
            f64::from(max_peak) <= LIMITER_CEILING + 1e-6,
            "peak {max_peak} exceeded -1.0 dBFS ceiling {LIMITER_CEILING}"
        );
    }

    #[test]
    fn stereo_link_applies_identical_gain_to_both_channels() {
        let mut input = Vec::with_capacity(2_400 * 2);
        for i in 0..2_400 {
            let phase = (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin();
            input.push(phase * 0.9);
            input.push(phase * 0.18); // exact 5:1 ratio
        }
        let mut bytes = to_bytes(&input);
        let mut drc = LateNight::default();
        drc.apply(&mut bytes, 2_400, (2, RATE), true);
        let out = from_bytes(&bytes);
        for frame in out[1_600 * 2..].chunks_exact(2) {
            if frame[1].abs() > 1e-4 {
                assert!(
                    (frame[0] / frame[1] - 5.0).abs() < 1e-3,
                    "stereo balance drifted: {:?}",
                    frame
                );
            }
        }
    }

    #[test]
    fn bypass_leaves_samples_exact_and_toggle_resets_cleanly() {
        let input = stereo_sine(0.5, 440.0, 4_800, RATE);
        let original = to_bytes(&input);
        let mut bytes = original.clone();
        let mut drc = LateNight::default();
        drc.apply(&mut bytes, input.len() / 2, (2, RATE), false);
        assert_eq!(bytes, original);
        assert!(!drc.is_active());

        // Enable, process, disable, and confirm smooth return to exact dry & reset state.
        let mut active = to_bytes(&stereo_sine(0.8, 440.0, 4_800, RATE));
        drc.apply(&mut active, 4_800, (2, RATE), true);
        assert!(drc.is_active());
        let tail = stereo_sine(0.4, 440.0, 4_800, RATE);
        let tail_dry = to_bytes(&tail);
        let mut tail_bytes = tail_dry.clone();
        drc.apply(&mut tail_bytes, 4_800, (2, RATE), false);
        assert!(!drc.is_active());
        assert_eq!(drc.env_db, 0.0);
        assert_eq!(drc.lim_gain, 1.0);
        assert_eq!(
            tail_bytes[tail_bytes.len() - 64..],
            tail_dry[tail_dry.len() - 64..]
        );
    }
}
