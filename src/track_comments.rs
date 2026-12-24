use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf, process::Command};

#[derive(Default)]
pub struct TrackComments(HashMap<String, HashMap<String, Metadata>>);

struct Metadata {
    comment: Option<String>,
    genre: Option<String>,
}

impl TrackComments {
    pub fn sort_text(&self, title: &str, artist: &str, kind: u8) -> Option<&str> {
        let entry = self.0.get(title)?.get(artist)?;
        match kind {
            8 => entry.genre.as_deref(),
            9 => entry.comment.as_deref(),
            _ => None,
        }
    }

    pub fn get(&self, title: Option<&str>, artist: Option<&str>) -> Option<&str> {
        self.0
            .get(title?)?
            .get(artist.unwrap_or(""))
            .and_then(|entry| entry.comment.as_deref())
            .filter(|text| !text.is_empty())
    }
}

#[derive(Deserialize)]
struct Row {
    title: String,
    artist: String,
    comment: Option<String>,
    genre: Option<String>,
}

pub fn load() -> TrackComments {
    const QUERY: &str = "
        SELECT c0title AS title, coalesce(c1artist, '') AS artist,
               CASE WHEN count(DISTINCT trim(coalesce(c5comments, ''))) = 1
                    THEN trim(coalesce(max(c5comments), '')) END AS comment,
               CASE WHEN count(DISTINCT trim(coalesce(c2genre, ''))) = 1
                    THEN trim(coalesce(max(c2genre), '')) END AS genre
        FROM fts_searchIndex_content
        WHERE c0title IS NOT NULL
        GROUP BY c0title, coalesce(c1artist, '')
    ";

    let Some(home) = std::env::var_os("HOME") else {
        return TrackComments::default();
    };
    let database =
        PathBuf::from(home).join("Music/djay/djay Media Library.djayMediaLibrary/MediaLibrary.db");
    if !database.is_file() {
        return TrackComments::default();
    }
    let Ok(output) = Command::new("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(database)
        .arg(QUERY)
        .output()
    else {
        return TrackComments::default();
    };
    if !output.status.success() || output.stdout.is_empty() {
        return TrackComments::default();
    }

    let mut comments = TrackComments::default();
    if let Ok(rows) = serde_json::from_slice::<Vec<Row>>(&output.stdout) {
        for row in rows {
            let comment = row
                .comment
                .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "));
            comments.0.entry(row.title).or_default().insert(
                row.artist,
                Metadata {
                    comment,
                    genre: row.genre,
                },
            );
        }
    }
    comments
}
