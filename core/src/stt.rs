//! AssemblyAI speech to text. One `Session` per dictation: start it on key
//! down, send audio while the key is held, finish it on key up.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

const STREAM_URL: &str =
    "wss://streaming.assemblyai.com/v3/ws?sample_rate=16000&encoding=pcm_s16le&format_turns=true";
const BATCH_URL: &str = "https://api.assemblyai.com/v2";

#[derive(Default)]
struct State {
    turns: BTreeMap<i64, String>,
    formatted: HashSet<i64>,
    turn_open: bool,
    /// Final formatted turns so far. Each ForceEndpoint is answered with one more.
    formatted_ends: u32,
    failed: bool,
    /// Set before our own Terminate, so the close it causes is not a failure.
    terminated: bool,
    error: Option<String>,
}

impl State {
    fn joined(&self) -> String {
        let turns: Vec<&str> = self.turns.values().map(String::as_str).collect();
        turns.join(" ").trim().to_string()
    }

    fn fail(&mut self, why: String) {
        if !self.terminated && !self.failed {
            self.failed = true;
            // What AssemblyAI said (a wrong key, no credit) beats "the connection closed".
            self.error.get_or_insert(why);
        }
    }
}

/// AssemblyAI closes a session that is sent a piece of audio shorter than its
/// minimum, so audio goes out in pieces of 50 ms (16 kHz, 16-bit, one channel).
const FRAME_BYTES: usize = 1600;

/// Adds `pcm` to what is waiting and hands back everything once there is a full frame.
fn frame(waiting: &mut Vec<u8>, pcm: &[u8]) -> Option<Vec<u8>> {
    waiting.extend_from_slice(pcm);
    (waiting.len() >= FRAME_BYTES).then(|| std::mem::take(waiting))
}

/// The audio left at the end, with silence added up to one full frame.
fn last_frame(waiting: &mut Vec<u8>) -> Option<Vec<u8>> {
    if waiting.is_empty() {
        return None;
    }
    waiting.resize(waiting.len().max(FRAME_BYTES), 0);
    Some(std::mem::take(waiting))
}

pub struct Session {
    out: mpsc::UnboundedSender<Message>,
    waiting: Mutex<Vec<u8>>,
    state: Arc<Mutex<State>>,
}

pub struct Finished {
    pub text: String,
    /// True when the live connection broke or never answered: retry with `transcribe_batch`.
    pub failed: bool,
    pub error: Option<String>,
}

impl Session {
    /// Returns at once, so key down never waits on the network. Audio sent
    /// before the connection opens is queued. `on_text` gets every update.
    pub fn start(
        api_key: &str,
        speech_model: Option<&str>,
        keyterms: &[String],
        on_text: impl Fn(&str) + Send + 'static,
    ) -> Session {
        let (out, mut queue) = mpsc::unbounded_channel::<Message>();
        let state = Arc::new(Mutex::new(State::default()));
        if !keyterms.is_empty() {
            let terms: Vec<&String> = keyterms.iter().take(100).collect();
            let _ = out.send(text(json!({"type": "UpdateConfiguration", "keyterms_prompt": terms})));
        }
        let mut url = STREAM_URL.to_string();
        if let Some(model) = speech_model {
            url.push_str("&speech_model=");
            url.push_str(model);
        }
        let key = api_key.to_string();
        let shared = state.clone();
        tokio::spawn(async move {
            let fail = |why: String| shared.lock().unwrap().fail(why);
            let request = url.into_client_request().ok().and_then(|mut r| {
                r.headers_mut().insert("Authorization", key.parse().ok()?);
                Some(r)
            });
            let Some(request) = request else { return fail("the AssemblyAI key has characters a key cannot have".into()) };
            let ws = match timeout(Duration::from_secs(8), connect_async(request)).await {
                Ok(Ok((ws, _))) => ws,
                Ok(Err(e)) => return fail(format!("connect: {e}")),
                Err(_) => return fail("connect: no answer in 8 s".into()),
            };
            let (mut sink, mut stream) = ws.split();
            let reader_state = shared.clone();
            let reader = tokio::spawn(async move {
                let why = loop {
                    match stream.next().await {
                        Some(Ok(Message::Text(raw))) => handle(&reader_state, raw.as_str(), &on_text),
                        Some(Ok(Message::Close(frame))) => break format!("closed by AssemblyAI: {frame:?}"),
                        Some(Ok(_)) => {}
                        Some(Err(e)) => break format!("receive: {e}"),
                        None => break "connection ended".into(),
                    }
                };
                reader_state.lock().unwrap().fail(why);
            });
            while let Some(message) = queue.recv().await {
                if let Err(e) = sink.send(message).await {
                    fail(format!("send: {e}"));
                    break;
                }
            }
            // The queue ends when the Session is finished or dropped.
            let _ = sink.close().await;
            reader.abort();
        });
        Session { out, waiting: Mutex::new(Vec::new()), state }
    }

