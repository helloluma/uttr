//! Reads key events for one thing: is the hold key down, by itself?
//! The hold key is a lone modifier (the keys offered), or a key of the person's own: an F-key,
//! or a typing key held with Control, Option or Command.

use std::collections::HashSet;

use handy_keys::{Hotkey, Key, KeyEvent, Modifiers};

#[derive(Debug, PartialEq)]
pub enum Step {
    Start,
    End,
    /// The key turned out to be part of a shortcut (Right Ctrl+C), or Esc was pressed: nothing is typed.
    Cancel,
}

/// What `event` means for a dictation, given whether one is running (`holding`).
pub fn step(hold: Modifiers, holding: bool, event: &KeyEvent) -> Option<Step> {
    let alone = hold.matches(event.modifiers);
    match (holding, event.key) {
        (false, None) if event.is_key_down && alone => Some(Step::Start),
        // A modifier changed and the hold key is no longer down by itself: let go, or joined by a second modifier.
        (true, None) if !alone => Some(if event.is_key_down { Step::Cancel } else { Step::End }),
        // A key arriving without the hold key means its release was missed (a password
        // field, the lock screen): stop listening and type what was said.
        (true, Some(key)) if event.is_key_down && !event.modifiers.contains(hold) && !mouse(key) => Some(Step::End),
        // A click while talking is normal (into the field the text is for). A key is not. The hold key
        // only has to be among the modifiers: an arrow or an F-key brings a Fn flag of its own on a Mac.
        (true, Some(key)) if event.is_key_down && !mouse(key) => Some(Step::Cancel),
        _ => None,
    }
}

fn mouse(key: Key) -> bool {
    matches!(key, Key::MouseLeft | Key::MouseRight | Key::MouseMiddle | Key::MouseX1 | Key::MouseX2)
}

/// The keys that are down, as far as the events say. The key library does not mark auto-repeat:
/// a key going down that is already in here is the keyboard repeating it, not a new press.
#[derive(Default)]
pub struct Pressed(HashSet<Key>);

impl Pressed {
    fn repeats(&mut self, event: &KeyEvent) -> bool {
        match event.key {
            Some(key) if event.is_key_down => !self.0.insert(key),
            Some(key) => {
                self.0.remove(&key);
                false
            }
            None => false,
        }
    }
}

/// `step` for any hold key: a lone modifier as before, or a key held with its modifiers.
pub fn next(hold: Hotkey, holding: bool, pressed: &mut Pressed, event: &KeyEvent) -> Option<Step> {
    let repeat = pressed.repeats(event);
    let Some(key) = hold.key else { return step(hold.modifiers, holding, event) };
    // Fn is left out of the comparison: an F-key or an arrow brings that flag itself on a Mac.
    let held = hold.modifiers.matches(event.modifiers & !Modifiers::FN);
    match (holding, event.key) {
        // A repeat is not a press: after a cancel the key is often still down and repeating.
        (false, Some(down)) if down == key && event.is_key_down && held && !repeat => Some(Step::Start),
        (true, Some(same)) if same == key => (!event.is_key_down).then_some(Step::End),
        // Another modifier joined: a shortcut. One of its own was let go: the hold is over.
        (true, None) if event.is_key_down => Some(Step::Cancel),
        (true, None) if !held => Some(Step::End),
        // A key arriving without the hold key's modifiers means the release was missed (a password
        // field, the lock screen): stop listening and type what was said. The hold key is no longer down.
        (true, Some(other)) if event.is_key_down && !mouse(other) && !event.modifiers.contains(hold.modifiers) => {
            pressed.0.remove(&key);
            Some(Step::End)
        }
        (true, Some(other)) if event.is_key_down && !mouse(other) => Some(Step::Cancel),
        _ => None,
    }
}

