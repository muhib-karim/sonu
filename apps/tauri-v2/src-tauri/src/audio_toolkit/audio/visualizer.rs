use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::sync::Arc;

const DB_MIN: f32 = -55.0;
const DB_MAX: f32 = -8.0;
const INV_DB_SPAN: f32 = 1.0 / (DB_MAX - DB_MIN);
const GAIN: f32 = 1.3;
const CURVE_POWER: f32 = 0.7;

pub struct AudioVisualiser {
    fft: Arc<dyn Fft<f32>>,
    /// True when `window_size` is even (>= 4) and we pack real samples into an
    /// `N/2`-point complex FFT with exact real-spectrum unpacking.
    packed_real: bool,
    twiddles: Vec<Complex32>,
    window: Vec<f32>,
    bucket_ranges: Vec<(usize, usize, f32)>,
    min_bin: usize,
    max_bin: usize,
    fft_input: Vec<Complex32>,
    fft_scratch: Vec<Complex32>,
    spectrum_power: Vec<f32>,
    noise_floor: Vec<f32>,
    buffer: Vec<f32>,
    window_size: usize,
    inv_window_size: f32,
    db_offset: f32,
    buckets: usize,
}

impl AudioVisualiser {
    pub fn new(
        sample_rate: u32,
        window_size: usize,
        buckets: usize,
        freq_min: f32,
        freq_max: f32,
    ) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let packed_real = window_size >= 4 && window_size.is_multiple_of(2);
        let fft_len = if packed_real {
            window_size / 2
        } else {
            window_size.max(1)
        };
        let fft = planner.plan_fft_forward(fft_len);
        let scratch_len = fft.get_inplace_scratch_len();

        let twiddles = if packed_real {
            let half = window_size / 2;
            (0..half)
                .map(|k| {
                    let angle = -2.0 * std::f32::consts::PI * k as f32 / window_size as f32;
                    Complex32::new(angle.cos(), angle.sin())
                })
                .collect()
        } else {
            Vec::new()
        };

