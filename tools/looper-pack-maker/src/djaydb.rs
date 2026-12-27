//! Renames a Looper pack's loops in djay's own library, so djay shows your names.
//!
//! djay takes each loop's name from its library database (`MediaLibrary.db`, a YapDatabase),
//! not from the pack's index.json: collection `contentPackMediaItems`, one record per loop.
//! A record is a "TSAF" blob of tokens; strings are `0x08 text 0x00` (value, then key), and
//! after `contentPackUUID` comes the bpm number: `0x13`, zero padding, 4 bytes, `0x08bpm`.
//! The 4 bytes start at an offset divisible by 4, so a name of another length needs new
//! padding — without it djay drops the loop.

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

const UUID_KEY: &[u8] = b"contentPackUUID\x00";
const FILE_KEY: &[u8] = b"\x00\x08fileName\x00";

/// djay's library database.
pub fn library() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("no home folder")?;
    Ok(PathBuf::from(home).join("Music/djay/djay Media Library.djayMediaLibrary/MediaLibrary.db"))
}

/// The loop's file name in a record.
fn file_name(data: &[u8]) -> Option<(usize, usize)> {
    let end = find(data, FILE_KEY, 0)?;
    let start = data[..end].iter().rposition(|&b| b == 0x08)? + 1;
    Some((start, end))
}

/// The record with its file name replaced and the bpm number re-aligned.
pub fn rename_record(data: &[u8], new_name: &str) -> Option<Vec<u8>> {
    let (start, end) = file_name(data)?;
    let mut out = Vec::with_capacity(data.len() + new_name.len());
    out.extend_from_slice(&data[..start]);
    out.extend_from_slice(new_name.as_bytes());
    out.extend_from_slice(&data[end..]);
    let j = find(&out, UUID_KEY, 0)? + UUID_KEY.len();
    let k = find(&out, b"\x08bpm\x00", j)?;
    if out.get(j) != Some(&0x13) || k < j + 5 {
        return None;
    }
    let value = out[k - 4..k].to_vec();
    let mut fixed = out[..j].to_vec();
    fixed.push(0x13);
    fixed.extend(std::iter::repeat_n(0u8, (3 - j % 4) % 4));
    fixed.extend_from_slice(&value);
    fixed.extend_from_slice(&out[k..]);
    Some(fixed)
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

/// Copies the database files into `dir` before they are changed.
fn back_up(db: &Path, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for suffix in ["", "-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{suffix}", db.display()));
        if src.exists() {
            let name = src.file_name().context("bad database path")?;
            std::fs::copy(&src, dir.join(name)).with_context(|| format!("could not back up {}", src.display()))?;
        }
    }
    Ok(())
}

