use std::error::Error;
use std::fmt::{Display, Formatter};

const MIN_GAIN_DB: f32 = -120.0;
const MAX_GAIN_DB: f32 = 24.0;
const GAIN_SMOOTHING_MILLISECONDS: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspError {
    InvalidGain,
    GainOutOfRange,
    EmptyMixer,
    BufferLengthMismatch,
    InvalidSampleRate,
    InvalidChannelCount,
    FrequencyOutOfRange,
    InvalidQ,
    EqGainOutOfRange,
    InvalidBandIndex,
    InvalidMeterChannelCount,
    LimiterCeilingOutOfRange,
    LimiterReleaseOutOfRange,
}

impl Display for DspError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGain => formatter.write_str("Gain must be a finite dB value"),
            Self::GainOutOfRange => write!(
                formatter,
                "Gain must be between {MIN_GAIN_DB} and {MAX_GAIN_DB} dB"
            ),
            Self::EmptyMixer => formatter.write_str("Mixer requires at least one input"),
            Self::BufferLengthMismatch => {
                formatter.write_str("Audio input and output buffers have incompatible lengths")
            }
            Self::InvalidSampleRate => {
                formatter.write_str("Sample rate must be finite and positive")
            }
            Self::InvalidChannelCount => {
                formatter.write_str("DSP channel count must be mono or stereo")
            }
            Self::FrequencyOutOfRange => {
                formatter.write_str("EQ frequency must be above 0 Hz and below Nyquist")
            }
            Self::InvalidQ => {
                formatter.write_str("EQ Q factor must be finite and between 0.1 and 18")
            }
            Self::EqGainOutOfRange => formatter.write_str("EQ gain must be between -24 and +24 dB"),
            Self::InvalidBandIndex => {
                formatter.write_str("EQ band index must be in the range 0..3")
            }
            Self::InvalidMeterChannelCount => formatter.write_str(
                "Meter channel count must be mono or stereo and match the sample buffer",
            ),
            Self::LimiterCeilingOutOfRange => {
                formatter.write_str("Limiter ceiling must be finite and between -24 and 0 dBFS")
            }
            Self::LimiterReleaseOutOfRange => {
                formatter.write_str("Limiter release must be finite and between 1 and 1000 ms")
            }
        }
    }
}

impl Error for DspError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainProcessor {
    current_gain: f32,
    target_gain: f32,
    gain_step: f32,
    smoothing_frames: usize,
    frames_remaining: usize,
    channels: usize,
}

impl GainProcessor {
    pub fn from_db(gain_db: f32) -> Result<Self, DspError> {
        let gain = linear_gain_from_db(gain_db)?;
        Ok(Self {
            current_gain: gain,
            target_gain: gain,
            gain_step: 0.0,
            smoothing_frames: 0,
            frames_remaining: 0,
            channels: 1,
        })
    }

    /// Creates a gain processor that smooths target changes over five milliseconds.
    pub fn smoothed_from_db(
        gain_db: f32,
        sample_rate_hz: f32,
        channels: usize,
    ) -> Result<Self, DspError> {
        if !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
            return Err(DspError::InvalidSampleRate);
        }
        if !(1..=2).contains(&channels) {
            return Err(DspError::InvalidChannelCount);
        }
        let mut processor = Self::from_db(gain_db)?;
        processor.channels = channels;
        processor.smoothing_frames =
            ((sample_rate_hz * GAIN_SMOOTHING_MILLISECONDS / 1000.0).round() as usize).max(1);
        Ok(processor)
    }

    /// Retargets gain without replacing the processor's smoothing state.
    pub fn set_gain_db(&mut self, gain_db: f32) -> Result<(), DspError> {
        let target_gain = linear_gain_from_db(gain_db)?;
        self.target_gain = target_gain;
        self.frames_remaining = self.smoothing_frames;
        if self.frames_remaining == 0 {
            self.current_gain = target_gain;
            self.gain_step = 0.0;
        } else {
            self.gain_step = (target_gain - self.current_gain) / self.frames_remaining as f32;
        }
        Ok(())
    }

    /// Processes a preallocated interleaved buffer in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        for frame in samples.chunks_mut(self.channels) {
            self.advance_gain();
            for sample in frame {
                let gained = if sample.is_finite() {
                    *sample * self.current_gain
                } else {
                    0.0
                };
                *sample = if gained.is_finite() { gained } else { 0.0 };
            }
        }
    }

    fn advance_gain(&mut self) {
        if self.frames_remaining == 0 {
            return;
        }
        self.current_gain += self.gain_step;
        self.frames_remaining -= 1;
        if self.frames_remaining == 0 {
            self.current_gain = self.target_gain;
            self.gain_step = 0.0;
        }
    }
}

