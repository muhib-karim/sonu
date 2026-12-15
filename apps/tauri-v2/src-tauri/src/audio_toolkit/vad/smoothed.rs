use super::{VadFrame, VoiceActivityDetector};
use anyhow::Result;

pub struct SmoothedVad {
    inner_vad: Box<dyn VoiceActivityDetector>,
    hangover_frames: usize,
    onset_frames: usize,

    /// Fixed-capacity circular ring of recycled frame slots (`prefill_frames + 1`).
    /// Overwriting slots in-place eliminates per-frame `Vec<f32>` heap churn on
    /// the real-time 30 ms VAD hot path.
    ring: Vec<Vec<f32>>,
    ring_head: usize,
    ring_len: usize,

    hangover_counter: usize,
    onset_counter: usize,
    in_speech: bool,

    temp_out: Vec<f32>,
}

impl SmoothedVad {
    pub fn new(
        inner_vad: Box<dyn VoiceActivityDetector>,
        prefill_frames: usize,
        hangover_frames: usize,
        onset_frames: usize,
    ) -> Self {
        let ring_cap = prefill_frames.saturating_add(1);
        let ring = (0..ring_cap).map(|_| Vec::new()).collect();
        Self {
            inner_vad,
            hangover_frames,
            onset_frames,
            ring,
            ring_head: 0,
            ring_len: 0,
            hangover_counter: 0,
            onset_counter: 0,
            in_speech: false,
            temp_out: Vec::new(),
        }
    }

    #[inline]
    fn push_ring(&mut self, frame: &[f32]) {
        let cap = self.ring.len();
        if cap == 0 {
            return;
        }
        let write_idx = if self.ring_len < cap {
            let idx = (self.ring_head + self.ring_len) % cap;
            self.ring_len += 1;
            idx
        } else {
            let idx = self.ring_head;
            self.ring_head = (self.ring_head + 1) % cap;
            idx
        };
        let slot = &mut self.ring[write_idx];
        slot.clear();
        slot.extend_from_slice(frame);
    }
}

impl VoiceActivityDetector for SmoothedVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>> {
        // 1. Buffer every incoming frame for possible pre-roll (zero alloc in steady state)
        self.push_ring(frame);

        // 2. Delegate to the wrapped boolean VAD
        let is_voice = self.inner_vad.is_voice(frame)?;