/// What is kept from the app in front. With a lone modifier that is Esc pressed with it, as always.
/// A key of the person's own is kept back itself (it would type and repeat into the app for the whole
/// hold), and Esc with it only while a hold is running: Esc alone, or with Command and Option,
/// is the system's the rest of the time.
pub fn held_back(hold: Hotkey, holding: bool, pressed: &Pressed) -> HashSet<Hotkey> {
    let Some(key) = hold.key else { return HashSet::from([Hotkey { modifiers: hold.modifiers, key: Some(Key::Escape) }]) };
    // With and without Fn: the key library compares that flag exactly. An F-key or an arrow brings it
    // on a Mac, and a laptop's F-row can need Fn held down for the whole press.
    let with = |modifiers: Modifiers, key| [modifiers, modifiers | Modifiers::FN].map(|modifiers| Hotkey { modifiers, key: Some(key) });
    let keys = [key].into_iter().chain(holding.then_some(Key::Escape));
    let mut kept: HashSet<Hotkey> = keys.flat_map(|key| with(hold.modifiers, key)).collect();
    // Windows judges each event by the modifiers down at that moment: with its modifier let go first,
    // the key would type and repeat into the app until it came up too. So it is kept back bare while it is down.
    if pressed.0.contains(&key) {
        kept.extend(with(Modifiers::empty(), key));
    }
    kept
}

/// What the modifier keys are called on this system's keyboards: Control, Option, Command.
#[cfg(target_os = "macos")]
const NAMES: [&str; 3] = ["Control", "Option", "Command"];
#[cfg(not(target_os = "macos"))]
const NAMES: [&str; 3] = ["Ctrl", "Alt", "Win"];

/// Each modifier as a browser names it (with Left or Right after), as the key library holds its
/// two sides, and as a person reads it.
const MODIFIERS: [(&str, Modifiers, Modifiers, &str); 4] = [
    ("Control", Modifiers::CTRL_LEFT, Modifiers::CTRL_RIGHT, NAMES[0]),
    ("Alt", Modifiers::OPT_LEFT, Modifiers::OPT_RIGHT, NAMES[1]),
    ("Shift", Modifiers::SHIFT_LEFT, Modifiers::SHIFT_RIGHT, "Shift"),
    ("Meta", Modifiers::CMD_LEFT, Modifiers::CMD_RIGHT, NAMES[2]),
];

const UNKNOWN: &str = "uttr can't read that key. Try another one.";

/// A hold key written the way the window's page hears it: the browser's key codes
/// (KeyboardEvent.code) joined by "+", as in "AltRight+Backslash" or "F13". A lone right-hand
/// modifier comes back without a key, for the caller to match to the keys it offers.
/// Err is the one sentence the window shows when that key cannot be the hold key.
pub fn parse(codes: &str) -> Result<Hotkey, String> {
    let (mut modifiers, mut key) = (Modifiers::empty(), None);
    for code in codes.split('+').map(str::trim) {
        match modifier(code) {
            Some(held) => modifiers |= held,
            // Two keys at once is not something the key loop can follow.
            None if key.is_some() => return Err(UNKNOWN.into()),
            None => key = Some(named(code).ok_or(UNKNOWN)?),
        }
    }
    let left = Modifiers::CTRL_LEFT | Modifiers::OPT_LEFT | Modifiers::SHIFT_LEFT | Modifiers::CMD_LEFT;
    let typed_with = Modifiers::CTRL | Modifiers::OPT | Modifiers::CMD;
    match key {
        None if modifiers.bits().count_ones() > 1 => Err("Add a key to hold with those, or pick one from the list.".into()),
        None if left.contains(modifiers) => Err("The left-hand keys are in too many shortcuts. Pick a right-hand key from the list.".into()),
        Some(Key::Escape) => Err("Esc cancels a dictation, so it can't start one.".into()),
        Some(Key::V) => Err("uttr pastes with V, so it can't be in the hold key.".into()),
        // Shift does not count: Shift and a letter is still that letter being typed.
        Some(key) if !function(key) && !modifiers.intersects(typed_with) => {
            Err(format!("Add {}, {} or {} in front of that key, so it can still be typed.", NAMES[0], NAMES[1], NAMES[2]))
        }
        _ => Ok(Hotkey { modifiers, key }),
    }
}

fn modifier(code: &str) -> Option<Modifiers> {
    MODIFIERS.iter().find_map(|&(name, left, right, _)| match code.strip_prefix(name)? {
        "Left" => Some(left),
        "Right" => Some(right),
        _ => None,
    })
}

