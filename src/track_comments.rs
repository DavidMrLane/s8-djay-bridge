use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf, process::Command};

#[derive(Default)]
pub struct TrackComments(HashMap<String, HashMap<String, String>>);

impl TrackComments {
    pub fn get(&self, title: Option<&str>, artist: Option<&str>) -> Option<&str> {
        self.0
            .get(title?)?
            .get(artist.unwrap_or(""))
            .map(String::as_str)
    }
}

#[derive(Deserialize)]
struct Row {
    title: String,
    artist: String,
    comment: String,
}

pub fn load() -> TrackComments {
    const QUERY: &str = "
        SELECT c0title AS title, coalesce(c1artist, '') AS artist,
               trim(max(c5comments)) AS comment
        FROM fts_searchIndex_content
        WHERE c0title IS NOT NULL
        GROUP BY c0title, coalesce(c1artist, '')
        HAVING count(DISTINCT trim(coalesce(c5comments, ''))) = 1
            AND trim(max(c5comments)) <> ''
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
            let comment = row.comment.split_whitespace().collect::<Vec<_>>().join(" ");
            if !comment.is_empty() {
                comments
                    .0
                    .entry(row.title)
                    .or_default()
                    .insert(row.artist, comment);
            }
        }
    }
    comments
}
