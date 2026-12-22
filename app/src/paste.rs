//! Types text into the app in front by pasting it, then puts the clipboard back.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use arboard::{Clipboard, ImageData};
use handy_keys::{Key, KeyEvent};

/// When our own paste keys last went out, and how many of their key events are still to be seen.
static SENT: Mutex<Option<(Instant, u8)>> = Mutex::new(None);

/// True for the V of our own paste, which the key listener sees too: it is not the user typing.
/// Counted (the press and the release), because a key loop that was busy opening the microphone
/// reads them late; the five seconds only clear a count the listener never used up.
pub fn is_ours(event: &KeyEvent) -> bool {
    if event.key != Some(Key::V) {
        return false;
    }
    match SENT.lock().unwrap().as_mut() {
        Some((at, left)) if *left > 0 && at.elapsed() < Duration::from_secs(5) => {
            *left -= 1;
            true
        }
        _ => false,
    }
}

/// What the clipboard held before a dictation went through it.
enum Original {
    Text(String),
    Image(ImageData<'static>),
    Nothing,
}

/// Kept from the first paste until it is put back, so a second dictation arriving in
/// between does not take the first one's text for the user's clipboard.
static ORIGINAL: Mutex<Option<Original>> = Mutex::new(None);
/// Counts pastes: only the latest one puts the clipboard back.
static PASTES: AtomicU64 = AtomicU64::new(0);

pub fn paste(text: &str) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
    let turn = {
        let mut original = ORIGINAL.lock().unwrap();
        if original.is_none() {
            // shortcut: text and images are put back, and anything richer (styled text, table cells, a link)
            // comes back as its plain text; copied files are not put back. Upgrade with per-system
            // clipboard code when that loss after a dictation matters.
            *original = Some(match clipboard.get_text() {
                Ok(text) => Original::Text(text),
                Err(_) => clipboard.get_image().map_or(Original::Nothing, Original::Image),
            });
        }
        PASTES.fetch_add(1, Ordering::Relaxed) + 1
    };

    let sent = quiet(&mut clipboard).text(text).map_err(|e| e.to_string()).and_then(|()| {
        *SENT.lock().unwrap() = Some((Instant::now(), 2));
        send_paste_keys()
    });
    if let Err(e) = sent {
        // Nothing was typed: whatever is on the clipboard now stays, and the old copy is not put over it later.
        ORIGINAL.lock().unwrap().take();
        return Err(e);
    }

    let ours = text.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        // Held to the end, so a paste starting now sees the clipboard either before or after this.
        let mut original = ORIGINAL.lock().unwrap();
        // A later dictation is going through the clipboard: that one puts things back.
        if PASTES.load(Ordering::Relaxed) != turn {
            return;
        }
        let Some(original) = original.take() else { return };
        // Anything copied since our paste is newer: never put the old clipboard over it.
        if clipboard.get_text().ok().as_deref() != Some(ours.as_str()) {
            return;
        }
        let _ = match original {
            Original::Text(text) => quiet(&mut clipboard).text(text),
            Original::Image(image) => quiet(&mut clipboard).image(image),
            Original::Nothing => clipboard.clear(),
        };
    });
    Ok(())
}

/// A clipboard write that history tools are asked to leave out: a dictation is not a copy.
fn quiet(clipboard: &mut Clipboard) -> arboard::Set<'_> {
    let set = clipboard.set();
    #[cfg(target_os = "macos")]
    let set = arboard::SetExtApple::exclude_from_history(set);
    #[cfg(target_os = "windows")]
    let set = {
        use arboard::SetExtWindows;
        set.exclude_from_monitoring().exclude_from_cloud().exclude_from_history()
    };
    #[cfg(target_os = "linux")]
    let set = arboard::SetExtLinux::exclude_from_history(set);
    set
}

/// Command+V as one key with the Command flag on it. Separate Command down and up
/// events would look like the user's own modifiers to the hold-key listener.
#[cfg(target_os = "macos")]
fn send_paste_keys() -> Result<(), String> {
    use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

    // shortcut: the V key by position, right for QWERTY-shaped layouts and "Dvorak - QWERTY ⌘".
    // Plain Dvorak moves V: look the key up in the active layout (UCKeyTranslate) when someone needs it.
    const V: u16 = 9;
    // A private source: the event carries Command and nothing else, whatever keys are physically down
    // (the hold key of the next dictation, say).
    let source = CGEventSource::new(CGEventSourceStateID::Private).map_err(|_| "could not make a key event")?;
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(source.clone(), V, down).map_err(|_| "could not make a key event")?;
        event.set_flags(CGEventFlags::CGEventFlagCommand);
        event.post(CGEventTapLocation::HID);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn send_paste_keys() -> Result<(), String> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};

    let mut keys = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;
    keys.key(Key::Control, Direction::Press).map_err(|e| e.to_string())?;
    // 0x56 is the virtual key for V, which follows the keyboard layout.
    let pressed = keys.key(Key::Other(0x56), Direction::Click);
    keys.key(Key::Control, Direction::Release).map_err(|e| e.to_string())?;
    pressed.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use handy_keys::Modifiers;

    #[test]
    fn the_press_and_release_after_our_paste_are_ours_and_no_more() {
        let key = |key| KeyEvent { modifiers: Modifiers::CMD_LEFT, key: Some(key), is_key_down: true, changed_modifier: None };
        assert!(!is_ours(&key(Key::V)));
        *SENT.lock().unwrap() = Some((Instant::now(), 2));
        assert!(!is_ours(&key(Key::Escape)));
        // Read late (the loop was busy) they are still ours; a third V is the user's.
        std::thread::sleep(Duration::from_millis(20));
        assert!(is_ours(&key(Key::V)) && is_ours(&key(Key::V)));
        assert!(!is_ours(&key(Key::V)));
        *SENT.lock().unwrap() = Instant::now().checked_sub(Duration::from_secs(6)).map(|at| (at, 2));
        assert!(!is_ours(&key(Key::V)));
    }
}