/// Renames the pack's loops in djay's library, `(current, new)` file names. djay must be
/// closed. A copy of the database goes to `backup_dir` first. Returns how many changed.
pub fn rename_loops(db: &Path, pack_id: &str, renames: &[(String, String)], backup_dir: &Path) -> Result<usize> {
    let renames: Vec<_> = renames.iter().filter(|(a, b)| a != b).collect();
    if renames.is_empty() {
        return Ok(0);
    }
    if !db.exists() {
        bail!("djay's library was not found at {}", db.display());
    }
    back_up(db, backup_dir)?;
    let mut conn = Connection::open(db).context("could not open djay's library")?;
    let marker = [b"\x08", pack_id.as_bytes(), b"\x00\x08", UUID_KEY].concat();
    let tx = conn.transaction()?;
    let mut changed = 0;
    {
        let mut select = tx.prepare(
            "select rowid, data from database2 where collection = 'contentPackMediaItems' and instr(data, ?1) > 0",
        )?;
        let rows: Vec<(i64, Vec<u8>)> =
            select.query_map(params![marker], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let mut pending: Vec<(i64, Vec<u8>)> = Vec::new();
        for (rowid, data) in rows {
            let Some((start, end)) = file_name(&data) else { continue };
            let current = String::from_utf8_lossy(&data[start..end]).to_string();
            if let Some((_, new)) = renames.iter().find(|(old, _)| *old == current) {
                let record = rename_record(&data, new).with_context(|| format!("unexpected djay record for {current}"))?;
                pending.push((rowid, record));
            }
        }
        if pending.len() != renames.len() {
            bail!("djay's library has {} of this pack's {} loops; nothing was renamed", pending.len(), renames.len());
        }
        for (rowid, record) in pending {
            tx.execute("update database2 set data = ?1 where rowid = ?2", params![record, rowid])?;
            changed += 1;
        }
    }
    tx.commit()?;
    let _ = conn.query_row("pragma wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    Ok(changed)
}

/// A loop record as djay writes it, for tests.
#[cfg(test)]
pub fn test_record(name: &str, pack_id: &str) -> Vec<u8> {
    let mut data = b"TSAF\x03\x00\x03\x00\x01\x00\x00\x00\x00\x00\x00\x00\n\x00\x00\x00+\x08ADCContentPackMediaItem\x00\x0871e8a974a873b1e8d79d69cd5c3ebba3\x00\x08uuid\x00\x08".to_vec();
    data.extend_from_slice(name.as_bytes());
    data.extend_from_slice(b"\x00\x08fileName\x00\x08Drums\x00\x08category\x00\x08");
    data.extend_from_slice(pack_id.as_bytes());
    data.extend_from_slice(b"\x00\x08contentPackUUID\x00");
    let j = data.len();
    data.push(0x13);
    data.extend(std::iter::repeat_n(0u8, (3 - j % 4) % 4));
    data.extend_from_slice(&[0, 0, 0, 0]);
    data.extend_from_slice(b"\x08bpm\x00\x00");
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str) -> Vec<u8> {
        test_record(name, "looper-pack-deep-analog-techno-128")
    }

    #[test]
    fn same_name_gives_the_same_record() {
        // Real djay records for "Kicks 1.flac" (194 bytes, 7 zero bytes) and "Snares 3.flac" (6).
        assert_eq!(record("Kicks 1.flac").len(), 194);
        assert_eq!(record("Snares 3.flac").len(), 194);
        assert_eq!(rename_record(&record("Kicks 1.flac"), "Kicks 1.flac").unwrap(), record("Kicks 1.flac"));
    }

    #[test]
    fn new_names_are_realigned() {
        for name in ["Kick 135 Bpm 1.flac", "Loop 1 135 bpm 3.flac", "Tambora Slap 135 Bpm 5.flac", "Conga 1 135 Bpm 1.flac"] {
            assert_eq!(rename_record(&record("Kicks 1.flac"), name).unwrap(), record(name), "{name}");
        }
    }

    #[test]
    fn renames_in_a_database() {
        let root = std::env::temp_dir().join("lpm-db-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("MediaLibrary.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("create table database2 (rowid integer primary key, collection text, key text, data blob, metadata blob)").unwrap();
        conn.execute("insert into database2 (collection, key, data) values ('contentPackMediaItems', 'a', ?1)", params![record("Kicks 1.flac")]).unwrap();
        drop(conn);
        let n = rename_loops(&db, "looper-pack-deep-analog-techno-128", &[("Kicks 1.flac".into(), "My Kick 1.flac".into())], &root.join("backup")).unwrap();
        assert_eq!(n, 1);
        let data: Vec<u8> = Connection::open(&db).unwrap().query_row("select data from database2", [], |r| r.get(0)).unwrap();
        assert_eq!(data, record("My Kick 1.flac"));
        assert!(root.join("backup/MediaLibrary.db").exists());
        // A loop djay doesn't have: nothing changes.
        assert!(rename_loops(&db, "looper-pack-deep-analog-techno-128", &[("Nope.flac".into(), "X.flac".into())], &root.join("b2")).is_err());
    }
}
