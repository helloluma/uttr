//! Sends a recording through the same code a live dictation uses, at speaking pace.
//!
//!   ASSEMBLYAI_API_KEY=... cargo run --example transcribe -- clip.wav [speech_model | --batch] [--burst]
//!
//! --burst sends the whole clip at once and lets go at the same instant: the worst case of a
//! connection that opened late, with all the audio still unprocessed at AssemblyAI on release.
//!
//! The clip must be 16 kHz mono 16-bit, the format the microphone path produces.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use uttr_core::{audio, stt};

#[tokio::main]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let burst = args.iter().any(|arg| arg == "--burst");
    args.retain(|arg| arg != "--burst");
    let path = args.first().expect("usage: transcribe <clip.wav> [speech_model | --batch]");
    let key = std::env::var("ASSEMBLYAI_API_KEY").expect("set ASSEMBLYAI_API_KEY");
    let option = args.get(1).map(String::as_str);

    let mut reader = hound::WavReader::open(path).expect("open the clip");
    let spec = reader.spec();
    assert!(spec.sample_rate == 16_000 && spec.channels == 1 && spec.bits_per_sample == 16, "the clip must be 16 kHz mono 16-bit");
    let pcm: Vec<u8> = reader.samples::<i16>().flat_map(|s| s.expect("read the clip").to_le_bytes()).collect();

    if option == Some("--batch") {
        let started = Instant::now();
        let result = stt::transcribe_batch(audio::wav(&pcm), &key).await;
        println!("batch: {result:?}\ntook: {:.1} s", started.elapsed().as_secs_f32());
        return;
    }

    let updates = Arc::new(AtomicUsize::new(0));
    let counter = updates.clone();
    let session = stt::Session::start(&key, option, &[], move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    for chunk in pcm.chunks(1600) {
        session.send(chunk.to_vec()); // 50 ms of audio
        if !burst {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let released = Instant::now();
    let done = session.finish().await;
    println!("text: {}", done.text);
    println!(
        "key release to text: {} ms | live updates: {} | failed: {} | error: {:?}",
        released.elapsed().as_millis(), updates.load(Ordering::Relaxed), done.failed, done.error
    );
    // Lets the Terminate message reach AssemblyAI before the process exits.
    tokio::time::sleep(Duration::from_millis(500)).await;
}
