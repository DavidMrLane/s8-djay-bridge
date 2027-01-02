//! Cover art for decks C/D when the track was loaded in djay itself.
//!
//! The PERFORMER feed that drives decks C/D sends no artwork. Once the bridge knows the track's
//! title, it looks for the audio file's location in djay's media library and reads the picture
//! embedded in the file: an ID3v2 `APIC`/`PIC` frame (MP3, AIFF, WAV), an MP4 `covr` atom
//! (M4A/AAC/ALAC) or a FLAC `PICTURE` block.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};

const DATABASE: &str = "Music/djay/djay Media Library.djayMediaLibrary/MediaLibrary.db";
/// Embedded pictures larger than this are skipped.
const MAX_PICTURE: usize = 8 * 1024 * 1024;
const AUDIO_EXTENSIONS: [&str; 9] = [
    "mp3", "m4a", "mp4", "aac", "alac", "flac", "aif", "aiff", "wav",
];

pub struct Request {
    pub deck: usize,
    pub title: String,
    pub artist: Option<String>,
}

/// Starts the lookup thread. The reply carries the deck, the title it was asked for and the
/// encoded picture (JPEG or PNG).
pub fn spawn() -> (Sender<Request>, Receiver<(usize, String, Vec<u8>)>) {
    let (request_tx, request_rx) = channel::<Request>();
    let (reply_tx, reply_rx) = channel();
    std::thread::spawn(move || {
        while let Ok(request) = request_rx.recv() {
            let picture = find_audio_file(&request.title, request.artist.as_deref())
                .and_then(|path| embedded_picture(&path));
            match picture {
                Some(picture) => {
                    if reply_tx
                        .send((request.deck, request.title, picture))
                        .is_err()
                    {
                        return;
                    }
                }
                None => tracing::debug!(
                    target: "s8_cover_art",
                    deck = request.deck + 1,
                    title = %request.title,
                    "No embedded cover art found"
                ),
            }
        }
    });
    (request_tx, reply_rx)
}

/// Finds the track's file from djay's media library. djay keeps its records as archived blobs;
/// rather than depend on their layout, this takes the rows that mention the title, pulls every
/// file path or `file://` URL out of them and keeps the first audio file that exists, preferring
/// rows that also mention the artist.
pub(crate) fn find_audio_file(title: &str, artist: Option<&str>) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let database = PathBuf::from(home).join(DATABASE);
    let query = format!(
        "SELECT hex(data) FROM database2 WHERE instr(data, CAST('{}' AS BLOB)) > 0 \
         AND (instr(data, CAST('file://' AS BLOB)) > 0 OR instr(data, CAST('/Volumes/' AS BLOB)) > 0 \
         OR instr(data, CAST('/Users/' AS BLOB)) > 0) LIMIT 40;",
        title.replace('\'', "''")
    );
    let output = Command::new("/usr/bin/sqlite3")
        .arg("-readonly")
        .arg(database)
        .arg(query)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let rows: Vec<Vec<u8>> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| decode_hex(line.trim()))
        .collect();
    let mentions_artist =
        |row: &[u8]| artist.is_some_and(|artist| find(row, artist.as_bytes()).is_some());
    let (with_artist, others): (Vec<_>, Vec<_>) = rows.iter().partition(|row| mentions_artist(row));
    with_artist
        .into_iter()
        .chain(others)
        .flat_map(|row| audio_paths(row))
        .find(|path| path.is_file())
}

/// Every audio file path in a blob: `file://` URLs (percent-decoded) and plain absolute paths
/// under /Users or /Volumes, each running to the next NUL or control byte.
fn audio_paths(data: &[u8]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let rest = &data[at..];
        let start = [&b"file://"[..], b"/Users/", b"/Volumes/"]
            .iter()
            .filter_map(|prefix| find(rest, prefix).map(|i| (i, *prefix)))
            .min_by_key(|&(i, _)| i);
        let Some((offset, prefix)) = start else {
            break;
        };
        let begin = at + offset;
        let end = data[begin..]
            .iter()
            .position(|&b| b < 0x20)
            .map_or(data.len(), |n| begin + n);
        let raw = &data[begin..end];
        let text = if prefix == b"file://" {
            percent_decode(&raw[7..])
        } else {
            raw.to_vec()
        };
        if let Ok(text) = String::from_utf8(text) {
            let path = PathBuf::from(text.trim_start_matches("localhost"));
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
            {
                paths.push(path);
            }
        }
        at = end.max(begin + 1);
    }
    paths
}

fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = bytes
                .get(i + 1..i + 3)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// The front cover (or the first picture) embedded in an audio file.
pub fn embedded_picture(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 12];
    file.read_exact(&mut head).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    if &head[..3] == b"ID3" {
        id3_picture(&mut file)
    } else if &head[..4] == b"fLaC" {
        flac_picture(&mut file)
    } else if &head[4..8] == b"ftyp" {
        mp4_picture(&mut file)
    } else if &head[..4] == b"FORM" || &head[..4] == b"RIFF" {
        chunk_id3_picture(&mut file, &head[..4] == b"FORM")
    } else {
        None
    }
}

fn read_vec(file: &mut File, len: usize) -> Option<Vec<u8>> {
    if len > 64 * 1024 * 1024 {
        return None;
    }
    let mut data = vec![0; len];
    file.read_exact(&mut data).ok()?;
    Some(data)
}

fn syncsafe(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0, |n, &b| (n << 7) | usize::from(b & 0x7f))
}

fn id3_picture(file: &mut File) -> Option<Vec<u8>> {
    let header = read_vec(file, 10)?;
    let size = syncsafe(&header[6..10]);
    let tag = read_vec(file, size)?;
    parse_id3(header[3], header[5], &tag)
}

/// Finds the picture in an ID3v2 tag body (`version` 2, 3 or 4).
fn parse_id3(version: u8, flags: u8, tag: &[u8]) -> Option<Vec<u8>> {
    // Whole-tag unsynchronisation (v2.2/v2.3): undo FF 00 → FF.
    let owned;
    let tag = if flags & 0x80 != 0 && version < 4 {
        owned = unsync(tag);
        &owned[..]
    } else {
        tag
    };
    let mut at = 0;
    if version >= 3 && flags & 0x40 != 0 {
        // Extended header.
        let size = if version == 4 {
            syncsafe(tag.get(0..4)?)
        } else {
            u32::from_be_bytes(tag.get(0..4)?.try_into().ok()?) as usize + 4
        };
        at = size;
    }
    let mut first = None;
    while at + 10 <= tag.len() {
        let (id, size, frame_flags, header_len) = if version == 2 {
            let id = &tag[at..at + 3];
            let size = (usize::from(tag[at + 3]) << 16)
                | (usize::from(tag[at + 4]) << 8)
                | usize::from(tag[at + 5]);
            (id, size, 0u16, 6)
        } else {
            let id = &tag[at..at + 4];
            let size = if version == 4 {
                syncsafe(&tag[at + 4..at + 8])
            } else {
                u32::from_be_bytes(tag[at + 4..at + 8].try_into().ok()?) as usize
            };
            let frame_flags = u16::from_be_bytes([tag[at + 8], tag[at + 9]]);
            (id, size, frame_flags, 10)
        };
        if id.iter().all(|&b| b == 0) || size == 0 {
            break;
        }
        let body = tag.get(at + header_len..at + header_len + size)?;
        if id == b"APIC" || id == b"PIC" {
            let body = if version == 4 && frame_flags & 0x0002 != 0 {
                unsync(body)
            } else {
                body.to_vec()
            };
            if let Some((kind, picture)) = parse_apic(&body, version == 2) {
                if kind == 3 {
                    return Some(picture);
                }
                first.get_or_insert(picture);
            }
        }
        at += header_len + size;
    }
    first
}

fn unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        if data[i] == 0xff && data.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

/// (picture type, image bytes) from an APIC (or v2.2 PIC) frame body.
fn parse_apic(body: &[u8], v22: bool) -> Option<(u8, Vec<u8>)> {
    let encoding = *body.first()?;
    let mut at = 1;
    if v22 {
        at += 3; // image format, e.g. "JPG"
    } else {
        at += body.get(at..)?.iter().position(|&b| b == 0)? + 1; // MIME type
    }
    let kind = *body.get(at)?;
    at += 1;
    // Description, terminated by 00 (Latin-1/UTF-8) or 00 00 (UTF-16).
    let rest = body.get(at..)?;
    let skip = if encoding == 1 || encoding == 2 {
        rest.chunks_exact(2).position(|pair| pair == [0, 0])? * 2 + 2
    } else {
        rest.iter().position(|&b| b == 0)? + 1
    };
    let picture = rest.get(skip..)?;
    is_image(picture).then(|| (kind, picture.to_vec()))
}