/// The key a browser's key code stands for, among the keys that can be held. The lock keys, Pause
/// and Print Screen are left out: they do not report a plain press and release on every system.
// shortcut: a key is named by where it sits on a QWERTY keyboard, which is how the page reports it. On
// another layout (AZERTY, Dvorak) the label shows the QWERTY letter, and on Windows the key that then
// works is the one printed with that letter; read the layout when someone on such a keyboard asks.
fn named(code: &str) -> Option<Key> {
    let name = match code {
        "Space" | "Tab" | "Enter" | "Escape" | "Backspace" | "Home" | "End" | "PageUp" | "PageDown" => code.to_string(),
        "Minus" | "Equal" | "Backslash" | "Semicolon" | "Quote" | "Comma" | "Period" | "Slash" => code.to_string(),
        // The browser's Delete is the forward one; the key library's Delete is Backspace.
        "Delete" => "ForwardDelete".into(),
        "Backquote" => "Grave".into(),
        "BracketLeft" => "LeftBracket".into(),
        "BracketRight" => "RightBracket".into(),
        "NumpadAdd" => "KeypadPlus".into(),
        "NumpadSubtract" => "KeypadMinus".into(),
        "NumpadEqual" => "KeypadEquals".into(),
        _ => match ["Key", "Digit", "Arrow"].iter().find_map(|kind| code.strip_prefix(kind)) {
            Some(rest) => rest.to_string(),
            None if code.starts_with("Numpad") => code.replacen("Numpad", "Keypad", 1),
            None => return code.parse().ok().filter(|key| function(*key)),
        },
    };
    name.parse().ok().filter(|key| !mouse(*key))
}

/// F1 to F19, the F-keys a Mac keyboard can have: nothing is typed with them, so they can be held alone.
fn function(key: Key) -> bool {
    use Key::*;
    matches!(key, F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 | F13 | F14 | F15 | F16 | F17 | F18 | F19)
}

