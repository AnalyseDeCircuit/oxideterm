// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::{AtomicBool, Ordering};

use cpal::{FromSample, Sample};
use crossbeam_queue::ArrayQueue;

const PCM_BYTES_PER_SAMPLE: usize = size_of::<i16>();
// Ignore +/-3 LSB idle dither (~-78 dBFS) so silent remote desktops do not claim AirPods.
const AUDIBLE_PCM_THRESHOLD: u16 = 4;

/// Returns whether little-endian 16-bit PCM bytes contain non-silent audio.
pub(crate) fn pcm_has_audible_signal(bytes: &[u8]) -> bool {
    // Reduce complete blocks without a per-sample branch. Keep the first block
    // small so ordinary non-silent packets can still exit immediately.
    let (blocks, tail) = bytes.as_chunks::<32>();
    for block in blocks {
        let mut peak = 0;
        for &sample in block.as_chunks::<PCM_BYTES_PER_SAMPLE>().0 {
            peak = peak.max(i16::from_le_bytes(sample).unsigned_abs());
        }
        if peak >= AUDIBLE_PCM_THRESHOLD {
            return true;
        }
    }
    tail.chunks_exact(PCM_BYTES_PER_SAMPLE).any(|chunk| {
        i16::from_le_bytes([chunk[0], chunk[1]]).unsigned_abs() >= AUDIBLE_PCM_THRESHOLD
    })
}

// One packet can contain hundreds of frames. Pack whole frames together without
// allocating on the normal mono/stereo/surround paths.
const BLOCK_SAMPLES: usize = 16;

#[derive(Debug)]
enum Samples {
    Inline([i16; BLOCK_SAMPLES], u8),
    Wide(Box<[i16]>),
}

#[derive(Debug)]
struct Block {
    first: usize,
    samples: Samples,
}

impl Block {
    fn samples(&self) -> &[i16] {
        match &self.samples {
            Samples::Inline(samples, n) => &samples[..usize::from(*n)],
            Samples::Wide(samples) => samples,
        }
    }
}

/// Only the device callback owns a partial block. Never put a suffix back at
/// the tail of the queue, where it could play after a newer packet.
#[derive(Default)]
pub(crate) struct PcmCursor {
    block: Option<Block>,
    index: usize,
}

impl PcmCursor {
    fn read(&mut self, queue: &BoundedPcmQueue, limit: usize) -> Option<&[i16]> {
        loop {
            if self.block.is_none() {
                self.block = Some(queue.frames.pop()?);
                self.index = 0;
            }
            let block = self.block.as_ref()?;
            // A partial block may straddle the latency ceiling. Trim only expired
            // whole frames, including when a callback spans several packets.
            let age = queue.tail.load(Ordering::Acquire).wrapping_sub(block.first);
            self.index = self.index.max(age.saturating_sub(queue.capacity_samples));
            if self.index < block.samples().len() {
                break;
            }
            self.block = None;
        }
        let samples = self.block.as_ref()?.samples();
        let start = self.index;
        self.index = (start + limit).min(samples.len());
        Some(&samples[start..self.index])
    }
}

/// Buffers complete PCM frames without waiting in producers or callbacks.
#[derive(Debug)]
pub(crate) struct BoundedPcmQueue {
    frames: ArrayQueue<Block>,
    tail: std::sync::atomic::AtomicUsize,
    capacity_samples: usize,
    channels: usize,
    reset_pending: AtomicBool,
}

impl BoundedPcmQueue {
    pub(crate) fn new(capacity_samples: usize, channels: usize) -> Self {
        let channels = channels.max(1);
        let aligned_capacity = capacity_samples - capacity_samples % channels;
        Self {
            // Even a stream of single-frame packets must fit the full duration.
            frames: ArrayQueue::new((aligned_capacity / channels).max(1)),
            tail: std::sync::atomic::AtomicUsize::new(0),
            capacity_samples: aligned_capacity,
            channels,
            reset_pending: AtomicBool::new(false),
        }
    }

