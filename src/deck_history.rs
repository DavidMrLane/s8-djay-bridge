//! Finds which track is on a deck from djay's play history.
//!
//! The PERFORMER feed that drives decks C/D sends no title. djay logs every track it plays in
//! its media library (`historySessionItems`), with the title, artist, length and deck number,
//! so the latest entry for a deck with the same length names the track on it.

use std::path::PathBuf;
use std::process::Command;

const DATABASE: &str = "Music/djay/djay Media Library.djayMediaLibrary/MediaLibrary.db";
const QUERY: &str = "SELECT hex(data) FROM database2 WHERE collection = 'historySessionItems' \
                     ORDER BY rowid DESC LIMIT 60;";

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryTrack {
    pub title: String,
    pub artist: Option<String>,
    /// Track length in seconds.
    pub duration: f32,
    /// djay's deck number, 1–4.
    pub deck: u8,
}

/// The latest history entry for `deck` (0-based) whose length is within 1.5 s of `duration`.
pub fn lookup(deck: usize, duration: f64) -> Option<HistoryTrack> {
    let home = std::env::var_os("HOME")?;
    let database = PathBuf::from(home).join(DATABASE);
    let output = Command::new("/usr/bin/sqlite3")
        .arg("-readonly")
        .arg(database)
        .arg(QUERY)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| decode_hex(line.trim()))
        .filter_map(|data| parse(&data))
        .find(|track| {
            usize::from(track.deck) == deck + 1
                && (f64::from(track.duration) - duration).abs() < 1.5
        })
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    (text.len() % 2 == 0)
        .then(|| {
            (0..text.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
                .collect::<Option<Vec<u8>>>()
        })
        .flatten()
}

/// Reads one `ADCHistorySessionItem`: string values are `08 <utf8> 00` followed by their key
/// (`08 title 00`); the length is a little-endian f32 just before `08 duration 00`; the deck
/// number is `0F <n>` before `08 deckNumber 00`, or deck 1 when that pair is absent.
fn parse(data: &[u8]) -> Option<HistoryTrack> {
    let string_value = |key: &[u8]| -> Option<String> {
        let mut marker = vec![0x00, 0x08];
        marker.extend_from_slice(key);
        marker.push(0x00);
        let end = find(data, &marker)?;
        let start = data[..end].iter().rposition(|&b| b == 0x08)? + 1;
        let text = String::from_utf8(data[start..end].to_vec()).ok()?;
        let text = text.trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let title = string_value(b"title")?;
    let artist = string_value(b"artist");
    let at = find(data, b"\x08duration\x00")?;
    let duration = f32::from_le_bytes(data.get(at.checked_sub(4)?..at)?.try_into().ok()?);
    let deck_at = find(data, b"\x08deckNumber\x00")?;
    let deck = match data.get(deck_at.checked_sub(2)?..deck_at)? {
        [0x0f, n] if (1..=4).contains(n) => *n,
        _ => 1,
    };
    (duration.is_finite() && duration > 0.0).then_some(HistoryTrack {
        title,
        artist,
        duration,
        deck,
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, artist: &str, duration: f32, deck: Option<u8>) -> Vec<u8> {
        let mut data = b"TSAF\x03\x00ADCHistorySessionItem\x00\x05\x02\x08".to_vec();
        data.extend(title.as_bytes());
        data.extend(b"\x00\x08title\x00\x08");
        data.extend(artist.as_bytes());
        data.extend(b"\x00\x08artist\x00\x13\x00\x00\x00");
        data.extend(duration.to_le_bytes());
        data.extend(b"\x08duration\x00\x00\x08titleID\x00");
        match deck {
            Some(n) => data.extend([0x0f, n]),
            None => data.push(0x2d),
        }
        data.extend(b"\x08deckNumber\x00");
        data
    }

    #[test]
    fn reads_title_artist_length_and_deck() {
        let track = parse(&item(
            "City Lights (Super Maxi)",
            "William Pitt",
            490.45,
            Some(3),
        ))
        .unwrap();
        assert_eq!(track.title, "City Lights (Super Maxi)");
        assert_eq!(track.artist.as_deref(), Some("William Pitt"));
        assert!((track.duration - 490.45).abs() < 0.01);
        assert_eq!(track.deck, 3);
        assert_eq!(
            parse(&item("Only You", "Yazoo", 200.0, None)).unwrap().deck,
            1
        );
    }
}
