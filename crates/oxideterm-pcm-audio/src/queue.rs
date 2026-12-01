// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::VecDeque,
    sync::{
        Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
};

use cpal::{FromSample, Sample};

const PCM_BYTES_PER_SAMPLE: usize = size_of::<i16>();
// Ignore +/-3 LSB idle dither (~-78 dBFS) so silent remote desktops do not claim AirPods.
const AUDIBLE_PCM_THRESHOLD: u16 = 4;

/// Returns whether little-endian 16-bit PCM bytes contain non-silent audio.
pub(crate) fn pcm_has_audible_signal(bytes: &[u8]) -> bool {
    bytes.chunks_exact(PCM_BYTES_PER_SAMPLE).any(|chunk| {
        i16::from_le_bytes([chunk[0], chunk[1]]).unsigned_abs() >= AUDIBLE_PCM_THRESHOLD
    })
}

/// Buffers complete PCM frames without waiting in producers or callbacks.
#[derive(Debug)]
pub(crate) struct BoundedPcmQueue {
    samples: Mutex<VecDeque<i16>>,
    capacity_samples: usize,
    channels: usize,
    reset_pending: AtomicBool,
}

impl BoundedPcmQueue {
    /// Creates a queue whose capacity cannot split an interleaved frame.
    pub(crate) fn new(capacity_samples: usize, channels: usize) -> Self {
        let channels = channels.max(1);
        let aligned_capacity = capacity_samples - capacity_samples % channels;
        Self {
            samples: Mutex::new(VecDeque::with_capacity(aligned_capacity)),
            capacity_samples: aligned_capacity,
            channels,
            reset_pending: AtomicBool::new(false),
        }
    }

    /// Appends complete frames and drops the oldest complete frames on overflow.
    pub(crate) fn push_pcm(&self, bytes: &[u8]) {
        let mut samples = match self.samples.lock() {
            Ok(samples) => samples,
            Err(error) => error.into_inner(),
        };
        let bytes_per_frame = self.channels * PCM_BYTES_PER_SAMPLE;
        let complete_bytes = bytes.len() - bytes.len() % bytes_per_frame;
        let retained_bytes = self.capacity_samples * PCM_BYTES_PER_SAMPLE;
        let first_byte = complete_bytes.saturating_sub(retained_bytes);
        let incoming_samples = (complete_bytes - first_byte) / PCM_BYTES_PER_SAMPLE;
        let overflow_samples = samples
            .len()
            .saturating_add(incoming_samples)
            .saturating_sub(self.capacity_samples);
        let samples_to_drop = overflow_samples.div_ceil(self.channels) * self.channels;

        for _ in 0..samples_to_drop.min(samples.len()) {
            samples.pop_front();
        }
        for sample in bytes[first_byte..complete_bytes].chunks_exact(PCM_BYTES_PER_SAMPLE) {
            samples.push_back(i16::from_le_bytes([sample[0], sample[1]]));
        }
    }