    /// When the idle gate is open, detect sound while decoding instead of
    /// walking a silent packet twice. Discarded samples still affect routing.
    pub(crate) fn push_pcm(&self, bytes: &[u8], detect: bool) -> bool {
        let stride = self.channels * PCM_BYTES_PER_SAMPLE;
        let end = bytes.len() - bytes.len() % stride;
        let start = end.saturating_sub(self.capacity_samples * PCM_BYTES_PER_SAMPLE);
        let mut audible = detect
            && (pcm_has_audible_signal(&bytes[..start]) || pcm_has_audible_signal(&bytes[end..]));
        let block_bytes = (BLOCK_SAMPLES / self.channels).max(1) * stride;
        let mut first = self
            .tail
            .fetch_add((end - start) / PCM_BYTES_PER_SAMPLE, Ordering::AcqRel);
        for chunk in bytes[start..end].chunks(block_bytes) {
            let words = chunk.as_chunks::<PCM_BYTES_PER_SAMPLE>().0;
            let samples = if words.len() <= BLOCK_SAMPLES {
                let mut block = [0; BLOCK_SAMPLES];
                for (out, &word) in block.iter_mut().zip(words) {
                    *out = i16::from_le_bytes(word);
                }
                if detect && !audible {
                    audible = block.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)
                        >= AUDIBLE_PCM_THRESHOLD;
                }
                Samples::Inline(block, words.len() as u8)
            } else {
                let wide: Box<[i16]> = words.iter().copied().map(i16::from_le_bytes).collect();
                audible |= detect
                    && !audible
                    && wide
                        .iter()
                        .any(|v| v.unsigned_abs() >= AUDIBLE_PCM_THRESHOLD);
                Samples::Wide(wide)
            };
            self.frames.force_push(Block { first, samples });
            first = first.wrapping_add(words.len());
        }
        audible
    }

    pub(crate) fn fill<T>(&self, output: &mut [T], cursor: &mut PcmCursor)
    where
        T: Sample + FromSample<i16>,
    {
        if self.reset_pending.swap(false, Ordering::Acquire) {
            *cursor = PcmCursor::default();
        }
        let mut remaining = output;
        while !remaining.is_empty() {
            let frames = remaining.len().div_ceil(self.channels);
            let Some(samples) = cursor.read(self, frames * self.channels) else {
                remaining.fill(T::from_sample(0));
                break;
            };
            let count = samples.len().min(remaining.len());
            for (out, &sample) in remaining[..count].iter_mut().zip(samples) {
                *out = T::from_sample(sample);
            }
            remaining = &mut remaining[count..];
        }
    }

    /// Fills the callback when sample rate or channel counts differ.
    pub(crate) fn fill_resampled<T>(&self, output: &mut [T], resampler: &mut PcmResampler)
    where
        T: Sample + FromSample<i16>,
    {
        if self.reset_pending.swap(false, Ordering::Acquire) {
            resampler.reset();
        }
        let out_channels = resampler.output_channels;
        let in_channels = self.channels;
        for out_frame in output.chunks_exact_mut(out_channels) {
            if !resampler.ensure_frames(self) {
                for sample in out_frame {
                    *sample = T::from_sample(0);
                }
                continue;
            }
            resampler.write_interpolated_frame(out_frame, in_channels);
            resampler.advance(self);
        }
    }

    /// Clears pending frames and schedules a resampler reset on the next callback.
    pub(crate) fn clear(&self) {
        while self.frames.pop().is_some() {}
        self.reset_pending.store(true, Ordering::Release);
    }
}

const MAX_RESAMPLER_CHANNELS: usize = 8;