    /// 16 kHz mono 16-bit little-endian PCM.
    pub fn send(&self, pcm: Vec<u8>) {
        if let Some(full) = frame(&mut self.waiting.lock().unwrap(), &pcm) {
            let _ = self.out.send(Message::Binary(full.into()));
        }
    }

    /// Call on key release: force the end of the turn, wait briefly for the
    /// final text, then end the session. Dropping a Session closes the connection.
    pub async fn finish(&self) -> Finished {
        // AssemblyAI answers each ForceEndpoint with a final formatted turn (empty
        // if nothing new was said) about 0.1 s later, and the second in the same
        // instant. Waiting for two means a natural turn end still in flight at
        // release cannot pass for the answer to the first.
        if let Some(rest) = last_frame(&mut self.waiting.lock().unwrap()) {
            let _ = self.out.send(Message::Binary(rest.into()));
        }
        let mark = self.state.lock().unwrap().formatted_ends;
        let _ = self.out.send(text(json!({"type": "ForceEndpoint"})));
        let _ = self.out.send(text(json!({"type": "ForceEndpoint"})));

        let deadline = Instant::now() + Duration::from_millis(1600);
        let mut answered = false;
        while Instant::now() < deadline {
            {
                let s = self.state.lock().unwrap();
                if s.failed {
                    break;
                }
                if s.formatted_ends >= mark + 2 && !s.turn_open {
                    answered = true;
                    break;
                }
            }
            sleep(Duration::from_millis(20)).await;
        }

        let done = {
            let mut s = self.state.lock().unwrap();
            // No answer in time counts as a failure, so the batch retry still runs.
            if !answered {
                s.fail("no final text within 1.6 s".into());
            }
            s.terminated = true;
            Finished { text: s.joined(), failed: s.failed, error: s.error.clone().filter(|_| s.failed) }
        };
        // Sent after the text is in hand; the connection task delivers it and closes.
        let _ = self.out.send(text(json!({"type": "Terminate"})));
        done
    }
}

fn text(value: Value) -> Message {
    Message::Text(value.to_string().into())
}

fn handle(state: &Mutex<State>, raw: &str, on_text: &impl Fn(&str)) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else { return };
    if v["type"] == "Error" {
        // Kept so a failure can say why (a wrong key, no credit) instead of blaming the microphone.
        let said = v["error"].as_str().unwrap_or(raw);
        state.lock().unwrap().error = Some(said.chars().take(200).collect());
    }
    if v["type"] != "Turn" {
        return;
    }
    let (Some(order), Some(transcript)) = (v["turn_order"].as_i64(), v["transcript"].as_str()) else { return };
    let end_of_turn = v["end_of_turn"].as_bool().unwrap_or(false);
    let formatted = v["turn_is_formatted"].as_bool().unwrap_or(false);
    let joined = {
        let mut s = state.lock().unwrap();
        if formatted {
            s.turns.insert(order, transcript.to_string());
            s.formatted.insert(order);
        } else if !s.formatted.contains(&order) {
            s.turns.insert(order, transcript.to_string());
        }
        s.turn_open = !end_of_turn;
        if end_of_turn && formatted {
            s.formatted_ends += 1;
        }
        s.joined()
    };
    on_text(&joined);
}

/// Asks AssemblyAI whether it takes this key, so a wrong one is caught at setup and not at the first dictation.
pub async fn check_key(api_key: &str) -> Result<(), String> {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let answer = http.get(format!("{BATCH_URL}/transcript?limit=1")).header("Authorization", api_key).send().await;
    match answer.map_err(|e| e.to_string())?.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err("AssemblyAI did not accept that key.".into()),
        other => Err(format!("AssemblyAI answered {other}. Try again in a moment.")),
    }
}