    /// Fills the real-time callback and writes silence instead of waiting.
    pub(crate) fn fill<T>(&self, output: &mut [T])
    where
        T: Sample + FromSample<i16>,
    {
        let mut samples = match self.samples.try_lock() {
            Ok(samples) => Some(samples),
            Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        for output_sample in output {
            let pcm_sample = samples
                .as_mut()
                .and_then(|samples| samples.pop_front())
                .unwrap_or(0);
            *output_sample = T::from_sample(pcm_sample);
        }
    }

    /// Fills the real-time callback while adapting sample rate and channel count
    /// when the native output device does not match the protocol stream format.
    pub(crate) fn fill_resampled<T>(&self, output: &mut [T], resampler: &mut PcmResampler)
    where
        T: Sample + FromSample<i16>,
    {
        if self.reset_pending.swap(false, Ordering::Acquire) {
            resampler.reset();
        }
        let mut samples = match self.samples.try_lock() {
            Ok(samples) => Some(samples),
            Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let out_channels = resampler.output_channels;
        let in_channels = self.channels;
        for out_frame in output.chunks_exact_mut(out_channels) {
            let Some(samples) = samples.as_mut() else {
                for sample in out_frame {
                    *sample = T::from_sample(0);
                }
                continue;
            };
            if !resampler.ensure_frames(samples, in_channels) {
                for sample in out_frame {
                    *sample = T::from_sample(0);
                }
                continue;
            }
            resampler.write_interpolated_frame(out_frame, in_channels);
            resampler.advance(samples, in_channels);
        }
    }

    /// Clears pending frames and schedules a resampler reset on the next callback.
    pub(crate) fn clear(&self) {
        match self.samples.lock() {
            Ok(mut samples) => samples.clear(),
            Err(error) => error.into_inner().clear(),
        }
        self.reset_pending.store(true, Ordering::Release);
    }

    /// Returns whether no queued samples remain to be drained.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn is_empty(&self) -> bool {
        match self.samples.lock() {
            Ok(samples) => samples.is_empty(),
            Err(error) => error.into_inner().is_empty(),
        }
    }
}

const MAX_RESAMPLER_CHANNELS: usize = 8;

/// Allocation-free linear resampler and channel adapter for the output callback.
pub(crate) struct PcmResampler {
    step: f64,
    phase: f64,
    output_channels: usize,
    prev: [i16; MAX_RESAMPLER_CHANNELS],
    next: [i16; MAX_RESAMPLER_CHANNELS],
    has_prev: bool,
    has_next: bool,
}

impl PcmResampler {
    pub(crate) fn new(input_rate: u32, output_rate: u32, output_channels: usize) -> Self {
        let step = f64::from(input_rate.max(1)) / f64::from(output_rate.max(1));
        Self {
            step,
            phase: 0.0,
            output_channels: output_channels.max(1),
            prev: [0; MAX_RESAMPLER_CHANNELS],
            next: [0; MAX_RESAMPLER_CHANNELS],
            has_prev: false,
            has_next: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.phase = 0.0;
        self.prev = [0; MAX_RESAMPLER_CHANNELS];
        self.next = [0; MAX_RESAMPLER_CHANNELS];
        self.has_prev = false;
        self.has_next = false;
    }

    fn pop_frame(samples: &mut VecDeque<i16>, in_channels: usize, dst: &mut [i16]) -> bool {
        if samples.len() < in_channels {
            return false;
        }
        for channel in 0..in_channels {
            let sample = samples.pop_front().unwrap_or(0);
            if channel < dst.len() {
                dst[channel] = sample;
            }
        }
        true
    }

    fn ensure_frames(&mut self, samples: &mut VecDeque<i16>, in_channels: usize) -> bool {
        if !self.has_prev {
            if !Self::pop_frame(samples, in_channels, &mut self.prev) {
                return false;
            }
            self.has_prev = true;
        }
        if !self.has_next {
            if Self::pop_frame(samples, in_channels, &mut self.next) {
                self.has_next = true;
            } else {
                // Hold the last available frame when the queue drains mid-packet.
                self.next = self.prev;
            }
        }
        true
    }

    fn write_interpolated_frame<T>(&self, out_frame: &mut [T], in_channels: usize)
    where
        T: Sample + FromSample<i16>,
    {
        let frac = self.phase;
        let used_in = in_channels.min(MAX_RESAMPLER_CHANNELS).max(1);
        let mut interp = [0_i16; MAX_RESAMPLER_CHANNELS];
        for ch in 0..used_in {
            let a = f64::from(self.prev[ch]);
            let b = f64::from(self.next[ch]);
            interp[ch] = (a + (b - a) * frac)
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        }

        if self.output_channels == 1 && used_in >= 2 {
            let avg = ((i32::from(interp[0]) + i32::from(interp[1])) / 2) as i16;
            out_frame[0] = T::from_sample(avg);
        } else if used_in == 1 {
            for sample in out_frame {
                *sample = T::from_sample(interp[0]);
            }
        } else {
            for (ch, sample) in out_frame.iter_mut().enumerate() {
                let pcm = if ch < used_in { interp[ch] } else { 0 };
                *sample = T::from_sample(pcm);
            }
        }
    }

    fn advance(&mut self, samples: &mut VecDeque<i16>, in_channels: usize) {
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            if self.has_next {
                self.prev = self.next;
                self.has_next = Self::pop_frame(samples, in_channels, &mut self.next);
            } else {
                self.has_prev = false;
                self.phase = 0.0;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes signed samples using the supported little-endian wire format.
    fn pcm_bytes(samples: &[i16]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    #[test]
    fn queue_drops_oldest_complete_frames_when_capacity_is_reached() {
        let queue = BoundedPcmQueue::new(4, 2);
        queue.push_pcm(&pcm_bytes(&[1, 2, 3, 4]));
        queue.push_pcm(&pcm_bytes(&[5, 6]));
        let mut output = [0_i16; 4];

        queue.fill(&mut output);

        assert_eq!(output, [3, 4, 5, 6]);
    }

    #[test]
    fn queue_ignores_partial_frames_and_emits_silence_after_complete_audio() {
        let queue = BoundedPcmQueue::new(4, 2);
        queue.push_pcm(&pcm_bytes(&[10, -10, 3]));
        let mut output = [1_i16; 4];

        queue.fill(&mut output);

        assert_eq!(output, [10, -10, 0, 0]);
    }

    #[test]
    fn resampler_adapts_sample_rate_and_downmixes_stereo_to_mono() {
        let queue = BoundedPcmQueue::new(16, 2);
        queue.push_pcm(&pcm_bytes(&[0, 100, 100, 200, 200, 300]));
        let mut resampler = PcmResampler::new(24_000, 48_000, 1);
        let mut output = [0_i16; 4];

        queue.fill_resampled(&mut output, &mut resampler);

        // Input stereo averages are [50, 150, 250]; 2x upsampling interpolates midpoints.
        assert_eq!(output, [50, 100, 150, 200]);
    }
}
