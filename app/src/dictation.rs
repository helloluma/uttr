//! The loop: the hold key going down starts the microphone and a live session,
//! letting go ends them, and the text is pasted into the app in front.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use handy_keys::{BlockingHotkeys, Hotkey, KeyboardListener};
use tokio::runtime::{Handle, Runtime};
use uttr_core::{audio, stt};

use crate::hold::Step;
use crate::{hold, mic, paste, store, system, Shell};

/// AssemblyAI's streaming model for dictation. Named here because the default
/// differs between accounts and can be a costlier one.
const SPEECH_MODEL: &str = "assemblyai-stt-3-7-realtime";

const READY: &str = "Ready. Hold the key and talk.";

/// A hold whose loudest moment stayed under this (on the pill's 0 to 1 scale) was silence:
/// a muted or switched-off microphone, not a quiet voice.
const MUTED_BELOW: f32 = 0.02;

/// No dictation is this long: by now the key's release has been missed.
const LONGEST_HOLD: Duration = Duration::from_secs(600);

/// Under 0.3 s of audio (16 kHz, 16-bit) is a tap, not a dictation.
const TAP_BYTES: usize = 9_600;

/// The pill is told the microphone's level about 30 times a second.
const LEVEL_EVERY: Duration = Duration::from_millis(33);

/// One hold: its live session and the same audio, kept for the upload if the live route fails.
struct Take {
    session: Arc<stt::Session>,
    recording: Arc<Mutex<Vec<u8>>>,
    /// True while the key is down: only then do this hold's words belong on the pill.
    held: Arc<AtomicBool>,
    /// The key this hold started with, for the upload if the live route fails.
    key: String,
    /// The app that was in front when the hold began.
    app: Option<String>,
    /// The loudest the microphone got, in thousandths of the pill's scale.
    loudest: Arc<AtomicU32>,
}

/// How loud a piece of 16-bit audio is, 0 to 1, for the pill. The gain is the one the pill's
/// glow uses on a live microphone (5 x its sensitivity of 3.1), so ordinary speech fills it.
fn level(pcm: &[u8]) -> f32 {
    (loudness(pcm) * 15.5).min(1.0)
}

/// The plain loudness of a piece of 16-bit audio: 0 for silence, 1 for the most a sample can hold.
fn loudness(pcm: &[u8]) -> f32 {
    let (sum, count) = pcm
        .chunks_exact(2)
        .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
        .fold((0.0, 0), |(sum, count), sample| (sum + sample * sample, count + 1));
    if count == 0 {
        return 0.0;
    }
    (sum / count as f32).sqrt()
}

/// Under this the loudest a hold has been counts as the room, not a voice, and is not stretched to fill the pill.
const ROOM: f32 = 0.002;

/// How loud this moment is against the loudest the hold has been, 0 to 1: the pill moves as much
/// for a microphone set quiet as for one set loud. The loudest fades slowly, so one cough does not
/// flatten the rest of the hold. The square root is loudness the way it is heard.
fn against_loudest(now: f32, loudest: &mut f32) -> f32 {
    *loudest = (*loudest * 0.999).max(now).max(ROOM);
    (now / *loudest).sqrt()
}

pub fn api_key(data: &Path) -> Option<String> {
    std::env::var("ASSEMBLYAI_API_KEY")
        .ok()
        .or_else(|| crate::read(&data.join("keys.json"))["assemblyai"].as_str().map(str::to_string))
        .filter(|key| !key.trim().is_empty())
}

