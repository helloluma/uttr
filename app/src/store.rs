//! What uttr remembers between launches: the running totals and the last dictations.
//! Both are plain JSON files in the app's data folder.

use std::io;
use std::path::Path;

use serde_json::{json, Value};

/// The history keeps this many dictations; the totals keep counting.
const KEPT: usize = 200;

/// Now, as seconds since 1970 and as the date where the user is (2026-12-21).
pub fn now() -> (u64, String) {
    // shortcut: where the system will not give its time zone (Linux, once threads are running) the day is UTC's; use a time zone library when that matters.
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    (now.unix_timestamp().max(0) as u64, format!("{:04}-{:02}-{:02}", now.year(), u8::from(now.month()), now.day()))
}

/// Adds one dictation to the history and the totals.
pub fn record(data: &Path, text: &str, seconds: f64, app: Option<&str>, at: u64, day: &str) -> io::Result<()> {
    let words = text.split_whitespace().count() as u64;

    // Both are read before either is written: one bad read changes nothing.
    let (history_path, stats_path) = (data.join("history.json"), data.join("stats.json"));
    let mut history = match load(&history_path, json!([]))? {
        Value::Array(history) => history,
        _ => Vec::new(),
    };
    let mut stats = load(&stats_path, json!({}))?;

    history.insert(0, json!({ "at": at, "text": text, "seconds": seconds, "app": app }));
    history.truncate(KEPT);
    save(&history_path, &Value::Array(history))?;

    let count = |value: &Value| value.as_u64().unwrap_or(0);
    stats["totalWords"] = json!(count(&stats["totalWords"]) + words);
    stats["totalSeconds"] = json!(stats["totalSeconds"].as_f64().unwrap_or(0.0) + seconds);
    stats["dictations"] = json!(count(&stats["dictations"]) + 1);
    if let Some(app) = app {
        let in_app = count(&stats["wordsByApp"][app]) + words;
        stats["wordsByApp"][app] = json!(in_app);
    }
    let mut days = stats["activeDays"].as_array().cloned().unwrap_or_default();
    if !days.iter().any(|known| known == day) {
        days.push(json!(day));
    }
    stats["activeDays"] = Value::Array(days);
    save(&stats_path, &stats)
}

/// A file's contents, or `empty` when there is no file yet. A file that is there but does not read
/// as the same kind of thing is an error: months of totals and the last dictations are not started
/// over because of one bad read.
fn load(path: &Path, empty: Value) -> io::Result<Value> {
    let value = crate::read(path);
    if std::mem::discriminant(&value) == std::mem::discriminant(&empty) {
        return Ok(value);
    }
    if path.exists() {
        return Err(io::Error::other(format!("{} could not be read and was left as it is", path.display())));
    }
    Ok(empty)
}

/// Written beside the file and moved over it, so a crash mid-write never leaves half a file.
fn save(path: &Path, value: &Value) -> io::Result<()> {
    let draft = path.with_extension("json.new");
    std::fs::write(&draft, value.to_string())?;
    std::fs::rename(draft, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("uttr-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn dictations_add_up_and_the_newest_is_first() {
        let data = folder("adds");
        record(&data, "one two three", 1.5, Some("Notes"), 10, "2026-12-20").unwrap();
        record(&data, "four  five", 2.0, Some("Notes"), 20, "2026-12-20").unwrap();
        record(&data, "six", 0.5, None, 30, "2026-12-21").unwrap();

        let stats = crate::read(&data.join("stats.json"));
        assert_eq!(stats["totalWords"], 6);
        assert_eq!(stats["totalSeconds"], 4.0);
        assert_eq!(stats["dictations"], 3);
        assert_eq!(stats["wordsByApp"], json!({ "Notes": 5 }));
        assert_eq!(stats["activeDays"], json!(["2026-12-20", "2026-12-21"]));

        let history = crate::read(&data.join("history.json"));
        assert_eq!(history[0], json!({ "at": 30, "text": "six", "seconds": 0.5, "app": null }));
        assert_eq!(history[2]["text"], "one two three");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_history_stops_at_its_limit_and_the_totals_do_not() {
        let data = folder("limit");
        for at in 0..KEPT as u64 + 3 {
            record(&data, "word", 1.0, None, at, "2026-12-21").unwrap();
        }
        assert_eq!(crate::read(&data.join("history.json")).as_array().unwrap().len(), KEPT);
        assert_eq!(crate::read(&data.join("stats.json"))["dictations"], KEPT as u64 + 3);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn files_that_cannot_be_read_are_not_started_over() {
        for bad in ["stats.json", "history.json"] {
            let data = folder(bad);
            record(&data, "kept", 1.0, None, 1, "2026-12-20").unwrap();
            std::fs::write(data.join(bad), "{ not json").unwrap();
            let other = if bad == "stats.json" { "history.json" } else { "stats.json" };
            let before = std::fs::read_to_string(data.join(other)).unwrap();

            assert!(record(&data, "hello", 1.0, None, 2, "2026-12-21").is_err());
            assert_eq!(std::fs::read_to_string(data.join(bad)).unwrap(), "{ not json");
            assert_eq!(std::fs::read_to_string(data.join(other)).unwrap(), before, "{other} changed");
            let _ = std::fs::remove_dir_all(data);
        }
    }

    #[test]
    fn today_is_a_date() {
        let (at, day) = now();
        assert!(at > 1_700_000_000);
        assert!(day.len() == 10 && day.as_bytes()[4] == b'-' && day.as_bytes()[7] == b'-', "{day}");
    }
}