        match (self.in_speech, is_voice) {
            // Potential start of speech - need to accumulate onset frames
            (false, true) => {
                self.onset_counter += 1;
                if self.onset_counter >= self.onset_frames {
                    // We have enough consecutive voice frames to trigger speech
                    self.in_speech = true;
                    self.hangover_counter = self.hangover_frames;
                    self.onset_counter = 0;

                    // Collect prefill + current frame in chronological order
                    self.temp_out.clear();
                    let cap = self.ring.len();
                    for offset in 0..self.ring_len {
                        let idx = (self.ring_head + offset) % cap;
                        self.temp_out.extend_from_slice(&self.ring[idx]);
                    }
                    Ok(VadFrame::Speech(&self.temp_out))
                } else {
                    Ok(VadFrame::Noise)
                }
            }

            // Ongoing Speech
            (true, true) => {
                self.hangover_counter = self.hangover_frames;
                Ok(VadFrame::Speech(frame))
            }

            // End of Speech or interruption during onset phase
            (true, false) => {
                if self.hangover_counter > 0 {
                    self.hangover_counter -= 1;
                    Ok(VadFrame::Speech(frame))
                } else {
                    self.in_speech = false;
                    Ok(VadFrame::Noise)
                }
            }

            // Silence or broken onset sequence
            (false, false) => {
                self.onset_counter = 0;
                Ok(VadFrame::Noise)
            }
        }
    }

    fn reset(&mut self) {
        // Keep allocated slot capacities across recordings to remain allocation-free
        self.ring_head = 0;
        self.ring_len = 0;
        self.hangover_counter = 0;
        self.onset_counter = 0;
        self.in_speech = false;
        self.temp_out.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Inner VAD that replays a fixed script of voice / no-voice decisions,
    /// so the smoothing logic can be tested without a model.
    struct Scripted(VecDeque<bool>);

    impl VoiceActivityDetector for Scripted {
        fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>> {
            if self.0.pop_front().unwrap_or(false) {
                Ok(VadFrame::Speech(frame))
            } else {
                Ok(VadFrame::Noise)
            }
        }
    }

    fn run(vad: &mut SmoothedVad, frames: usize, first: usize) -> Result<Vec<Option<Vec<f32>>>> {
        let mut out = Vec::with_capacity(frames);
        for i in first..first + frames {
            let frame = vec![i as f32; 2];
            let decision = match vad.push_frame(&frame)? {
                VadFrame::Speech(samples) => Some(samples.to_vec()),
                VadFrame::Noise => None,
            };
            out.push(decision);
        }
        Ok(out)
    }

    fn smoothed(script: &[bool], prefill: usize, hangover: usize, onset: usize) -> SmoothedVad {
        let inner = Scripted(script.iter().copied().collect());
        SmoothedVad::new(Box::new(inner), prefill, hangover, onset)
    }

    #[test]
    fn speech_starts_only_after_onset_frames_and_includes_prefill() -> Result<()> {
        let script = [true, false, true, true, true];
        let mut vad = smoothed(&script, 1, 0, 2);

        let out = run(&mut vad, script.len(), 0)?;

        assert_eq!(
            out,
            vec![
                None,
                None,
                None,
                Some(vec![2.0, 2.0, 3.0, 3.0]),
                Some(vec![4.0, 4.0]),
            ]
        );
        Ok(())
    }

    #[test]
    fn hangover_keeps_short_pauses_inside_speech() -> Result<()> {
        let script = [true, false, false, false, true];
        let mut vad = smoothed(&script, 0, 2, 1);

        let out = run(&mut vad, script.len(), 0)?;

        assert_eq!(
            out,
            vec![
                Some(vec![0.0, 0.0]),
                Some(vec![1.0, 1.0]),
                Some(vec![2.0, 2.0]),
                None,
                Some(vec![4.0, 4.0]),
            ]
        );
        Ok(())
    }

    #[test]
    fn prefill_is_capped_by_frames_seen_so_far() -> Result<()> {
        let mut vad = smoothed(&[true], 3, 0, 1);
        let out = run(&mut vad, 1, 0)?;
        assert_eq!(out, vec![Some(vec![0.0, 0.0])]);
        Ok(())
    }

    #[test]
    fn prefill_keeps_only_the_most_recent_frames() -> Result<()> {
        let script = [false, false, false, false, true];
        let mut vad = smoothed(&script, 2, 0, 1);

        let out = run(&mut vad, script.len(), 0)?;

        assert_eq!(out[4], Some(vec![2.0, 2.0, 3.0, 3.0, 4.0, 4.0]));
        Ok(())
    }

    #[test]
    fn reset_clears_onset_progress_and_speech_state() -> Result<()> {
        let script = [true, true, true, true];
        let mut vad = smoothed(&script, 0, 5, 2);

        let before = run(&mut vad, 2, 0)?;
        assert_eq!(before[1], Some(vec![1.0, 1.0]));

        vad.reset();

        let after = run(&mut vad, 1, 2)?;
        assert_eq!(after, vec![None]);
        Ok(())
    }

    #[test]
    fn ring_wraparound_preserves_exact_chronological_prefill_order() -> Result<()> {
        // 10 silence frames followed by 1 voiced frame with prefill = 3
        let mut script = vec![false; 10];
        script.push(true);
        let mut vad = smoothed(&script, 3, 0, 1);

        let out = run(&mut vad, script.len(), 0)?;
        assert_eq!(
            out[10],
            Some(vec![7.0, 7.0, 8.0, 8.0, 9.0, 9.0, 10.0, 10.0])
        );
        Ok(())
    }
}