pub fn run(shell: Shell, data: PathBuf, hold: Arc<Mutex<Hotkey>>, hearing: Arc<Mutex<Instant>>) {
    #[cfg(target_os = "macos")]
    wait_for_accessibility(&shell);
    // Esc during a hold cancels the dictation and goes no further: in a terminal it would also stop what is running.
    // A hold key that is a typing key goes no further either (see `hold::held_back`).
    let held_back = BlockingHotkeys::default();
    let keys = match KeyboardListener::new_with_blocking(held_back.clone()) {
        Ok(keys) => keys,
        Err(e) => return shell.notice("uttr can't see the keyboard", &e.to_string(), None),
    };
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return shell.say(&format!("Could not start: {e}")),
    };
    let _in_runtime = runtime.enter();

    // Texts are fetched and pasted one at a time, in order, off this thread: the next hold never waits on the last.
    let (finished, takes) = mpsc::channel::<Take>();
    {
        let (shell, data, runtime) = (shell.clone(), data.clone(), runtime.handle().clone());
        std::thread::spawn(move || {
            for take in takes {
                deliver(take, &runtime, &shell, &data);
                shell.delivered();
            }
        });
    }

    shell.say(if api_key(&data).is_some() { READY } else { "Add your AssemblyAI key to begin" });
    let mut live: Option<(mic::Mic, Take, Instant)> = None;
    let mut pressed = hold::Pressed::default();
    loop {
        let hold = *hold.lock().unwrap();
        // While the window is hearing a new hold key, the one in use reaches the window too and starts nothing.
        let hearing = live.is_none() && *hearing.lock().unwrap() > Instant::now();
        *held_back.lock().unwrap() = if hearing { Default::default() } else { hold::held_back(hold, live.is_some(), &pressed) };
        let what = match keys.recv_timeout(Duration::from_secs(1)) {
            Ok(event) if paste::is_ours(&event) => continue,
            Ok(event) => hold::next(hold, live.is_some(), &mut pressed, &event).filter(|step| !(hearing && *step == Step::Start)),
            Err(handy_keys::Error::Timeout) => live.as_ref().filter(|(_, _, since)| since.elapsed() > LONGEST_HOLD).map(|_| Step::End),
            Err(_) => break,
        };
        match what {
            Some(Step::Start) => {
                // Read at every hold, so a key saved in the window a moment ago is the one used.
                let Some(api_key) = api_key(&data) else {
                    shell.notice("uttr isn't set up yet", "Add your AssemblyAI key so uttr can type what you say.", Some(("Open setup", "home")));
                    continue;
                };
                let held = Arc::new(AtomicBool::new(true));
                let (pill, showing) = (shell.clone(), held.clone());
                let take = Take {
                    session: Arc::new(stt::Session::start(&api_key, Some(SPEECH_MODEL), &[], move |text| {
                        if showing.load(Ordering::Relaxed) {
                            pill.words(text);
                        }
                    })),
                    recording: Arc::default(),
                    held,
                    key: api_key,
                    app: system::front_app(),
                    loudest: Arc::default(),
                };
                let (to_session, kept, pill, loudest) = (take.session.clone(), take.recording.clone(), shell.clone(), take.loudest.clone());
                let (mut shown, mut loudest_voice) = (Instant::now(), 0.0);
                match mic::start(move |pcm| {
                    loudest.fetch_max((level(&pcm) * 1000.0) as u32, Ordering::Relaxed);
                    let voice = against_loudest(loudness(&pcm), &mut loudest_voice);
                    if shown.elapsed() >= LEVEL_EVERY {
                        shown = Instant::now();
                        pill.level(voice);
                    }
                    kept.lock().unwrap().extend_from_slice(&pcm);
                    to_session.send(pcm);
                }) {
                    Ok(mic) => {
                        live = Some((mic, take, Instant::now()));
                        shell.listening(true);
                    }
                    Err(e) => shell.notice("Microphone error", &e, Some(("Sound settings", "sound"))),
                }
            }
            Some(Step::End) => {
                let Some((mic, take, _)) = live.take() else { continue };
                mic.stop();
                take.held.store(false, Ordering::Relaxed);
                let spoken = take.recording.lock().unwrap().len() >= TAP_BYTES;
                // Counted before the hold ends, so the pill goes from listening to working, never through rest.
                if spoken {
                    shell.queued();
                }
                shell.listening(false);
                if spoken {
                    let _ = finished.send(take);
                }
            }
            Some(Step::Cancel) => {
                if let Some((mic, take, _)) = live.take() {
                    take.held.store(false, Ordering::Relaxed);
                    mic.stop();
                    shell.listening(false);
                }
            }
            _ => {}
        }
    }
}

