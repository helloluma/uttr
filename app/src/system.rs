//! The few things asked of the operating system itself: which app is in front, whether
//! the microphone and the keyboard are allowed, and opening a settings page or a link.

/// The name of the app in front, for the "where you dictate" totals.
#[cfg(target_os = "macos")]
pub fn front_app() -> Option<String> {
    // This runs off the main thread, where nothing else would release what AppKit hands back.
    objc2::rc::autoreleasepool(|_| {
        objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?.localizedName().map(|name| name.to_string())
    })
}

// shortcut: no app name on Windows or Linux yet, so "where you dictate" stays empty there; read the foreground window's program when the totals are used on a PC.
#[cfg(not(target_os = "macos"))]
pub fn front_app() -> Option<String> {
    None
}

/// The system's answer on the microphone: "allowed", "denied", or "ask" when it has not asked yet.
/// None where the system keeps no such answer for an app like this one.
#[cfg(target_os = "macos")]
pub fn microphone() -> Option<&'static str> {
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: &'static objc2_foundation::NSString;
    }
    let status: isize = unsafe { objc2::msg_send![objc2::class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
    Some(match status {
        3 => "allowed",
        0 => "ask",
        _ => "denied",
    })
}

#[cfg(not(target_os = "macos"))]
pub fn microphone() -> Option<&'static str> {
    None
}

/// Whether macOS lets uttr see the hold key and send the paste. None where there is no such switch.
pub fn accessibility() -> Option<bool> {
    #[cfg(target_os = "macos")]
    return Some(handy_keys::check_accessibility());
    #[cfg(not(target_os = "macos"))]
    None
}

/// The page where feedback is written: a new issue in the project's repository, with the version
/// and the system already in it. None until the project has a repository to take it.
pub fn feedback() -> Option<String> {
    let repository = env!("CARGO_PKG_REPOSITORY");
    (!repository.is_empty()).then(|| new_issue(repository, env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH))
}

fn new_issue(repository: &str, version: &str, system: &str, chip: &str) -> String {
    // The details go under a few empty lines: the top of the box is for the person's own words.
    let body = format!("\n\n\nuttr {version} on {system} ({chip})");
    // Percent-encoded by hand: letters, digits and - . _ ~ can stay as they are in a link.
    let encoded: String = body
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("{}/issues/new?body={encoded}", repository.trim_end_matches('/'))
}

/// Opens a settings page, the page where a key is made or the feedback page. Anything else is
/// ignored: the window's page can ask for these names and nothing more.
pub fn open(what: &str) {
    let feedback = feedback();
    let target = match what {
        // The project's invite link to AssemblyAI's sign-up: a new account opened through it starts with more free credits.
        "key" => "https://assemblyai.cello.so/YtDFA5qwwLb",
        "feedback" => match &feedback {
            Some(page) => page.as_str(),
            None => return,
        },
        #[cfg(target_os = "macos")]
        "sound" => "x-apple.systempreferences:com.apple.Sound-Settings.extension",
        #[cfg(target_os = "macos")]
        "microphone" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        #[cfg(target_os = "macos")]
        "accessibility" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        #[cfg(target_os = "windows")]
        "sound" => "ms-settings:sound",
        #[cfg(target_os = "windows")]
        "microphone" => "ms-settings:privacy-microphone",
        _ => return,
    };
    #[cfg(target_os = "macos")]
    let opener = ["open"];
    // The shell's own handler opens links and settings pages alike, and shows no console window doing it.
    // Explorer is not used: given a link with "=" in it (the feedback page has one) it opens a folder.
    #[cfg(target_os = "windows")]
    let opener = ["rundll32", "url.dll,FileProtocolHandler"];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let opener = ["xdg-open"];
    let _ = std::process::Command::new(opener[0]).args(&opener[1..]).arg(target).spawn();
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_feedback_page_is_a_new_issue_with_the_version_and_system_in_it() {
        let page = super::new_issue("https://example.com/someone/uttr/", "0.1.0", "macos", "aarch64");
        assert_eq!(page, "https://example.com/someone/uttr/issues/new?body=%0A%0A%0Auttr%200.1.0%20on%20macos%20%28aarch64%29");
    }

    #[test]
    fn there_is_no_feedback_page_until_the_project_has_a_repository() {
        assert_eq!(super::feedback().is_some(), !env!("CARGO_PKG_REPOSITORY").is_empty());
    }
}