fn linear_gain_from_db(gain_db: f32) -> Result<f32, DspError> {
    if !gain_db.is_finite() {
        return Err(DspError::InvalidGain);
    }
    if !(MIN_GAIN_DB..=MAX_GAIN_DB).contains(&gain_db) {
        return Err(DspError::GainOutOfRange);
    }
    Ok(10.0_f32.powf(gain_db / 20.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MuteProcessor {
    muted: bool,
}

impl MuteProcessor {
    pub fn new(muted: bool) -> Self {
        Self { muted }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Silences a preallocated interleaved buffer when muted.
    pub fn process(&self, samples: &mut [f32]) {
        if self.muted {
            samples.fill(0.0);
        } else {
            for sample in samples {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
        }
    }
}

/// Adds corresponding samples from all mixer inputs into a preallocated output.
/// The mixer intentionally does not normalize or clip the sum; downstream output
/// policy can preserve headroom or apply an explicit limiter.
pub fn mix(inputs: &[&[f32]], output: &mut [f32]) -> Result<(), DspError> {
    let Some(first) = inputs.first() else {
        return Err(DspError::EmptyMixer);
    };
    if first.len() != output.len() || inputs.iter().any(|input| input.len() != output.len()) {
        return Err(DspError::BufferLengthMismatch);
    }

    output.fill(0.0);
    for input in inputs {
        for (mixed, sample) in output.iter_mut().zip(input.iter().copied()) {
            if sample.is_finite() {
                *mixed += sample;
                if !mixed.is_finite() {
                    *mixed = 0.0;
                }
            }
        }
    }
    Ok(())
}

const EQ_BAND_COUNT: usize = 3;
const MIN_EQ_GAIN_DB: f32 = -24.0;
const MAX_EQ_GAIN_DB: f32 = 24.0;
const MIN_EQ_Q: f32 = 0.1;
const MAX_EQ_Q: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqBandParameters {
    pub frequency_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct FilterState {
    z1: f32,
    z2: f32,
}

#[derive(Debug, Clone, Copy)]
struct BiquadCoefficients {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoefficients {
    fn peaking(sample_rate_hz: f32, parameters: EqBandParameters) -> Result<Self, DspError> {
        if !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
            return Err(DspError::InvalidSampleRate);
        }
        if !parameters.frequency_hz.is_finite()
            || parameters.frequency_hz <= 0.0
            || parameters.frequency_hz >= sample_rate_hz * 0.5
        {
            return Err(DspError::FrequencyOutOfRange);
        }
        if !parameters.gain_db.is_finite()
            || !(MIN_EQ_GAIN_DB..=MAX_EQ_GAIN_DB).contains(&parameters.gain_db)
        {
            return Err(DspError::EqGainOutOfRange);
        }
        if !parameters.q.is_finite() || !(MIN_EQ_Q..=MAX_EQ_Q).contains(&parameters.q) {
            return Err(DspError::InvalidQ);
        }

        let amplitude = 10.0_f64.powf(f64::from(parameters.gain_db) / 40.0);
        let omega =
            std::f64::consts::TAU * f64::from(parameters.frequency_hz) / f64::from(sample_rate_hz);
        let alpha = omega.sin() / (2.0 * f64::from(parameters.q));
        let cosine = omega.cos();
        let a0 = 1.0 + alpha / amplitude;

        Ok(Self {
            b0: ((1.0 + alpha * amplitude) / a0) as f32,
            b1: ((-2.0 * cosine) / a0) as f32,
            b2: ((1.0 - alpha * amplitude) / a0) as f32,
            a1: ((-2.0 * cosine) / a0) as f32,
            a2: ((1.0 - alpha / amplitude) / a0) as f32,
        })
    }

    fn process(self, input: f32, state: &mut FilterState) -> f32 {
        let output = self.b0 * input + state.z1;
        let z1 = self.b1 * input - self.a1 * output + state.z2;
        let z2 = self.b2 * input - self.a2 * output;
        if output.is_finite() && z1.is_finite() && z2.is_finite() {
            state.z1 = z1;
            state.z2 = z2;
            output
        } else {
            *state = FilterState::default();
            0.0
        }
    }
}

/// Three-band peaking EQ with independent filter state per interleaved channel.
/// Coefficients and state are prepared outside processing; `process` allocates nothing.
#[derive(Debug, Clone)]
pub struct ParametricEqProcessor {
    channels: usize,
    coefficients: [BiquadCoefficients; EQ_BAND_COUNT],
    states: [[FilterState; EQ_BAND_COUNT]; 2],
}

impl ParametricEqProcessor {
    pub fn new(
        sample_rate_hz: f32,
        channels: usize,
        bands: [EqBandParameters; EQ_BAND_COUNT],
    ) -> Result<Self, DspError> {
        if channels != 1 && channels != 2 {
            return Err(DspError::InvalidChannelCount);
        }
        let coefficients = [
            BiquadCoefficients::peaking(sample_rate_hz, bands[0])?,
            BiquadCoefficients::peaking(sample_rate_hz, bands[1])?,
            BiquadCoefficients::peaking(sample_rate_hz, bands[2])?,
        ];
        Ok(Self {
            channels,
            coefficients,
            states: [[FilterState::default(); EQ_BAND_COUNT]; 2],
        })
    }

    /// Replaces one band's coefficients and clears that band's channel history.
    pub fn set_band(
        &mut self,
        index: usize,
        sample_rate_hz: f32,
        parameters: EqBandParameters,
    ) -> Result<(), DspError> {
        if index >= EQ_BAND_COUNT {
            return Err(DspError::InvalidBandIndex);
        }
        let coefficients = BiquadCoefficients::peaking(sample_rate_hz, parameters)?;
        self.coefficients[index] = coefficients;
        for channel_states in &mut self.states[..self.channels] {
            channel_states[index] = FilterState::default();
        }
        Ok(())
    }

    /// Processes interleaved mono or stereo samples in place.
    pub fn process(&mut self, samples: &mut [f32]) -> Result<(), DspError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(DspError::BufferLengthMismatch);
        }
        for (index, sample) in samples.iter_mut().enumerate() {
            let channel = index % self.channels;
            let mut output = if sample.is_finite() { *sample } else { 0.0 };
            for band in 0..EQ_BAND_COUNT {
                output = self.coefficients[band].process(output, &mut self.states[channel][band]);
            }
            *sample = output;
        }
        Ok(())
    }
}

const METER_FLOOR_DBFS: f32 = -120.0;
const MIN_LIMITER_CEILING_DBFS: f32 = -24.0;
const MAX_LIMITER_RELEASE_MS: f32 = 1_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterReading {
    pub peak_linear: f32,
    pub rms_linear: f32,
    pub peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub clipping: bool,
}

impl Default for MeterReading {
    fn default() -> Self {
        Self {
            peak_linear: 0.0,
            rms_linear: 0.0,
            peak_dbfs: METER_FLOOR_DBFS,
            rms_dbfs: METER_FLOOR_DBFS,
            clipping: false,
        }
    }
}

impl MeterReading {
    /// Measures a bounded sample slice without modifying it or allocating.
    pub fn from_samples(samples: &[f32]) -> Self {
        let mut peak = 0.0_f32;
        let mut sum_squares = 0.0_f64;
        for sample in samples.iter().copied() {
            let sanitized = if sample.is_finite() { sample } else { 0.0 };
            peak = peak.max(sanitized.abs());
            sum_squares += f64::from(sanitized) * f64::from(sanitized);
        }
        let rms = if samples.is_empty() {
            0.0
        } else {
            (sum_squares / samples.len() as f64).sqrt() as f32
        };
        Self {
            peak_linear: peak,
            rms_linear: rms,
            peak_dbfs: linear_to_dbfs(peak),
            rms_dbfs: linear_to_dbfs(rms),
            clipping: peak >= 1.0,
        }
    }
}

/// Measures one bounded block and passes sanitized samples through unchanged.
#[derive(Debug, Clone, Copy)]
pub struct MeterProcessor {
    channels: usize,
    reading: MeterReading,
}

impl MeterProcessor {
    pub fn new(channels: usize) -> Result<Self, DspError> {
        if channels != 1 && channels != 2 {
            return Err(DspError::InvalidMeterChannelCount);
        }
        Ok(Self {
            channels,
            reading: MeterReading::default(),
        })
    }

    pub fn reading(&self) -> MeterReading {
        self.reading
    }

    /// Measures interleaved samples; non-finite samples count as silence.
    pub fn process(&mut self, samples: &mut [f32]) -> Result<(), DspError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(DspError::BufferLengthMismatch);
        }
        let mut peak = 0.0_f32;
        let mut sum_squares = 0.0_f64;
        for sample in samples.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
            let magnitude = sample.abs();
            peak = peak.max(magnitude);
            sum_squares += f64::from(*sample) * f64::from(*sample);
        }
        let rms = if samples.is_empty() {
            0.0
        } else {
            (sum_squares / samples.len() as f64).sqrt() as f32
        };
        self.reading = MeterReading {
            peak_linear: peak,
            rms_linear: rms,
            peak_dbfs: linear_to_dbfs(peak),
            rms_dbfs: linear_to_dbfs(rms),
            clipping: peak >= 1.0,
        };
        Ok(())
    }
}

fn linear_to_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        METER_FLOOR_DBFS
    } else {
        (20.0 * amplitude.log10()).max(METER_FLOOR_DBFS)
    }
}

