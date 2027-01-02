//! Keeps djay's setting for the second PERFORMER display.
//!
//! djay sends deck C's overview (with its section colours) to the left display and deck D's to
//! the right one. It drops the right display's mapping when the bridge reconnects to a running
//! djay, and then only uses the left one. Restoring the setting makes djay use both the next
//! time it opens.

use std::process::Command;
use std::time::Duration;

const DOMAIN: &str = "com.algoriddim.djay-iphone-free";
const LEFT: &str = "Rane PERFORMER LCD Left.midiConfiguration";
const RIGHT: &str = "Rane PERFORMER LCD Right.midiConfiguration";
const MAPPING: &str = "RANE Performer LCD.djayMidiMapping";

pub fn keep_right_display() {
    std::thread::spawn(|| {
        loop {
            // Let djay finish connecting, which is when it drops the setting.
            std::thread::sleep(Duration::from_secs(15));
            if let Some(mapping) = missing_mapping(read(LEFT), read(RIGHT)) {
                let written = Command::new("/usr/bin/defaults")
                    .args(["write", DOMAIN, RIGHT, "-string", &mapping])
                    .status()
                    .is_ok_and(|status| status.success());
                if written {
                    eprintln!("djay will use the display for deck D the next time it opens.");
                }
            }
        }
    });
}

fn read(key: &str) -> Option<String> {
    let output = Command::new("/usr/bin/defaults").args(["read", DOMAIN, key]).output().ok()?;
    let value = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (output.status.success() && !value.is_empty()).then_some(value)
}

/// The mapping to give the right display: djay's own one, already in use on the left. A choice
/// made for the right display is never replaced.
fn missing_mapping(left: Option<String>, right: Option<String>) -> Option<String> {
    left.filter(|mapping| right.is_none() && mapping.ends_with(MAPPING))
}

#[test]
fn only_a_missing_right_display_takes_the_left_mapping() {
    let mapping = || Some(format!("/Applications/djay Pro.app/{MAPPING}"));
    assert_eq!(missing_mapping(mapping(), None), mapping());
    assert_eq!(missing_mapping(mapping(), Some("Mine".into())), None);
    assert_eq!(missing_mapping(Some("Other".into()), None), None);
    assert_eq!(missing_mapping(None, None), None);
}