/// Allocation-free linear resampler and channel adapter for the output callback.
pub(crate) struct PcmResampler {
    cursor: PcmCursor,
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
            cursor: PcmCursor::default(),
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
        self.cursor = PcmCursor::default();
        self.phase = 0.0;
        self.prev = [0; MAX_RESAMPLER_CHANNELS];
        self.next = [0; MAX_RESAMPLER_CHANNELS];
        self.has_prev = false;
        self.has_next = false;
    }

    fn pop_frame(cursor: &mut PcmCursor, queue: &BoundedPcmQueue, dst: &mut [i16]) -> bool {
        let Some(frame) = cursor.read(queue, queue.channels) else {
            return false;
        };
        let count = frame.len().min(dst.len());
        dst[..count].copy_from_slice(&frame[..count]);
        true
    }

    fn ensure_frames(&mut self, queue: &BoundedPcmQueue) -> bool {
        if !self.has_prev {
            if !Self::pop_frame(&mut self.cursor, queue, &mut self.prev) {
                return false;
            }
            self.has_prev = true;
        }
        if !self.has_next {
            if Self::pop_frame(&mut self.cursor, queue, &mut self.next) {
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
        let used_in = in_channels.clamp(1, MAX_RESAMPLER_CHANNELS);
        let interpolate = |ch: usize| {
            let a = f64::from(self.prev[ch]);
            let b = f64::from(self.next[ch]);
            // The phase is in [0, 1), so interpolation stays between two i16 samples.
            (a + (b - a) * frac).round() as i16
        };

        if self.output_channels == 1 && used_in >= 2 {
            let avg = ((i32::from(interpolate(0)) + i32::from(interpolate(1))) / 2) as i16;
            out_frame[0] = T::from_sample(avg);
        } else if used_in == 1 {
            let pcm = interpolate(0);
            for sample in out_frame {
                *sample = T::from_sample(pcm);
            }
        } else if used_in == 2
            && let [left, right] = out_frame
        {
            *left = T::from_sample(interpolate(0));
            *right = T::from_sample(interpolate(1));
        } else {
            let count = used_in.min(out_frame.len());
            for (ch, sample) in out_frame[..count].iter_mut().enumerate() {
                *sample = T::from_sample(interpolate(ch));
            }
            out_frame[count..].fill(T::from_sample(0));
        }
    }

    fn advance(&mut self, queue: &BoundedPcmQueue) {
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            if self.has_next {
                self.prev = self.next;
                self.has_next = Self::pop_frame(&mut self.cursor, queue, &mut self.next);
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
        queue.push_pcm(&pcm_bytes(&[1, 2, 3, 4]), false);
        queue.push_pcm(&pcm_bytes(&[5, 6]), false);
        let mut output = [0_i16; 4];

        let mut cursor = PcmCursor::default();
        queue.fill(&mut output, &mut cursor);

        assert_eq!(output, [3, 4, 5, 6]);
        queue.push_pcm(&pcm_bytes(&[7, 8, 9, 10]), false);
        queue.fill(&mut output[..2], &mut cursor);
        assert_eq!(&output[..2], &[7, 8]);
        queue.push_pcm(&pcm_bytes(&[11, 12]), false);
        queue.fill(&mut output, &mut cursor);
        assert_eq!(output, [9, 10, 11, 12]);
        queue.push_pcm(&pcm_bytes(&[13, 14, 15, 16]), false);
        queue.fill(&mut output[..2], &mut cursor);
        queue.clear();
        queue.fill(&mut output, &mut cursor);
        assert_eq!(output, [0; 4]);
    }

    #[test]
    fn queue_ignores_partial_frames_and_emits_silence_after_complete_audio() {
        let queue = BoundedPcmQueue::new(4, 2);
        assert!(queue.push_pcm(&pcm_bytes(&[10, -10, 3]), true));
        let mut output = [1_i16; 4];

        queue.fill(&mut output, &mut PcmCursor::default());

        assert_eq!(output, [10, -10, 0, 0]);
        assert!(!queue.push_pcm(&pcm_bytes(&[3, -3, 0, 0]), true));
        assert!(queue.push_pcm(&pcm_bytes(&[i16::MIN, 0, 0, 0, 0, 0]), true));
        assert!(queue.push_pcm(&pcm_bytes(&[0, 0, 4]), true));
    }

    #[test]
    fn resampler_adapts_sample_rate_and_downmixes_stereo_to_mono() {
        let queue = BoundedPcmQueue::new(16, 2);
        queue.push_pcm(&pcm_bytes(&[0, 100, 100, 200, 200, 300]), false);
        let mut resampler = PcmResampler::new(24_000, 48_000, 1);
        let mut output = [0_i16; 4];

        queue.fill_resampled(&mut output, &mut resampler);

        // Input stereo averages are [50, 150, 250]; 2x upsampling interpolates midpoints.
        assert_eq!(output, [50, 100, 150, 200]);
        queue.clear();
        queue.push_pcm(&pcm_bytes(&[600, 800, 800, 1000]), false);
        queue.fill_resampled(&mut output, &mut resampler);
        assert_eq!(output, [700, 800, 900, 900]);

        let mut stereo = PcmResampler::new(24_000, 48_000, 2);
        queue.clear();
        queue.push_pcm(&pcm_bytes(&[i16::MIN, 1, i16::MAX, 2]), false);
        queue.fill_resampled(&mut output, &mut stereo);
        assert_eq!(output, [i16::MIN, 1, -1, 2]);
    }
}