fn is_image(data: &[u8]) -> bool {
    (data.starts_with(&[0xff, 0xd8]) || data.starts_with(b"\x89PNG")) && data.len() <= MAX_PICTURE
}

fn flac_picture(file: &mut File) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(4)).ok()?;
    let mut first = None;
    loop {
        let header = read_vec(file, 4)?;
        let last = header[0] & 0x80 != 0;
        let kind = header[0] & 0x7f;
        let len =
            (usize::from(header[1]) << 16) | (usize::from(header[2]) << 8) | usize::from(header[3]);
        if kind == 6 {
            let block = read_vec(file, len)?;
            if let Some((picture_type, picture)) = parse_flac_picture(&block) {
                if picture_type == 3 {
                    return Some(picture);
                }
                first.get_or_insert(picture);
            }
        } else {
            file.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            return first;
        }
    }
}

fn parse_flac_picture(block: &[u8]) -> Option<(u32, Vec<u8>)> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(block.get(at..at + 4)?.try_into().ok()?))
    };
    let kind = u32_at(0)?;
    let mut at = 4;
    at += 4 + u32_at(at)? as usize; // MIME
    at += 4 + u32_at(at)? as usize; // description
    at += 16; // width, height, depth, colours
    let len = u32_at(at)? as usize;
    let picture = block.get(at + 4..at + 4 + len)?;
    is_image(picture).then(|| (kind, picture.to_vec()))
}

/// Walks MP4 atoms: moov → udta → meta → ilst → covr → data.
fn mp4_picture(file: &mut File) -> Option<Vec<u8>> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let (start, len) = mp4_child(file, 0, end, b"moov")?;
    let moov = {
        file.seek(SeekFrom::Start(start)).ok()?;
        read_vec(file, len as usize)?
    };
    parse_moov(&moov)
}

/// Offset and length of the body of the first `name` atom between `from` and `to`.
fn mp4_child(file: &mut File, from: u64, to: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
    let mut at = from;
    while at + 8 <= to {
        file.seek(SeekFrom::Start(at)).ok()?;
        let header = read_vec(file, 8)?;
        let mut size = u64::from(u32::from_be_bytes(header[0..4].try_into().ok()?));
        let mut header_len = 8;
        if size == 1 {
            size = u64::from_be_bytes(read_vec(file, 8)?.try_into().ok()?);
            header_len = 16;
        } else if size == 0 {
            size = to - at;
        }
        if size < header_len {
            return None;
        }
        if &header[4..8] == name {
            return Some((at + header_len, size - header_len));
        }
        at += size;
    }
    None
}

fn parse_moov(moov: &[u8]) -> Option<Vec<u8>> {
    let udta = atom(moov, b"udta")?;
    let meta = atom(udta, b"meta")?;
    // `meta` is a full box: 4 bytes of version/flags before its children.
    let ilst = atom(meta.get(4..)?, b"ilst")?;
    let covr = atom(ilst, b"covr")?;
    let data = atom(covr, b"data")?;
    // data: 4 bytes type, 4 bytes locale, then the image.
    let picture = data.get(8..)?;
    is_image(picture).then(|| picture.to_vec())
}

fn atom<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 0;
    while at + 8 <= data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        if size < 8 {
            return None;
        }
        if &data[at + 4..at + 8] == name {
            return data.get(at + 8..at + size);
        }
        at += size;
    }
    None
}