/// A linked-channel sample-peak limiter with instant attack and exponential release.
/// This is a bounded sample-peak limiter, not an oversampled true-peak limiter.
#[derive(Debug, Clone, Copy)]
pub struct LimiterProcessor {
    channels: usize,
    ceiling_linear: f32,
    release_coefficient: f32,
    current_gain: f32,
}

impl LimiterProcessor {
    pub fn new(
        sample_rate_hz: f32,
        channels: usize,
        ceiling_dbfs: f32,
        release_ms: f32,
    ) -> Result<Self, DspError> {
        if !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
            return Err(DspError::InvalidSampleRate);
        }
        if channels != 1 && channels != 2 {
            return Err(DspError::InvalidChannelCount);
        }
        if !ceiling_dbfs.is_finite() || !(MIN_LIMITER_CEILING_DBFS..=0.0).contains(&ceiling_dbfs) {
            return Err(DspError::LimiterCeilingOutOfRange);
        }
        if !release_ms.is_finite() || !(1.0..=MAX_LIMITER_RELEASE_MS).contains(&release_ms) {
            return Err(DspError::LimiterReleaseOutOfRange);
        }
        let release_seconds = release_ms / 1_000.0;
        let release_coefficient = (-1.0 / (sample_rate_hz * release_seconds)).exp();
        Ok(Self {
            channels,
            ceiling_linear: 10.0_f32.powf(ceiling_dbfs / 20.0),
            release_coefficient,
            current_gain: 1.0,
        })
    }

    /// Updates the ceiling and release while preserving the current gain envelope.
    pub fn set_parameters(
        &mut self,
        sample_rate_hz: f32,
        ceiling_dbfs: f32,
        release_ms: f32,
    ) -> Result<(), DspError> {
        let updated = Self::new(sample_rate_hz, self.channels, ceiling_dbfs, release_ms)?;
        self.ceiling_linear = updated.ceiling_linear;
        self.release_coefficient = updated.release_coefficient;
        Ok(())
    }

    /// Limits interleaved mono/stereo samples without allocation; stereo gain is linked.
    pub fn process(&mut self, samples: &mut [f32]) -> Result<(), DspError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(DspError::BufferLengthMismatch);
        }
        for frame in samples.chunks_exact_mut(self.channels) {
            let mut frame_peak = 0.0_f32;
            for sample in frame.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
                frame_peak = frame_peak.max(sample.abs());
            }
            let required_gain = if frame_peak > self.ceiling_linear {
                self.ceiling_linear / frame_peak
            } else {
                1.0
            };
            if required_gain < self.current_gain {
                self.current_gain = required_gain;
            } else {
                self.current_gain =
                    required_gain + self.release_coefficient * (self.current_gain - required_gain);
            }
            for sample in frame {
                *sample *= self.current_gain;
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelMapperProcessor;

impl ChannelMapperProcessor {
    /// Duplicates mono frames into left/right interleaved stereo without allocation.
    pub fn mono_to_stereo(&self, input: &[f32], output: &mut [f32]) -> Result<(), DspError> {
        if input.len().checked_mul(2) != Some(output.len()) {
            return Err(DspError::BufferLengthMismatch);
        }
        for (frame, sample) in input.iter().copied().enumerate() {
            let value = if sample.is_finite() { sample } else { 0.0 };
            output[frame * 2] = value;
            output[frame * 2 + 1] = value;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ChannelMapperProcessor, DspError, EqBandParameters, GainProcessor, LimiterProcessor,
        MeterProcessor, MuteProcessor, ParametricEqProcessor, mix,
    };

    fn flat_eq_bands() -> [EqBandParameters; 3] {
        [
            EqBandParameters {
                frequency_hz: 120.0,
                gain_db: 0.0,
                q: 0.8,
            },
            EqBandParameters {
                frequency_hz: 1_000.0,
                gain_db: 0.0,
                q: 1.0,
            },
            EqBandParameters {
                frequency_hz: 8_000.0,
                gain_db: 0.0,
                q: 0.8,
            },
        ]
    }

    #[test]
    fn gain_supports_unity_and_decibel_conversion() {
        let mut unity = GainProcessor::from_db(0.0).unwrap();
        let mut samples = [-1.0, -0.25, 0.0, 0.5, 1.0];
        unity.process(&mut samples);
        assert_eq!(samples, [-1.0, -0.25, 0.0, 0.5, 1.0]);

        let mut doubled = GainProcessor::from_db(6.0206).unwrap();
        let mut sample = [0.25];
        doubled.process(&mut sample);
        assert!((sample[0] - 0.5).abs() < 0.0001);
    }

    #[test]
    fn gain_smoothing_reaches_target_with_linked_stereo_frames() {
        let mut gain = GainProcessor::smoothed_from_db(0.0, 1_000.0, 2).unwrap();
        gain.set_gain_db(6.0206).unwrap();

        let mut samples = [1.0; 8];
        gain.process(&mut samples);
        assert_eq!(samples[0], samples[1]);
        assert_eq!(samples[2], samples[3]);
        assert_eq!(samples[4], samples[5]);
        assert_eq!(samples[6], samples[7]);
        assert!(samples[0] < samples[2]);
        assert!(samples[2] < samples[4]);
        assert!((samples[6] - 1.8).abs() < 0.0001);

        let mut final_frame = [1.0; 2];
        gain.process(&mut final_frame);
        assert!((final_frame[0] - 2.0).abs() < 0.0001);
        assert_eq!(final_frame[0], final_frame[1]);
    }

    #[test]
    fn gain_rejects_non_finite_and_out_of_range_parameters() {
        assert_eq!(
            GainProcessor::smoothed_from_db(0.0, 0.0, 1),
            Err(DspError::InvalidSampleRate)
        );
        assert_eq!(
            GainProcessor::smoothed_from_db(0.0, 48_000.0, 0),
            Err(DspError::InvalidChannelCount)
        );
        assert_eq!(GainProcessor::from_db(f32::NAN), Err(DspError::InvalidGain));
        assert_eq!(
            GainProcessor::from_db(f32::INFINITY),
            Err(DspError::InvalidGain)
        );
        assert_eq!(GainProcessor::from_db(24.1), Err(DspError::GainOutOfRange));
        assert_eq!(
            GainProcessor::from_db(-120.1),
            Err(DspError::GainOutOfRange)
        );
    }

    #[test]
    fn processors_clear_non_finite_samples() {
        let mut hot_gain = GainProcessor::from_db(24.0).unwrap();
        let mut gained = [0.5, f32::NAN, f32::INFINITY, f32::MAX];
        hot_gain.process(&mut gained);
        assert_eq!(gained[1..], [0.0, 0.0, 0.0]);
        assert!((gained[0] - 0.5 * 10.0_f32.powf(24.0 / 20.0)).abs() < 0.0001);

        let mut mute = MuteProcessor::new(false);
        let mut unmuted = [f32::NEG_INFINITY, 0.75];
        mute.process(&mut unmuted);
        assert_eq!(unmuted, [0.0, 0.75]);
        mute.set_muted(true);
        mute.process(&mut unmuted);
        assert_eq!(unmuted, [0.0, 0.0]);
    }

    #[test]
    fn mixer_sums_without_implicit_normalization() {
        let left = [0.4, -0.25, 0.9];
        let right = [0.3, 0.5, 0.9];
        let mut output = [0.0; 3];
        mix(&[&left, &right], &mut output).unwrap();
        assert!((output[0] - 0.7).abs() < f32::EPSILON);
        assert_eq!(&output[1..], &[0.25, 1.8]);
    }

    #[test]
    fn mixer_rejects_empty_or_mismatched_buffers() {
        let mut output = [0.0; 2];
        assert_eq!(mix(&[], &mut output), Err(DspError::EmptyMixer));
        assert_eq!(
            mix(&[&[0.1]], &mut output),
            Err(DspError::BufferLengthMismatch)
        );
    }

    #[test]
    fn mixer_treats_non_finite_input_as_silence() {
        let input = [0.25, f32::NAN, 0.5];
        let mut output = [0.0; 3];
        mix(&[&input], &mut output).unwrap();
        assert_eq!(output, [0.25, 0.0, 0.5]);
    }

    #[test]
    fn meter_reports_block_peak_rms_and_clipping_then_resets_on_silence() {
        let mut meter = MeterProcessor::new(2).unwrap();
        let mut samples = [-1.0, 0.5, f32::NAN, f32::INFINITY];
        meter.process(&mut samples).unwrap();
        assert_eq!(samples, [-1.0, 0.5, 0.0, 0.0]);
        let reading = meter.reading();
        assert_eq!(reading.peak_linear, 1.0);
        assert!((reading.rms_linear - (1.25_f32 / 4.0).sqrt()).abs() < 0.0001);
        assert_eq!(reading.peak_dbfs, 0.0);
        assert!(reading.clipping);

        meter.process(&mut [0.0; 4]).unwrap();
        let silence = meter.reading();
        assert_eq!(silence.peak_linear, 0.0);
        assert_eq!(silence.rms_linear, 0.0);
        assert_eq!(silence.peak_dbfs, -120.0);
        assert!(!silence.clipping);
        assert_eq!(
            meter.process(&mut [0.0]),
            Err(DspError::BufferLengthMismatch)
        );
        assert_eq!(
            MeterProcessor::new(3).map(|_| ()),
            Err(DspError::InvalidMeterChannelCount)
        );
    }

    #[test]
    fn limiter_applies_instant_linked_stereo_attack_and_smooth_release() {
        let mut limiter = LimiterProcessor::new(1_000.0, 2, -6.0, 100.0).unwrap();
        let mut samples = [1.0, -0.25, 0.25, 0.25, 2.0, 0.5];
        limiter.process(&mut samples).unwrap();
        let ceiling = 10.0_f32.powf(-6.0 / 20.0);
        assert!((samples[0] - ceiling).abs() < 0.0001);
        assert!((samples[1] + ceiling * 0.25).abs() < 0.0001);
        assert!(samples[2].abs() <= 0.25);
        assert!(samples[4].abs() <= ceiling);
        assert!(samples.iter().all(|sample| sample.is_finite()));
        assert_eq!(
            limiter.process(&mut [0.0]),
            Err(DspError::BufferLengthMismatch)
        );

        let mut invalid = [0.0; 2];
        assert_eq!(
            LimiterProcessor::new(48_000.0, 2, 1.0, 100.0).map(|_| ()),
            Err(DspError::LimiterCeilingOutOfRange)
        );
        assert_eq!(
            LimiterProcessor::new(48_000.0, 2, -3.0, 0.0).map(|_| ()),
            Err(DspError::LimiterReleaseOutOfRange)
        );
        let mut clean_limiter = LimiterProcessor::new(48_000.0, 2, -3.0, 100.0).unwrap();
        invalid.copy_from_slice(&[f32::NAN, f32::INFINITY]);
        clean_limiter.process(&mut invalid).unwrap();
        assert_eq!(invalid, [0.0, 0.0]);
    }

    #[test]
    fn limiter_parameter_updates_preserve_the_current_gain_envelope() {
        let mut limiter = LimiterProcessor::new(1_000.0, 1, -6.0, 1_000.0).unwrap();
        let mut loud = [1.0];
        limiter.process(&mut loud).unwrap();
        limiter.set_parameters(1_000.0, -12.0, 1_000.0).unwrap();

        let mut quiet = [0.1];
        limiter.process(&mut quiet).unwrap();
        let previous_gain = 10.0_f32.powf(-6.0 / 20.0);
        let release_coefficient = (-1.0_f32 / 1_000.0).exp();
        let expected_gain = 1.0 + release_coefficient * (previous_gain - 1.0);
        assert!((quiet[0] - 0.1 * expected_gain).abs() < 0.0001);
    }

    #[test]
    fn channel_mapper_duplicates_mono_samples_into_stereo_frames() {
        let input = [0.25, -0.5, f32::NAN];
        let mut output = [9.0; 6];
        ChannelMapperProcessor
            .mono_to_stereo(&input, &mut output)
            .unwrap();
        assert_eq!(output, [0.25, 0.25, -0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn channel_mapper_rejects_output_with_wrong_frame_count() {
        let mut output = [0.0; 3];
        assert_eq!(
            ChannelMapperProcessor.mono_to_stereo(&[0.1, 0.2], &mut output),
            Err(DspError::BufferLengthMismatch)
        );
    }

    #[test]
    fn parametric_eq_boosts_and_cuts_its_center_frequency() {
        let sample_rate = 48_000.0;
        let mut flat = ParametricEqProcessor::new(sample_rate, 1, flat_eq_bands()).unwrap();
        let mut bands = flat_eq_bands();
        bands[1].gain_db = 6.0;
        let mut boost = ParametricEqProcessor::new(sample_rate, 1, bands).unwrap();
        bands[1].gain_db = -6.0;
        let mut cut = ParametricEqProcessor::new(sample_rate, 1, bands).unwrap();

        let input = (0..24_000)
            .map(|index| (std::f32::consts::TAU * 1_000.0 * index as f32 / sample_rate).sin())
            .collect::<Vec<_>>();
        let mut flat_output = input.clone();
        let mut boost_output = input.clone();
        let mut cut_output = input;
        flat.process(&mut flat_output).unwrap();
        boost.process(&mut boost_output).unwrap();
        cut.process(&mut cut_output).unwrap();

        let rms = |samples: &[f32]| {
            (samples[12_000..]
                .iter()
                .map(|sample| sample * sample)
                .sum::<f32>()
                / (samples.len() - 12_000) as f32)
                .sqrt()
        };
        let reference = rms(&flat_output);
        assert!((rms(&boost_output) / reference - 10.0_f32.powf(6.0 / 20.0)).abs() < 0.03);
        assert!((rms(&cut_output) / reference - 10.0_f32.powf(-6.0 / 20.0)).abs() < 0.03);
    }

    #[test]
    fn parametric_eq_updates_band_coefficients_and_keeps_stereo_channels_independent() {
        let mut eq = ParametricEqProcessor::new(48_000.0, 2, flat_eq_bands()).unwrap();
        let mut boosted = flat_eq_bands()[1];
        boosted.gain_db = 6.0;
        eq.set_band(1, 48_000.0, boosted).unwrap();

        let mut samples = vec![0.0; 512];
        for frame in 0..samples.len() / 2 {
            samples[frame * 2] = (std::f32::consts::TAU * 1_000.0 * frame as f32 / 48_000.0).sin();
        }
        eq.process(&mut samples).unwrap();
        assert!(samples.iter().all(|sample| sample.is_finite()));
        assert!(
            samples
                .iter()
                .skip(1)
                .step_by(2)
                .all(|sample| *sample == 0.0)
        );
        assert_eq!(
            eq.set_band(3, 48_000.0, boosted),
            Err(DspError::InvalidBandIndex)
        );
        assert_eq!(eq.process(&mut [0.1]), Err(DspError::BufferLengthMismatch));
    }

    #[test]
    fn parametric_eq_rejects_invalid_rate_frequency_gain_and_q() {
        assert_eq!(
            ParametricEqProcessor::new(0.0, 1, flat_eq_bands()).unwrap_err(),
            DspError::InvalidSampleRate
        );
        assert_eq!(
            ParametricEqProcessor::new(48_000.0, 3, flat_eq_bands()).unwrap_err(),
            DspError::InvalidChannelCount
        );
        let mut invalid = flat_eq_bands();
        invalid[0].frequency_hz = 24_000.0;
        assert_eq!(
            ParametricEqProcessor::new(48_000.0, 1, invalid).unwrap_err(),
            DspError::FrequencyOutOfRange
        );
        let mut invalid = flat_eq_bands();
        invalid[0].gain_db = 25.0;
        assert_eq!(
            ParametricEqProcessor::new(48_000.0, 1, invalid).unwrap_err(),
            DspError::EqGainOutOfRange
        );
        let mut invalid = flat_eq_bands();
        invalid[0].q = f32::NAN;
        assert_eq!(
            ParametricEqProcessor::new(48_000.0, 1, invalid).unwrap_err(),
            DspError::InvalidQ
        );
    }
}
