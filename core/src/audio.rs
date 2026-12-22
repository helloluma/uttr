use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

const SPEECH_RATE: usize = 16_000;
const CHUNK: usize = 1024;

/// Turns microphone audio (any sample rate, any number of channels) into the
/// 16 kHz mono 16-bit PCM that AssemblyAI takes.
pub struct ToSpeechFormat {
    channels: usize,
    resampler: Option<Fft<f32>>,
    pending: Vec<f32>,
    resampled: Vec<f32>,
}

impl ToSpeechFormat {
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, String> {
        if sample_rate == 0 || channels == 0 {
            return Err("the microphone reports no audio format".into());
        }
        let resampler = if sample_rate as usize == SPEECH_RATE {
            None
        } else {
            Some(Fft::new(sample_rate as usize, SPEECH_RATE, CHUNK, 1, FixedSync::Input).map_err(|e| e.to_string())?)
        };
        let room = resampler.as_ref().map_or(0, |r| r.output_frames_max());
        Ok(Self { channels: channels as usize, resampler, pending: Vec::new(), resampled: vec![0.0; room] })
    }

    /// Interleaved frames in, PCM bytes out. May return nothing until enough audio has arrived.
    pub fn push(&mut self, frames: &[f32]) -> Vec<u8> {
        // Channel 0 only: an audio interface with many inputs would average the voice into silence.
        self.pending.extend(frames.iter().step_by(self.channels));
        let Some(resampler) = self.resampler.as_mut() else {
            return to_pcm(&std::mem::take(&mut self.pending));
        };
        let mut pcm = Vec::new();
        while self.pending.len() >= resampler.input_frames_next() {
            let take = resampler.input_frames_next();
            let room = self.resampled.len();
            let input = InterleavedSlice::new(&self.pending[..take], 1, take).expect("one channel, exact length");
            let mut output = InterleavedSlice::new_mut(&mut self.resampled, 1, room).expect("one channel, exact length");
            let Ok((_, written)) = resampler.process_into_buffer(&input, &mut output, None) else { break };
            self.pending.drain(..take);
            pcm.extend(to_pcm(&self.resampled[..written]));
        }
        pcm
    }

    /// Call once at the end: pushes out the last few milliseconds still inside the resampler.
    pub fn flush(&mut self) -> Vec<u8> {
        if self.resampler.is_none() {
            return Vec::new();
        }
        self.push(&vec![0.0; 2 * CHUNK * self.channels])
    }
}

fn to_pcm(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()
}

/// Wraps raw 16 kHz mono 16-bit PCM in a WAV container, for the batch fallback.
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let (rate, channels, bits) = (16_000u32, 1u16, 16u16);
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * bits as u32 / 8).to_le_bytes());
    out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::ToSpeechFormat;

    fn tone(hz: f32, rate: u32, channels: usize, seconds: f32) -> Vec<f32> {
        let frames = (rate as f32 * seconds) as usize;
        (0..frames * channels)
            .map(|i| if i % channels == 0 { 0.5 * (std::f32::consts::TAU * hz * (i / channels) as f32 / rate as f32).sin() } else { 0.0 })
            .collect()
    }

    fn samples(pcm: &[u8]) -> Vec<i16> {
        pcm.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    fn rms(s: &[i16]) -> f32 {
        (s.iter().map(|&v| (v as f32).powi(2)).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Feeds the audio in small, uneven pieces, the way a microphone callback does.
    fn convert(input: &[f32], rate: u32, channels: u16) -> Vec<i16> {
        let mut converter = ToSpeechFormat::new(rate, channels).unwrap();
        let mut pcm = Vec::new();
        for piece in input.chunks(441 * channels as usize) {
            pcm.extend(converter.push(piece));
        }
        pcm.extend(converter.flush());
        samples(&pcm)
    }

    #[test]
    fn a_48k_stereo_voice_tone_arrives_as_16k_mono() {
        let out = convert(&tone(1000.0, 48_000, 2, 1.0), 48_000, 2);
        assert!((out.len() as i32 - 16_000).abs() < 1_500, "one second in, about one second out, got {}", out.len());
        let middle = &out[4_000..12_000];
        // 0.5 amplitude sine has an RMS of 0.354 of full scale.
        assert!((rms(middle) / 32767.0 - 0.354).abs() < 0.02, "level kept, got {}", rms(middle) / 32767.0);
        let crossings = middle.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((crossings as i32 - 1000).abs() < 20, "still a 1 kHz tone, got {crossings} crossings in half a second");
    }

    #[test]
    fn sound_above_what_16k_can_carry_is_removed_not_folded_into_the_voice() {
        let out = convert(&tone(12_000.0, 48_000, 1, 1.0), 48_000, 1);
        assert!(rms(&out[4_000..12_000]) / 32767.0 < 0.01);
    }

    #[test]
    fn a_microphone_already_at_16k_passes_straight_through() {
        let out = convert(&tone(440.0, 16_000, 1, 0.5), 16_000, 1);
        assert_eq!(out.len(), 8_000);
    }

    #[test]
    fn a_44_1k_microphone_works_too() {
        let out = convert(&tone(1000.0, 44_100, 1, 1.0), 44_100, 1);
        assert!((out.len() as i32 - 16_000).abs() < 1_500, "got {}", out.len());
    }

    #[test]
    fn wav_header_describes_the_audio() {
        let w = super::wav(&[0u8; 3200]);
        assert_eq!(w.len(), 44 + 3200);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 3200);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 32_000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 3200);
    }
}