/// AIFF (`FORM`, big-endian sizes) and WAV (`RIFF`, little-endian) keep an ID3v2 tag in an
/// `ID3 `/`id3 ` chunk.
fn chunk_id3_picture(file: &mut File, big_endian: bool) -> Option<Vec<u8>> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let mut at = 12u64;
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at)).ok()?;
        let header = read_vec(file, 8)?;
        let raw: [u8; 4] = header[4..8].try_into().ok()?;
        let size = u64::from(if big_endian {
            u32::from_be_bytes(raw)
        } else {
            u32::from_le_bytes(raw)
        });
        if header[..4].eq_ignore_ascii_case(b"id3 ") {
            let chunk = read_vec(file, size as usize)?;
            if chunk.len() < 10 || &chunk[..3] != b"ID3" {
                return None;
            }
            let tag_size = syncsafe(&chunk[6..10]);
            return parse_id3(chunk[3], chunk[5], chunk.get(10..10 + tag_size)?);
        }
        at += 8 + size + (size & 1);
    }
    None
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

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 0xff, 0xd9];

    fn write_temp(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("s8-cover-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn apic(kind: u8) -> Vec<u8> {
        let mut body = vec![0u8];
        body.extend_from_slice(b"image/jpeg\0");
        body.push(kind);
        body.extend_from_slice(b"cover\0");
        body.extend_from_slice(JPEG);
        body
    }

    #[test]
    fn reads_id3v23_front_cover() {
        let mut frames = Vec::new();
        for (id, body) in [(b"TIT2", b"\0Song".to_vec()), (b"APIC", apic(3))] {
            frames.extend_from_slice(id);
            frames.extend_from_slice(&(body.len() as u32).to_be_bytes());
            frames.extend_from_slice(&[0, 0]);
            frames.extend_from_slice(&body);
        }
        let mut file = b"ID3\x03\x00\x00".to_vec();
        let n = frames.len();
        file.extend_from_slice(&[
            (n >> 21) as u8 & 0x7f,
            (n >> 14) as u8 & 0x7f,
            (n >> 7) as u8 & 0x7f,
            n as u8 & 0x7f,
        ]);
        file.extend_from_slice(&frames);
        file.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        let path = write_temp("a.mp3", &file);
        assert_eq!(embedded_picture(&path).as_deref(), Some(JPEG));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn reads_flac_picture_block() {
        let mut block = 3u32.to_be_bytes().to_vec();
        block.extend_from_slice(&10u32.to_be_bytes());
        block.extend_from_slice(b"image/jpeg");
        block.extend_from_slice(&0u32.to_be_bytes());
        block.extend_from_slice(&[0; 16]);
        block.extend_from_slice(&(JPEG.len() as u32).to_be_bytes());
        block.extend_from_slice(JPEG);
        let mut file = b"fLaC".to_vec();
        file.extend_from_slice(&[0x00, 0, 0, 34]);
        file.extend_from_slice(&[0; 34]);
        let len = block.len();
        file.extend_from_slice(&[0x86, (len >> 16) as u8, (len >> 8) as u8, len as u8]);
        file.extend_from_slice(&block);
        let path = write_temp("b.flac", &file);
        assert_eq!(embedded_picture(&path).as_deref(), Some(JPEG));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn reads_mp4_covr() {
        fn boxed(name: &[u8], body: &[u8]) -> Vec<u8> {
            let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            out.extend_from_slice(name);
            out.extend_from_slice(body);
            out
        }
        let mut data = vec![0, 0, 0, 13, 0, 0, 0, 0];
        data.extend_from_slice(JPEG);
        let ilst = boxed(b"ilst", &boxed(b"covr", &boxed(b"data", &data)));
        let mut meta = vec![0; 4];
        meta.extend_from_slice(&ilst);
        let moov = boxed(b"moov", &boxed(b"udta", &boxed(b"meta", &meta)));
        let mut file = boxed(b"ftyp", b"M4A \0\0\0\0");
        file.extend_from_slice(&boxed(b"mdat", &[0; 32]));
        file.extend_from_slice(&moov);
        let path = write_temp("c.m4a", &file);
        assert_eq!(embedded_picture(&path).as_deref(), Some(JPEG));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn finds_paths_in_library_blobs() {
        let blob = b"\x08Song\x00\x08title\x00\x08file:///Volumes/T7RED/Music%20II/House/Song.mp3\x00\x08/Users/x/notes.txt\x00";
        assert_eq!(
            audio_paths(blob),
            vec![PathBuf::from("/Volumes/T7RED/Music II/House/Song.mp3")]
        );
    }
}