        let inv_window_size = if window_size > 0 {
            1.0 / window_size as f32
        } else {
            0.0
        };
        let window: Vec<f32> = (0..window_size)
            .map(|i| 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 * inv_window_size).cos()))
            .collect();

        let nyquist = sample_rate as f32 * 0.5;
        let freq_min = freq_min.min(nyquist);
        let freq_max = freq_max.min(nyquist);
        let half_bins = window_size / 2;

        let mut bucket_ranges = Vec::with_capacity(buckets);
        let mut min_bin = half_bins;
        let mut max_bin = 0usize;

        for b in 0..buckets {
            let log_start = (b as f32 / buckets as f32).powi(2);
            let log_end = ((b + 1) as f32 / buckets as f32).powi(2);

            let start_hz = freq_min + (freq_max - freq_min) * log_start;
            let end_hz = freq_min + (freq_max - freq_min) * log_end;

            let start_bin = ((start_hz * window_size as f32) / sample_rate as f32) as usize;
            let mut end_bin = ((end_hz * window_size as f32) / sample_rate as f32) as usize;

            if end_bin <= start_bin {
                end_bin = start_bin + 1;
            }

            let start_bin = start_bin.min(half_bins);
            let end_bin = end_bin.min(half_bins);
            let inv_count = if end_bin > start_bin {
                min_bin = min_bin.min(start_bin);
                max_bin = max_bin.max(end_bin);
                1.0 / (end_bin - start_bin) as f32
            } else {
                0.0
            };

            bucket_ranges.push((start_bin, end_bin, inv_count));
        }

        if min_bin > max_bin {
            min_bin = 0;
            max_bin = 0;
        }

        let db_offset = if window_size > 0 {
            -20.0 * (window_size as f32).log10()
        } else {
            0.0
        };

        Self {
            fft,
            packed_real,
            twiddles,
            window,
            bucket_ranges,
            min_bin,
            max_bin,
            fft_input: vec![Complex32::new(0.0, 0.0); fft_len],
            fft_scratch: vec![Complex32::new(0.0, 0.0); scratch_len],
            spectrum_power: vec![0.0; half_bins],
            noise_floor: vec![-40.0; buckets],
            buffer: Vec::with_capacity(window_size * 2),
            window_size,
            inv_window_size,
            db_offset,
            buckets,
        }
    }

    #[inline]
    fn compute_buckets(&mut self, window_samples: &[f32]) -> Vec<f32> {
        // Remove DC component
        let mean = window_samples.iter().copied().sum::<f32>() * self.inv_window_size;

        if self.packed_real {
            let half = self.window_size / 2;
            for (k, dst) in self.fft_input.iter_mut().enumerate() {
                let even = (window_samples[2 * k] - mean) * self.window[2 * k];
                let odd = (window_samples[2 * k + 1] - mean) * self.window[2 * k + 1];
                *dst = Complex32::new(even, odd);
            }

            self.fft
                .process_with_scratch(&mut self.fft_input, &mut self.fft_scratch);

            // Unpack only the positive-frequency bins actually referenced by buckets.
            let lo = self.min_bin;
            let hi = self.max_bin.min(half);
            if lo == 0 && hi > 0 {
                let z0 = self.fft_input[0];
                let dc = z0.re + z0.im;
                self.spectrum_power[0] = dc * dc;
            }
            for k in lo.max(1)..hi {
                let zk = self.fft_input[k];
                let zmk = self.fft_input[half - k].conj();
                let even_k = Complex32::new(0.5 * (zk.re + zmk.re), 0.5 * (zk.im + zmk.im));
                let odd_k = Complex32::new(0.5 * (zk.im - zmk.im), -0.5 * (zk.re - zmk.re));
                let xk = even_k + self.twiddles[k] * odd_k;
                self.spectrum_power[k] = xk.norm_sqr();
            }
        } else {
            for (dst, (&sample, &w)) in self
                .fft_input
                .iter_mut()
                .zip(window_samples.iter().zip(self.window.iter()))
            {
                *dst = Complex32::new((sample - mean) * w, 0.0);
            }

            self.fft
                .process_with_scratch(&mut self.fft_input, &mut self.fft_scratch);

            for k in self.min_bin..self.max_bin.min(self.spectrum_power.len()) {
                self.spectrum_power[k] = self.fft_input[k].norm_sqr();
            }
        }

        let mut buckets = vec![0.0; self.buckets];

        for (bucket_idx, &(start_bin, end_bin, inv_count)) in self.bucket_ranges.iter().enumerate()
        {
            if start_bin >= end_bin || end_bin > self.spectrum_power.len() {
                continue;
            }

            let mut power_sum = 0.0f32;
            for &p in &self.spectrum_power[start_bin..end_bin] {
                power_sum += p;
            }

            let avg_power = power_sum * inv_count;

            let db = if avg_power > 1e-12 {
                10.0 * avg_power.log10() + self.db_offset
            } else {
                -80.0
            };

            if db < self.noise_floor[bucket_idx] + 10.0 {
                const NOISE_ALPHA: f32 = 0.001;
                self.noise_floor[bucket_idx] =
                    NOISE_ALPHA * db + (1.0 - NOISE_ALPHA) * self.noise_floor[bucket_idx];
            }

            let normalized = ((db - DB_MIN) * INV_DB_SPAN).clamp(0.0, 1.0);
            let scaled = normalized * GAIN;
            buckets[bucket_idx] = if scaled <= 0.0 {
                0.0
            } else if scaled >= 1.0 {
                1.0
            } else {
                scaled.powf(CURVE_POWER)
            };
        }

        if buckets.len() >= 3 {
            for i in 1..buckets.len() - 1 {
                buckets[i] = buckets[i] * 0.7 + buckets[i - 1] * 0.15 + buckets[i + 1] * 0.15;
            }
        }

        buckets
    }

    pub fn feed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        if self.window_size == 0 {
            return None;
        }

        // Zero-copy fast path when buffer is empty and caller delivered a full window
        if self.buffer.is_empty() && samples.len() >= self.window_size {
            return Some(self.compute_buckets(&samples[..self.window_size]));
        }

        self.buffer.extend_from_slice(samples);
        if self.buffer.len() < self.window_size {
            return None;
        }

        // Borrow window_samples via a split swap so compute_buckets can borrow &mut self
        let mut owned = std::mem::take(&mut self.buffer);
        let buckets = self.compute_buckets(&owned[..self.window_size]);
        owned.clear();
        self.buffer = owned;

        Some(buckets)
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
        self.noise_floor.fill(-40.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn silence_produces_zero_levels() {
        let mut viz = AudioVisualiser::new(48_000, 512, 16, 400.0, 4000.0);
        let silence = vec![0.0f32; 512];
        let Some(levels) = viz.feed(&silence) else {
            panic!("expected bucket levels for full window");
        };
        assert_eq!(levels.len(), 16);
        assert!(levels.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn tone_activates_expected_vocal_bucket_and_matches_full_complex_fft() {
        let sample_rate = 48_000u32;
        let window_size = 512usize;
        let signal: Vec<f32> = (0..window_size)
            .map(|i| 0.5 * (2.0 * PI * 1_000.0 * i as f32 / sample_rate as f32).sin())
            .collect();

        let mut packed = AudioVisualiser::new(sample_rate, window_size, 16, 400.0, 4000.0);
        let Some(packed_levels) = packed.feed(&signal) else {
            panic!("expected bucket levels");
        };

        let mean = signal.iter().copied().sum::<f32>() / window_size as f32;
        let mut reference_in: Vec<Complex32> = signal
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / window_size as f32).cos());
                Complex32::new((s - mean) * w, 0.0)
            })
            .collect();
        let mut planner = FftPlanner::<f32>::new();
        planner
            .plan_fft_forward(window_size)
            .process(&mut reference_in);

        let got_bins = &packed.spectrum_power[packed.min_bin..packed.max_bin];
        let ref_bins = &reference_in[packed.min_bin..packed.max_bin];
        for (offset, (&got, exp_ref)) in got_bins.iter().zip(ref_bins).enumerate() {
            let k = packed.min_bin + offset;
            let exp = exp_ref.norm_sqr();
            assert!(
                (got - exp).abs() < 1e-3,
                "bin {k} mismatch: packed={got}, reference={exp}"
            );
        }

        assert!(packed_levels.iter().copied().fold(0.0f32, f32::max) > 0.5);
    }

    #[test]
    fn small_bucket_counts_never_underflow_or_panic() {
        for buckets in [0usize, 1, 2] {
            let mut viz = AudioVisualiser::new(16_000, 256, buckets, 400.0, 4000.0);
            let frame = vec![0.25f32; 256];
            let Some(levels) = viz.feed(&frame) else {
                panic!("expected output for buckets={buckets}");
            };
            assert_eq!(levels.len(), buckets);
        }
    }
}