/// A hold key in the words on the keys: "Right Option + \", "F13".
pub fn label(hold: Hotkey) -> String {
    let sides = |&(_, left, right, name): &(&str, Modifiers, Modifiers, &str)| match (hold.modifiers.contains(left), hold.modifiers.contains(right)) {
        (true, true) => Some(name.to_string()),
        (true, false) => Some(format!("Left {name}")),
        (false, true) => Some(format!("Right {name}")),
        (false, false) => None,
    };
    let key = hold.key.map(|key| match key {
        // The key library calls the arrows Left and Right, which here would read as a modifier's side.
        Key::LeftArrow => "Left Arrow".into(),
        Key::RightArrow => "Right Arrow".into(),
        Key::UpArrow => "Up Arrow".into(),
        Key::DownArrow => "Down Arrow".into(),
        Key::ForwardDelete => "Forward Delete".into(),
        // The library's names for these two are the Mac's.
        #[cfg(not(target_os = "macos"))]
        Key::Delete => "Backspace".into(),
        #[cfg(not(target_os = "macos"))]
        Key::Return => "Enter".into(),
        other => other.to_string(),
    });
    MODIFIERS.iter().filter_map(sides).chain(key).collect::<Vec<_>>().join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: Modifiers = Modifiers::OPT_RIGHT;

    fn modifier(now: Modifiers, changed: Modifiers, down: bool) -> KeyEvent {
        KeyEvent { modifiers: now, key: None, is_key_down: down, changed_modifier: Some(changed) }
    }

    fn key(now: Modifiers, key: Key) -> KeyEvent {
        KeyEvent { modifiers: now, key: Some(key), is_key_down: true, changed_modifier: None }
    }

    #[test]
    fn down_starts_and_up_ends() {
        assert_eq!(step(HOLD, false, &modifier(HOLD, HOLD, true)), Some(Step::Start));
        assert_eq!(step(HOLD, true, &modifier(Modifiers::empty(), HOLD, false)), Some(Step::End));
    }

    #[test]
    fn the_key_pressed_after_another_modifier_does_not_start() {
        let both = HOLD | Modifiers::SHIFT_LEFT;
        assert_eq!(step(HOLD, false, &modifier(both, HOLD, true)), None);
        // Letting go of Shift afterwards is not a press of the hold key.
        assert_eq!(step(HOLD, false, &modifier(HOLD, Modifiers::SHIFT_LEFT, false)), None);
    }

    #[test]
    fn a_shortcut_made_with_the_key_cancels() {
        assert_eq!(step(HOLD, true, &key(HOLD, Key::C)), Some(Step::Cancel));
        assert_eq!(step(HOLD, true, &key(HOLD, Key::Escape)), Some(Step::Cancel));
        assert_eq!(step(HOLD, true, &modifier(HOLD | Modifiers::SHIFT_LEFT, Modifiers::SHIFT_LEFT, true)), Some(Step::Cancel));
        // Once cancelled, letting go does nothing more.
        assert_eq!(step(HOLD, false, &modifier(Modifiers::empty(), HOLD, false)), None);
    }

    #[test]
    fn a_click_during_a_hold_changes_nothing() {
        assert_eq!(step(HOLD, true, &key(HOLD, Key::MouseLeft)), None);
        assert_eq!(step(HOLD, true, &key(Modifiers::empty(), Key::MouseLeft)), None);
    }

    #[test]
    fn a_key_without_the_hold_key_means_its_release_was_missed() {
        assert_eq!(step(HOLD, true, &key(Modifiers::empty(), Key::A)), Some(Step::End));
        assert_eq!(step(Modifiers::FN, true, &key(Modifiers::SHIFT_LEFT, Key::A)), Some(Step::End));
        // With no hold running, the same key is only someone typing.
        assert_eq!(step(HOLD, false, &key(Modifiers::empty(), Key::A)), None);
    }

    #[test]
    fn fn_plus_an_arrow_is_a_shortcut() {
        assert_eq!(step(Modifiers::FN, false, &modifier(Modifiers::FN, Modifiers::FN, true)), Some(Step::Start));
        assert_eq!(step(Modifiers::FN, true, &key(Modifiers::FN, Key::LeftArrow)), Some(Step::Cancel));
        // An arrow key always reports Fn on a Mac: by itself it is nothing.
        assert_eq!(step(Modifiers::FN, false, &key(Modifiers::FN, Key::LeftArrow)), None);
        // With another hold key the arrow's own Fn flag does not hide the shortcut.
        assert_eq!(step(HOLD, true, &key(HOLD | Modifiers::FN, Key::LeftArrow)), Some(Step::Cancel));
    }

    const COMBO: Hotkey = Hotkey { modifiers: Modifiers::CTRL_LEFT, key: Some(Key::Space) };
    const F13: Hotkey = Hotkey { modifiers: Modifiers::empty(), key: Some(Key::F13) };

    fn up(now: Modifiers, key: Key) -> KeyEvent {
        KeyEvent { modifiers: now, key: Some(key), is_key_down: false, changed_modifier: None }
    }

    #[test]
    fn a_lone_modifier_is_read_as_it_always_was() {
        let (hold, mut pressed) = (Hotkey { modifiers: HOLD, key: None }, Pressed::default());
        assert_eq!(next(hold, false, &mut pressed, &modifier(HOLD, HOLD, true)), Some(Step::Start));
        assert_eq!(next(hold, true, &mut pressed, &key(HOLD, Key::C)), Some(Step::Cancel));
        assert_eq!(next(hold, true, &mut pressed, &modifier(Modifiers::empty(), HOLD, false)), Some(Step::End));
    }

    #[test]
    fn a_key_with_its_modifier_starts_and_either_coming_up_ends() {
        let mut pressed = Pressed::default();
        assert_eq!(next(COMBO, false, &mut pressed, &modifier(Modifiers::CTRL_LEFT, Modifiers::CTRL_LEFT, true)), None);
        assert_eq!(next(COMBO, false, &mut pressed, &key(Modifiers::CTRL_LEFT, Key::Space)), Some(Step::Start));
        assert_eq!(next(COMBO, true, &mut pressed, &up(Modifiers::CTRL_LEFT, Key::Space)), Some(Step::End));
        // Letting go of Control first ends it too, and the key coming up afterwards is nothing more.
        assert_eq!(next(COMBO, false, &mut pressed, &key(Modifiers::CTRL_LEFT, Key::Space)), Some(Step::Start));
        assert_eq!(next(COMBO, true, &mut pressed, &modifier(Modifiers::empty(), Modifiers::CTRL_LEFT, false)), Some(Step::End));
        assert_eq!(next(COMBO, false, &mut pressed, &up(Modifiers::empty(), Key::Space)), None);
    }

    #[test]
    fn the_key_without_exactly_its_modifiers_does_not_start() {
        let both = Modifiers::CTRL_LEFT | Modifiers::SHIFT_LEFT;
        for held in [Modifiers::empty(), Modifiers::CTRL_RIGHT, both] {
            assert_eq!(next(COMBO, false, &mut Pressed::default(), &key(held, Key::Space)), None, "{held:?}");
        }
        assert_eq!(next(COMBO, false, &mut Pressed::default(), &key(Modifiers::CTRL_LEFT, Key::A)), None);
        // An F-key held alone is not started by Shift and that F-key.
        assert_eq!(next(F13, false, &mut Pressed::default(), &key(Modifiers::SHIFT_LEFT, Key::F13)), None);
    }

    #[test]
    fn the_key_repeating_is_not_pressed_again() {
        let mut pressed = Pressed::default();
        let down = key(Modifiers::CTRL_LEFT, Key::Space);
        assert_eq!(next(COMBO, false, &mut pressed, &down), Some(Step::Start));
        assert_eq!(next(COMBO, true, &mut pressed, &down), None);
        // Cancelled, with the key still down and repeating: no second dictation.
        assert_eq!(next(COMBO, true, &mut pressed, &key(Modifiers::CTRL_LEFT, Key::Escape)), Some(Step::Cancel));
        assert_eq!(next(COMBO, false, &mut pressed, &down), None);
        // Let go and pressed again, it starts.
        assert_eq!(next(COMBO, false, &mut pressed, &up(Modifiers::CTRL_LEFT, Key::Space)), None);
        assert_eq!(next(COMBO, false, &mut pressed, &down), Some(Step::Start));
    }

    #[test]
    fn a_key_made_the_hold_key_while_it_is_down_does_not_start() {
        // The window hears the new key while the old hold key is still the one in use.
        let (old, mut pressed) = (Hotkey { modifiers: Modifiers::FN, key: None }, Pressed::default());
        assert_eq!(next(old, false, &mut pressed, &key(Modifiers::CTRL_LEFT, Key::Space)), None);
        assert_eq!(next(COMBO, false, &mut pressed, &key(Modifiers::CTRL_LEFT, Key::Space)), None);
    }

    #[test]
    fn another_key_or_modifier_during_the_hold_cancels() {
        let held = Modifiers::CTRL_LEFT;
        let mut pressed = Pressed::default();
        assert_eq!(next(COMBO, true, &mut pressed, &key(held, Key::Escape)), Some(Step::Cancel));
        assert_eq!(next(COMBO, true, &mut pressed, &key(held, Key::C)), Some(Step::Cancel));
        assert_eq!(next(COMBO, true, &mut pressed, &modifier(held | Modifiers::SHIFT_LEFT, Modifiers::SHIFT_LEFT, true)), Some(Step::Cancel));
        assert_eq!(next(F13, true, &mut pressed, &key(Modifiers::empty(), Key::Escape)), Some(Step::Cancel));
        // A click is not a key, and another key coming up is not a press.
        assert_eq!(next(COMBO, true, &mut pressed, &key(held, Key::MouseLeft)), None);
        assert_eq!(next(COMBO, true, &mut pressed, &up(held, Key::C)), None);
    }

    #[test]
    fn the_fn_flag_a_mac_adds_to_f_keys_and_arrows_is_ignored() {
        let mut pressed = Pressed::default();
        assert_eq!(next(F13, false, &mut pressed, &key(Modifiers::FN, Key::F13)), Some(Step::Start));
        assert_eq!(next(F13, true, &mut pressed, &key(Modifiers::FN, Key::F13)), None);
        assert_eq!(next(F13, true, &mut pressed, &up(Modifiers::FN, Key::F13)), Some(Step::End));
        // Without the flag (another system, another keyboard) it is the same key.
        assert_eq!(next(F13, false, &mut pressed, &key(Modifiers::empty(), Key::F13)), Some(Step::Start));
        // Fn let go during the hold (a laptop's F-row needs it for the press) is not one of the key's modifiers.
        assert_eq!(next(F13, true, &mut pressed, &modifier(Modifiers::empty(), Modifiers::FN, false)), None);
        let arrow = Hotkey { modifiers: Modifiers::OPT_RIGHT, key: Some(Key::LeftArrow) };
        assert_eq!(next(arrow, false, &mut pressed, &key(Modifiers::OPT_RIGHT | Modifiers::FN, Key::LeftArrow)), Some(Step::Start));
    }

    #[test]
    fn the_key_is_kept_from_the_app_and_esc_only_during_a_hold() {
        let esc = |modifiers| Hotkey { modifiers, key: Some(Key::Escape) };
        // A lone modifier: Esc with it, hold or no hold, and nothing else.
        let lone = Hotkey { modifiers: HOLD, key: None };
        let up = Pressed::default();
        assert_eq!(held_back(lone, false, &up), HashSet::from([esc(HOLD)]));
        assert_eq!(held_back(lone, true, &up), HashSet::from([esc(HOLD)]));
        // An F-key: itself with and without the Mac's Fn flag. Esc alone stays the system's until a hold runs.
        let with_fn = Hotkey { modifiers: Modifiers::FN, key: Some(Key::F13) };
        assert_eq!(held_back(F13, false, &up), HashSet::from([F13, with_fn]));
        assert_eq!(held_back(F13, true, &up), HashSet::from([F13, with_fn, esc(Modifiers::empty()), esc(Modifiers::FN)]));
        let with_fn = Hotkey { modifiers: Modifiers::CTRL_LEFT | Modifiers::FN, key: Some(Key::Space) };
        assert_eq!(held_back(COMBO, false, &up), HashSet::from([COMBO, with_fn]));
        assert!(held_back(COMBO, true, &up).contains(&esc(Modifiers::CTRL_LEFT)));
        // Control let go first, Space still down: Space by itself is kept back until it comes up.
        let bare = Hotkey { modifiers: Modifiers::empty(), key: Some(Key::Space) };
        let mut down = Pressed::default();
        next(COMBO, false, &mut down, &key(Modifiers::CTRL_LEFT, Key::Space));
        assert!(held_back(COMBO, false, &down).contains(&bare));
        next(COMBO, false, &mut down, &super::tests::up(Modifiers::empty(), Key::Space));
        assert!(!held_back(COMBO, false, &down).contains(&bare));
    }

    #[test]
    fn a_key_without_the_hold_keys_modifiers_means_its_release_was_missed() {
        let mut pressed = Pressed::default();
        let down = key(Modifiers::CTRL_LEFT, Key::Space);
        assert_eq!(next(COMBO, false, &mut pressed, &down), Some(Step::Start));
        // Neither Control nor Space was seen coming up (the screen locked). The next key types what was said.
        assert_eq!(next(COMBO, true, &mut pressed, &key(Modifiers::empty(), Key::A)), Some(Step::End));
        // And the hold key is not taken for a key still down: pressed again, it starts.
        assert_eq!(next(COMBO, false, &mut pressed, &down), Some(Step::Start));
    }

    #[test]
    fn browser_key_codes_are_read_into_the_key_librarys_keys() {
        let hold = |modifiers, key| Ok(Hotkey { modifiers, key: Some(key) });
        assert_eq!(parse("AltRight+Backslash"), hold(Modifiers::OPT_RIGHT, Key::Backslash));
        assert_eq!(parse("ControlLeft+Space"), hold(Modifiers::CTRL_LEFT, Key::Space));
        assert_eq!(parse("MetaRight+KeyK"), hold(Modifiers::CMD_RIGHT, Key::K));
        assert_eq!(parse("F13"), hold(Modifiers::empty(), Key::F13));
        assert_eq!(parse("ShiftLeft+F5"), hold(Modifiers::SHIFT_LEFT, Key::F5));
        assert_eq!(parse("ControlLeft+ShiftLeft+Digit1"), hold(Modifiers::CTRL_LEFT | Modifiers::SHIFT_LEFT, Key::Num1));
        assert_eq!(parse("AltLeft+ArrowLeft"), hold(Modifiers::OPT_LEFT, Key::LeftArrow));
        assert_eq!(parse("MetaLeft+Enter"), hold(Modifiers::CMD_LEFT, Key::Return));
        assert_eq!(parse("ControlRight+Backquote"), hold(Modifiers::CTRL_RIGHT, Key::Grave));
        assert_eq!(parse("ControlRight+BracketLeft"), hold(Modifiers::CTRL_RIGHT, Key::LeftBracket));
        assert_eq!(parse("ControlLeft+NumpadAdd"), hold(Modifiers::CTRL_LEFT, Key::KeypadPlus));
        assert_eq!(parse("ControlLeft+Numpad0"), hold(Modifiers::CTRL_LEFT, Key::Keypad0));
        // The browser's Delete and Backspace are the key library's ForwardDelete and Delete.
        assert_eq!(parse("AltLeft+Delete"), hold(Modifiers::OPT_LEFT, Key::ForwardDelete));
        assert_eq!(parse("AltLeft+Backspace"), hold(Modifiers::OPT_LEFT, Key::Delete));
        // A lone right-hand modifier is for the caller to match to the keys it offers.
        assert_eq!(parse("AltRight"), Ok(Hotkey { modifiers: Modifiers::OPT_RIGHT, key: None }));
    }

    #[test]
    fn keys_that_cannot_be_the_hold_key_are_refused_with_a_sentence() {
        let refused = |codes: &str, start: &str| {
            let said = parse(codes).expect_err(codes);
            assert!(said.starts_with(start) && said.ends_with('.'), "{codes}: {said}");
        };
        // A typing key alone, or with only Shift, could no longer be typed.
        for codes in ["KeyA", "Digit4", "Backslash", "Space", "Enter", "Tab", "ArrowUp", "ShiftLeft+KeyA"] {
            refused(codes, "Add ");
        }
        #[cfg(target_os = "macos")]
        assert_eq!(parse("KeyA").unwrap_err(), "Add Control, Option or Command in front of that key, so it can still be typed.");
        for codes in ["KeyV", "MetaLeft+KeyV", "ControlRight+ShiftLeft+KeyV"] {
            refused(codes, "uttr pastes with V");
        }
        for codes in ["AltLeft", "ControlLeft", "MetaLeft", "ShiftLeft"] {
            assert_eq!(parse(codes).unwrap_err(), "The left-hand keys are in too many shortcuts. Pick a right-hand key from the list.");
        }
        for codes in ["Escape", "ControlLeft+Escape"] {
            refused(codes, "Esc cancels");
        }
        refused("ControlLeft+AltLeft", "Add a key");
        // Nothing the key library can name, two keys at once, and keys left out on purpose.
        for codes in ["", "Nonsense", "Fn", "F20", "IntlBackslash", "ControlLeft+KeyA+KeyB", "ControlLeft+CapsLock", "ControlLeft+Pause", "ControlLeft+MouseLeft", "ControlLeft+"] {
            assert_eq!(parse(codes).unwrap_err(), UNKNOWN, "{codes}");
        }
    }

    #[test]
    fn a_hold_key_is_shown_in_the_words_on_the_keys() {
        assert_eq!(label(F13), "F13");
        let shown = |codes| label(parse(codes).unwrap());
        assert_eq!(shown("ShiftRight+F5"), "Right Shift + F5");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(shown("AltRight+Backslash"), "Right Option + \\");
            assert_eq!(shown("ControlLeft+Space"), "Left Control + Space");
            assert_eq!(shown("ControlLeft+ShiftLeft+MetaRight+KeyK"), "Left Control + Left Shift + Right Command + K");
            // The arrow is not taken for the side of the modifier, and both sides of one modifier are that modifier.
            assert_eq!(shown("ControlLeft+ArrowLeft"), "Left Control + Left Arrow");
            assert_eq!(shown("AltLeft+AltRight+Delete"), "Option + Forward Delete");
        }
    }
}