fn deliver(take: Take, runtime: &Handle, shell: &Shell, data: &Path) {
    // 16 kHz, 16-bit: 32,000 bytes a second.
    let seconds = take.recording.lock().unwrap().len() as f64 / 32_000.0;
    let done = runtime.block_on(take.session.finish());
    let mut trouble = None;
    let text = if done.failed {
        eprintln!("live connection: {}. Sending the recording instead.", done.error.unwrap_or_default());
        let pcm = std::mem::take(&mut *take.recording.lock().unwrap());
        match runtime.block_on(stt::transcribe_batch(audio::wav(&pcm), &take.key)) {
            Ok(text) => text,
            Err(e) => {
                // Both routes failed: keep the audio so what was said is not lost, and say what AssemblyAI said.
                let kept = match keep(data, &pcm) {
                    Ok(path) => {
                        eprintln!("AssemblyAI: {e}. Recording kept at {}", path.display());
                        "Recording kept."
                    }
                    Err(io) => {
                        eprintln!("AssemblyAI: {e}. The recording could not be kept: {io}");
                        "The recording could not be kept."
                    }
                };
                let why: String = e.trim_end_matches('.').chars().take(80).collect();
                trouble = Some(format!("{why}. {kept}"));
                // What the live connection did hear is still worth typing.
                done.text
            }
        }
    } else {
        done.text
    };
    if text.is_empty() {
        return match trouble {
            Some(why) => shell.notice("AssemblyAI couldn't transcribe that", &why, None),
            // Silence. An app the system has not let near the microphone is handed exactly that.
            None if (take.loudest.load(Ordering::Relaxed) as f32) < MUTED_BELOW * 1000.0 => match system::microphone() {
                Some("denied") => shell.notice("uttr can't use the microphone", "It is switched off for uttr in System Settings.", Some(("Open settings", "microphone"))),
                Some("ask") => shell.notice("Allow the microphone", "macOS is asking whether uttr may listen. Choose Allow, then hold the key again.", None),
                _ => shell.notice("Is your microphone muted?", "uttr didn't pick up any sound.", Some(("Sound settings", "sound"))),
            },
            None => shell.notice("Didn't catch that", "There was sound, but it didn't come through as words. Try again a little closer to the microphone.", None),
        };
    }
    // Saved before it is typed: if the paste lands nowhere, the words are still in the history.
    let (at, day) = store::now();
    if let Err(e) = store::record(data, &text, seconds, take.app.as_deref(), at, &day) {
        eprintln!("history: {e}");
    }
    shell.changed();
    match (paste::paste(&text), trouble) {
        (Ok(()), None) => shell.say(READY),
        (Ok(()), Some(why)) => shell.notice("AssemblyAI couldn't finish that one", &format!("What it heard live was typed. {why}"), None),
        (Err(e), _) => shell.notice("Couldn't paste", &format!("{e}. Your words are saved in History."), Some(("Open history", "history"))),
    }
}

fn keep(data: &Path, pcm: &[u8]) -> std::io::Result<PathBuf> {
    let folder = data.join("unsent");
    std::fs::create_dir_all(&folder)?;
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let path = folder.join(format!("{seconds}.wav"));
    std::fs::write(&path, audio::wav(pcm))?;
    Ok(path)
}

/// macOS only lets an app see the hold key and send the paste once it is switched on under
/// Accessibility. Asks once, in macOS's own dialog, then waits: no restart needed.
#[cfg(target_os = "macos")]
fn wait_for_accessibility(shell: &Shell) {
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::CFString;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    }

    if handy_keys::check_accessibility() {
        return;
    }
    let ask = CFDictionary::from_CFType_pairs(&[(CFString::new("AXTrustedCheckOptionPrompt"), CFBoolean::true_value())]);
    unsafe { AXIsProcessTrustedWithOptions(ask.as_concrete_TypeRef()) };
    shell.say("Turn on uttr under Accessibility to begin");
    while !handy_keys::check_accessibility() {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn level_is_zero_for_silence_and_full_for_loud_audio() {
        assert_eq!(super::level(&[]), 0.0);
        assert_eq!(super::level(&[0; 64]), 0.0);
        let loud: Vec<u8> = std::iter::repeat(i16::MAX.to_le_bytes()).take(32).flatten().collect();
        assert_eq!(super::level(&loud), 1.0);
        // Quiet speech (about 2% of full scale) still moves the glow.
        let quiet: Vec<u8> = std::iter::repeat(655i16.to_le_bytes()).take(32).flatten().collect();
        assert!((0.25..0.4).contains(&super::level(&quiet)));
    }

    #[test]
    fn the_pill_moves_the_same_for_a_quiet_microphone_as_for_a_loud_one() {
        // The same phrase (a loud piece, a soft piece, a pause) through two microphone settings.
        let said = |gain: f32| {
            let mut loudest = 0.0;
            [0.2, 0.05, 0.0].map(|voice: f32| super::against_loudest(voice * gain, &mut loudest))
        };
        let (quiet, loud) = (said(0.02), said(1.0));
        assert_eq!(quiet[0], 1.0);
        assert_eq!(quiet[2], 0.0);
        for (a, b) in quiet.iter().zip(&loud) {
            assert!((a - b).abs() < 0.01, "quiet {a} against loud {b}");
        }
        // The hum of an empty room is not stretched into a voice.
        assert!(super::against_loudest(0.0002, &mut 0.0) < 0.35);
    }
}