/// The fallback when the live connection failed: upload the recording and wait for the text.
pub async fn transcribe_batch(wav: Vec<u8>, api_key: &str) -> Result<String, String> {
    // Without these a stalled connection would never return and the app would stop answering the key.
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    // A long recording gets a longer upload (down to about 50 KB a second) and a longer wait for its text.
    let upload_limit = Duration::from_secs(30 + wav.len() as u64 / 50_000);
    let tries = 40 + wav.len() / 32_000 / 3;
    let said = |v: &Value, fallback: &str| v["error"].as_str().unwrap_or(fallback).to_string();
    let net = |e: reqwest::Error| e.to_string();

    let upload: Value = http
        .post(format!("{BATCH_URL}/upload"))
        .header("Authorization", api_key)
        .header("Content-Type", "application/octet-stream")
        .timeout(upload_limit)
        .body(wav)
        .send().await.map_err(net)?
        .json().await.map_err(net)?;
    let Some(audio_url) = upload["upload_url"].as_str() else { return Err(said(&upload, "AssemblyAI upload failed")) };

    let created: Value = http
        .post(format!("{BATCH_URL}/transcript"))
        .header("Authorization", api_key)
        .json(&json!({"audio_url": audio_url}))
        .send().await.map_err(net)?
        .json().await.map_err(net)?;
    let Some(id) = created["id"].as_str() else { return Err(said(&created, "AssemblyAI transcript create failed")) };

    for _ in 0..tries {
        sleep(Duration::from_millis(700)).await;
        let Ok(response) = http.get(format!("{BATCH_URL}/transcript/{id}")).header("Authorization", api_key).send().await else { continue };
        let Ok(v) = response.json::<Value>().await else { continue };
        match v["status"].as_str() {
            Some("completed") => return Ok(v["text"].as_str().unwrap_or("").to_string()),
            Some("error") => return Err(said(&v, "AssemblyAI batch error")),
            _ => {}
        }
    }
    Err("AssemblyAI batch transcription timed out".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_goes_out_in_pieces_of_at_least_50_ms() {
        let mut waiting = Vec::new();
        // 16 ms pieces, the size a 48 kHz microphone hands over first.
        assert_eq!(frame(&mut waiting, &[1; 516]), None);
        assert_eq!(frame(&mut waiting, &[1; 516]), None);
        assert_eq!(frame(&mut waiting, &[1; 516]), None);
        assert_eq!(frame(&mut waiting, &[1; 516]).map(|f| f.len()), Some(2064));
        assert!(waiting.is_empty());
        // What is left at release is padded with silence, never dropped.
        assert_eq!(frame(&mut waiting, &[1; 100]), None);
        let rest = last_frame(&mut waiting).unwrap();
        assert_eq!((rest.len(), rest[99], rest[100]), (FRAME_BYTES, 1, 0));
        assert_eq!(last_frame(&mut waiting), None);
    }

    fn turn(order: i64, transcript: &str, end: bool, formatted: bool) -> String {
        json!({"type": "Turn", "turn_order": order, "transcript": transcript, "end_of_turn": end, "turn_is_formatted": formatted}).to_string()
    }

    #[test]
    fn formatted_text_wins_and_turns_join_in_order() {
        let state = Mutex::new(State::default());
        let seen = Mutex::new(String::new());
        let on_text = |t: &str| *seen.lock().unwrap() = t.to_string();
        handle(&state, &turn(1, "second part", false, false), &on_text);
        handle(&state, &turn(0, "hello there", true, false), &on_text);
        handle(&state, &turn(0, "Hello there.", true, true), &on_text);
        // A late unformatted repeat must not undo the formatted turn.
        handle(&state, &turn(0, "hello there", true, false), &on_text);
        handle(&state, &turn(1, "Second part.", true, true), &on_text);
        handle(&state, "not json", &on_text);
        let s = state.lock().unwrap();
        assert_eq!(s.joined(), "Hello there. Second part.");
        assert_eq!(*seen.lock().unwrap(), "Hello there. Second part.");
        assert_eq!(s.formatted_ends, 2);
        assert!(!s.turn_open);
    }

    #[test]
    fn a_failure_after_our_own_terminate_is_not_a_failure() {
        let mut s = State::default();
        s.terminated = true;
        s.fail("connection ended".into());
        assert!(!s.failed);
    }
}
