//! The default microphone, delivered as 16 kHz mono 16-bit PCM.

use std::sync::mpsc;
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use uttr_core::audio::ToSpeechFormat;

pub struct Mic {
    stream: cpal::Stream,
    worker: JoinHandle<()>,
}

/// Starts recording. `on_pcm` runs on its own thread, never inside the audio callback.
pub fn start(mut on_pcm: impl FnMut(Vec<u8>) + Send + 'static) -> Result<Mic, String> {
    let device = cpal::default_host().default_input_device().ok_or("no microphone found")?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let mut converter = ToSpeechFormat::new(config.sample_rate(), config.channels())?;

    let (raw, frames) = mpsc::channel::<Vec<f32>>();
    let worker = std::thread::spawn(move || {
        for chunk in frames {
            let pcm = converter.push(&chunk);
            if !pcm.is_empty() {
                on_pcm(pcm);
            }
        }
        // The channel closes when the stream is dropped: hand over what is left.
        let tail = converter.flush();
        if !tail.is_empty() {
            on_pcm(tail);
        }
    });

    let failed = |e: cpal::Error| eprintln!("microphone: {e}");
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            config.into(),
            move |data: &[f32], _: &_| {
                let _ = raw.send(data.to_vec());
            },
            failed,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config.into(),
            move |data: &[i16], _: &_| {
                let _ = raw.send(data.iter().map(|&s| s as f32 / 32768.0).collect());
            },
            failed,
            None,
        ),
        other => return Err(format!("this microphone's sample format is not supported yet: {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Mic { stream, worker })
}

impl Mic {
    /// Stops recording and returns once every last piece of audio has been delivered.
    pub fn stop(self) {
        drop(self.stream);
        let _ = self.worker.join();
    }
}
