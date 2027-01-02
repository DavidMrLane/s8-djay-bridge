use encdr_skia::{AlphaType, ColorType, Image, ImageInfo, SkiaGpuContext};
use std::collections::BTreeMap;

const OVERVIEW_WIDTH: usize = 240;
const OVERVIEW_HEIGHT: usize = 16;
const OVERVIEW_PACKET_SIZE: usize = 512;
pub const DETAIL_WIDTH: usize = 30;
const DETAIL_HEIGHT: usize = 72;
pub const DETAIL_TILE_MS: f64 = 500.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Column {
    pub height: u8,
    pub color: u8,
}

#[derive(Debug)]
pub enum Update {
    Tempo {
        bpm: f64,
        percent: f64,
    },
    Playhead {
        position_ms: i32,
    },
    Overview {
        part: usize,
        pixels: Vec<u8>,
    },
    Detail {
        start_ms: u32,
        pixels: Vec<u8>,
    },
    Palette(Box<[[u8; 3]; 256]>),
    ClearDetail,
    /// The deck's loop: start and end in track milliseconds, and whether it is engaged.
    Loop {
        start_ms: i32,
        end_ms: i32,
        active: bool,
    },
    /// The deck's beat grid: beat times in seconds (empty when the deck has none yet).
    BeatGrid(Vec<f32>),
    /// The deck's eight hot cues: position in ms and ARGB colour, `None` where unset.
    HotCues([Option<(i32, u32)>; 8]),
    /// Track details for the deck: title (when djay fills it), BPM, Camelot key, length in ms.
    DeckInfo {
        title: Option<String>,
        bpm: Option<f64>,
        key: Option<String>,
        duration_ms: Option<u32>,
    },
    /// A row of the PERFORMER's library list (row 3 is the highlighted one): "Title - Artist".
    BrowseRow {
        row: u8,
        title: String,
        artist: Option<String>,
    },
}

/// UTF-16LE text up to its first NUL.
fn utf16_text(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    let text = String::from_utf16(&units).ok()?;
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// ASCII text up to its first NUL.
fn ascii_text(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn decode(frame: &[u8]) -> Option<(usize, Update)> {
    if !frame.starts_with(&[0xf0, 0, 0, 0x17, 0, 0, 5]) || frame.last() != Some(&0xf7) {
        return None;
    }
    let kind = *frame.get(7)?;
    if !matches!(kind, 1 | 2 | 4 | 5 | 7 | 9 | 16 | 36 | 49 | 0x30) {
        return None;
    }
    let packed = frame.get(12..frame.len() - 1)?;
    if packed.len() != (usize::from(frame[10]) << 7 | usize::from(frame[11])) {
        return None;
    }
    let body = crate::telemetry::unpack_7bit(packed)?;
    if kind == 0x30 && body.len() == 1024 {
        let palette = std::array::from_fn(|index| {
            let at = index * 4;
            // The device palette stores a little-endian 0x00RRGGBB word.
            [body[at + 2], body[at + 1], body[at]]
        });
        return Some((2, Update::Palette(Box::new(palette))));
    }
    let deck = usize::from(*body.first()?);
    if !(2..=3).contains(&deck) {
        return None;
    }
    let update = match kind {
        4 => {
            let bpm = decimal(body.get(1..8)?)?;
            let percent = decimal(body.get(8..15)?)?;
            if bpm <= 0.0 {
                return None;
            }
            Update::Tempo { bpm, percent }
        }
        5 if body.len() == 15 => Update::Playhead {
            // The first word advances with packet time. The second follows
            // the track and moves backward on reverse scrubs.
            position_ms: i32::from_le_bytes(body.get(5..9)?.try_into().ok()?),
        },
        7 => {
            let part = usize::from(u16::from_le_bytes(body.get(1..3)?.try_into().ok()?));
            let size = usize::from(u16::from_le_bytes(body.get(3..5)?.try_into().ok()?));
            let offset = part.checked_sub(1)?.checked_mul(OVERVIEW_PACKET_SIZE)?;
            if size == 0
                || size > OVERVIEW_PACKET_SIZE
                || offset + size > OVERVIEW_WIDTH * OVERVIEW_HEIGHT
            {
                return None;
            }
            Update::Overview {
                part,
                pixels: body.get(5..5 + size)?.to_vec(),
            }
        }
        // Loop packet: state (1 = set but off, 2 = engaged), then start and end in ms.
        // djay sends start 0 / end -1000 when the deck has no loop.
        16 => Update::Loop {
            start_ms: i32::from_le_bytes(body.get(2..6)?.try_into().ok()?),
            end_ms: i32::from_le_bytes(body.get(6..10)?.try_into().ok()?),
            active: *body.get(1)? == 2,
        },
        49 => Update::BeatGrid(beat_grid(body.get(1..)?)),
        // Deck info: UTF-16 title in 1..193, ASCII BPM at 193, UTF-16 Camelot key at 199,
        // track length in ms (i32) at 245.
        1 if body.len() >= 249 => Update::DeckInfo {
            title: utf16_text(&body[1..193]),
            bpm: ascii_text(&body[193..199])
                .and_then(|text| text.parse::<f64>().ok())
                .filter(|bpm| *bpm > 0.0),
            key: utf16_text(&body[199..245]),
            duration_ms: Some(u32::from_le_bytes(body[245..249].try_into().ok()?))
                .filter(|ms| *ms > 0),
        },
        // Library row: "Title - Artist" (UTF-16) in 1..257, artist alone from 257.
        36 if body.len() >= 300 => {
            let artist = utf16_text(&body[257..body.len() - 8]);
            let mut title = utf16_text(&body[1..257])?;
            if let Some(artist) = &artist
                && let Some(stripped) = title.strip_suffix(&format!(" - {artist}"))
            {
                title = stripped.to_string();
            }
            Update::BrowseRow {
                row: body[0],
                title,
                artist,
            }
        }
        // Hot cues: eight ARGB colours, then eight positions in ms. Colour 0 = no cue.
        2 => {
            let word = |index: usize| -> Option<u32> {
                Some(u32::from_le_bytes(
                    body.get(1 + 4 * index..5 + 4 * index)?.try_into().ok()?,
                ))
            };
            let mut cues = [None; 8];
            for (pad, cue) in cues.iter_mut().enumerate() {
                let color = word(pad)?;
                if color != 0 {
                    *cue = Some((word(8 + pad)? as i32, color));
                }
            }
            Update::HotCues(cues)
        }
        9 if body.get(1)? & 0x80 != 0 => Update::ClearDetail,
        9 => {
            let start_ms = u32::from_le_bytes(body.get(2..6)?.try_into().ok()?);
            let pixels = body.get(10..10 + DETAIL_WIDTH * DETAIL_HEIGHT)?.to_vec();
            Update::Detail { start_ms, pixels }
        }
        _ => return None,
    };
    Some((deck, update))
}

/// Decodes the PERFORMER beat grid: up to 256 little-endian (i32 ms, i32) pairs. Each anchor's
/// second value is the number of beats until the next anchor; the last anchor instead carries the
/// tempo as an f32 BPM, and the grid continues at that tempo. Unused pairs are zero.
fn beat_grid(bytes: &[u8]) -> Vec<f32> {
    /// How far past the last anchor the grid is extended at its tempo.
    const TAIL_SECONDS: f32 = 600.0;
    let anchors: Vec<(i32, [u8; 4])> = bytes
        .chunks_exact(8)
        .map(|pair| {
            let ms = i32::from_le_bytes(pair[..4].try_into().unwrap());
            (ms, pair[4..].try_into().unwrap())
        })
        .take_while(|&(ms, value)| ms != 0 || value != [0; 4])
        .collect();
    let mut beats = Vec::new();
    for pair in anchors.windows(2) {
        let ((start, count), (end, _)) = (pair[0], pair[1]);
        let count = i32::from_le_bytes(count);
        if !(1..=512).contains(&count) || end <= start {
            return Vec::new();
        }
        for step in 0..count {
            beats.push((start as f32 + (end - start) as f32 * step as f32 / count as f32) / 1000.0);
        }
    }
    if let Some(&(last, bpm)) = anchors.last() {
        let bpm = f32::from_le_bytes(bpm);
        let start = last as f32 / 1000.0;
        beats.push(start);
        if bpm.is_finite() && (40.0..=300.0).contains(&bpm) {
            let step = 60.0 / bpm;
            let mut time = start + step;
            while time < start + TAIL_SECONDS {
                beats.push(time);
                time += step;
            }
        }
    }
    beats
}

fn decimal(bytes: &[u8]) -> Option<f64> {
    let text: String = std::str::from_utf8(bytes)
        .ok()?
        .chars()
        .filter(|ch| !matches!(ch, '\0' | ' ' | '%'))
        .collect();
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(value)
}

fn waveform_column(pixels: &[u8], width: usize, x: usize) -> Column {
    let samples = pixels.iter().skip(x).step_by(width).copied();
    let height = samples.clone().filter(|&pixel| pixel != 0).count() as u8;
    let color = samples
        .filter(|&pixel| pixel != 0)
        .nth(usize::from(height) / 2)
        .unwrap_or(0);
    Column { height, color }
}

#[derive(Default)]
pub struct DeckDisplay {
    pub tempo: Option<(f64, f64)>,
    pub playhead_ms: Option<i32>,
    overview_parts: BTreeMap<usize, Vec<u8>>,
    overview_pixels: Vec<u8>,
    pub overview: Vec<Column>,
    pub accumulated_overview: Vec<Column>,
    pub overview_image: Option<Image>,
    pub detail: BTreeMap<u32, Tile>,
    pub initial_detail_ms: Option<u32>,
    /// Engaged loop (start, end) in track milliseconds.
    pub loop_ms: Option<(i32, i32)>,
    /// Beat grid sent live by djay for this deck.
    pub grid: Option<std::sync::Arc<crate::beatgrid::Grid>>,
    /// Hot cues (position in ms, ARGB colour) by pad.
    pub cues: [Option<(i32, u32)>; 8],
    /// Time one detail tile covers, learned from the spacing of tile starts.
    observed_tile_ms: Option<u32>,
}

impl DeckDisplay {
    /// Milliseconds one 30-column detail tile covers. djay 6 sends 1000 ms tiles; earlier
    /// versions were seen with 500 ms, so it is learned from the tiles themselves.
    pub fn tile_ms(&self) -> f64 {
        f64::from(self.observed_tile_ms.unwrap_or(DETAIL_TILE_MS as u32))
    }
}

pub struct Tile {
    pixels: Vec<u8>,
    pub columns: [Column; DETAIL_WIDTH],
    pub image: Option<Image>,
}

fn waveform_image(
    pixels: &[u8],
    width: usize,
    height: usize,
    palette: &[[u8; 3]; 256],
) -> Option<Image> {
    // djay's tiles are small palette images; scaled up on screen they look blocky. Upscale them
    // here with bilinear filtering (premultiplied, so edges fade instead of darkening).
    const SCALE: usize = 3;
    let source: Vec<[f32; 4]> = pixels
        .iter()
        .map(|&index| {
            if index == 0 {
                [0.0; 4]
            } else {
                let [r, g, b] = palette[usize::from(index)];
                [f32::from(r), f32::from(g), f32::from(b), 255.0]
            }
        })
        .collect();
    if source.len() < width * height || width == 0 || height == 0 {
        return None;
    }
    let (out_w, out_h) = (width * SCALE, height * SCALE);
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for oy in 0..out_h {
        let sy = ((oy as f32 + 0.5) / SCALE as f32 - 0.5).clamp(0.0, (height - 1) as f32);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(height - 1);
        for ox in 0..out_w {
            let sx = ((ox as f32 + 0.5) / SCALE as f32 - 0.5).clamp(0.0, (width - 1) as f32);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(width - 1);
            let px = |x: usize, y: usize| source[y * width + x];
            let mut out = [0.0f32; 4];
            for (weight, p) in [
                ((1.0 - fx) * (1.0 - fy), px(x0, y0)),
                (fx * (1.0 - fy), px(x1, y0)),
                ((1.0 - fx) * fy, px(x0, y1)),
                (fx * fy, px(x1, y1)),
            ] {
                let alpha = p[3] / 255.0;
                out[0] += weight * p[0] * alpha;
                out[1] += weight * p[1] * alpha;
                out[2] += weight * p[2] * alpha;
                out[3] += weight * p[3];
            }
            rgba.extend(out.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    let (width, height) = (out_w, out_h);
    let dimensions = (width as i32, height as i32);
    let info = ImageInfo::new(dimensions, ColorType::RGBA8888, AlphaType::Premul, None);
    let mut surface = SkiaGpuContext::cpu()
        .create_surface(dimensions.0, dimensions.1)
        .ok()?;
    surface
        .canvas()
        .write_pixels(&info, &rgba, width * 4, (0, 0))
        .then(|| surface.image_snapshot())
}

impl DeckDisplay {
    pub fn refresh_palette(&mut self, palette: &[[u8; 3]; 256]) {
        if self.overview_pixels.len() == OVERVIEW_WIDTH * OVERVIEW_HEIGHT {
            self.overview_image = waveform_image(
                &self.overview_pixels,
                OVERVIEW_WIDTH,
                OVERVIEW_HEIGHT,
                palette,
            );
        }
        for tile in self.detail.values_mut() {
            tile.image = waveform_image(&tile.pixels, DETAIL_WIDTH, DETAIL_HEIGHT, palette);
        }
    }

    pub fn clear_overview(&mut self) {
        tracing::debug!(target: "s8_overview", parts = self.overview_parts.len(), "Overview cleared");
        self.overview_parts.clear();
        self.overview_pixels.clear();
        self.overview.clear();
        self.overview_image = None;
        self.accumulated_overview.clear();
    }

    pub fn apply(
        &mut self,
        update: Update,
        palette: Option<&[[u8; 3]; 256]>,
        duration: Option<f64>,
    ) {
        match update {
            Update::Tempo { bpm, percent } => self.tempo = Some((bpm, percent)),
            Update::Playhead { position_ms } => self.playhead_ms = Some(position_ms),
            Update::HotCues(cues) => self.cues = cues,
            Update::DeckInfo { .. } | Update::BrowseRow { .. } => {}
            Update::BeatGrid(beats) => {
                // Anchors fall on bar lines, so the first beat starts a bar.
                self.grid = (!beats.is_empty()).then(|| {
                    std::sync::Arc::new(crate::beatgrid::Grid {
                        title: String::new(),
                        beats,
                        first_downbeat: 0,
                        beats_per_bar: 4,
                        overview: Vec::new(),
                        levels: Vec::new(),
                        levels_rate: 0.0,
                    })
                });
            }
            Update::Loop {
                start_ms,
                end_ms,
                active,
            } => {
                self.loop_ms = (active && end_ms > start_ms).then_some((start_ms, end_ms));
            }
            Update::Overview { part, pixels } => {
                let total = OVERVIEW_WIDTH * OVERVIEW_HEIGHT;
                let count = total.div_ceil(OVERVIEW_PACKET_SIZE);
                if self.overview_parts.get(&part) == Some(&pixels) {
                    return;
                }
                self.overview_parts.insert(part, pixels);
                tracing::debug!(target: "s8_overview", part, parts = self.overview_parts.len(), of = count, "Overview part");
                if self.overview_parts.len() == count {
                    let pixels: Vec<_> = self.overview_parts.values().flatten().copied().collect();
                    if pixels.len() != total {
                        return;
                    }
                    self.overview_pixels = pixels;
                    self.overview = (0..OVERVIEW_WIDTH)
                        .map(|x| waveform_column(&self.overview_pixels, OVERVIEW_WIDTH, x))
                        .collect();
                    self.overview_image = palette.and_then(|p| {
                        waveform_image(&self.overview_pixels, OVERVIEW_WIDTH, OVERVIEW_HEIGHT, p)
                    });
                }
            }
            Update::Detail { start_ms, pixels } => {
                if pixels.iter().any(|&pixel| pixel != 0) {
                    self.initial_detail_ms.get_or_insert(start_ms);
                }
                if self
                    .detail
                    .get(&start_ms)
                    .is_some_and(|tile| tile.pixels == pixels)
                {
                    return;
                }
                if self.detail.len() >= 256 && !self.detail.contains_key(&start_ms) {
                    if let Some((&oldest, _)) = self
                        .detail
                        .iter()
                        .max_by_key(|&(&start, _)| start.abs_diff(start_ms))
                    {
                        self.detail.remove(&oldest);
                    }
                }
                // Learn the tile length: the smallest gap between neighbouring tile starts.
                let neighbours = [
                    self.detail
                        .range(..start_ms)
                        .next_back()
                        .map(|(&start, _)| start_ms - start),
                    self.detail
                        .range(start_ms + 1..)
                        .next()
                        .map(|(&start, _)| start - start_ms),
                ];
                for gap in neighbours
                    .into_iter()
                    .flatten()
                    .filter(|gap| (250..=4000).contains(gap))
                {
                    if self.observed_tile_ms.is_none_or(|current| gap < current) {
                        self.observed_tile_ms = Some(gap);
                    }
                }
                let columns = std::array::from_fn(|x| waveform_column(&pixels, DETAIL_WIDTH, x));
                if let Some(duration) =
                    duration.filter(|duration| duration.is_finite() && *duration > 0.0)
                {
                    self.accumulated_overview
                        .resize(OVERVIEW_WIDTH, Column::default());
                    for (index, &column) in columns.iter().enumerate() {
                        let ms = f64::from(start_ms)
                            + index as f64 * self.tile_ms() / DETAIL_WIDTH as f64;
                        let bin = (ms / (duration * 1000.0) * OVERVIEW_WIDTH as f64) as usize;
                        if let Some(peak) = self.accumulated_overview.get_mut(bin)
                            && column.height > peak.height
                        {
                            *peak = column;
                        }
                    }
                }
                let image =
                    palette.and_then(|p| waveform_image(&pixels, DETAIL_WIDTH, DETAIL_HEIGHT, p));
                self.detail.insert(
                    start_ms,
                    Tile {
                        pixels,
                        columns,
                        image,
                    },
                );
            }
            Update::ClearDetail => {
                self.detail.clear();
                self.observed_tile_ms = None;
                self.playhead_ms = None;
                self.initial_detail_ms = None;
            }
            Update::Palette(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_bitmap_keeps_different_colors_in_one_column() {
        let mut palette_body = [0_u8; 1024];
        palette_body[2 * 4 + 2] = 255;
        palette_body[3 * 4] = 255;
        let Some((_, Update::Palette(palette))) = decode(&frame(0x30, &palette_body)) else {
            panic!("expected a PERFORMER palette");
        };
        // Tiles are upscaled 3x with smoothing: the top rows stay red, the bottom rows blue.
        let image = waveform_image(&[2, 3], 1, 2, &palette).unwrap();
        assert_eq!((image.width(), image.height()), (3, 6));
        let info = ImageInfo::new((3, 6), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let mut pixels = [0; 3 * 6 * 4];
        let mut surface = SkiaGpuContext::cpu().create_surface(3, 6).unwrap();
        surface.canvas().draw_image(&image, (0, 0), None);
        assert!(surface.read_pixels(&info, &mut pixels, 3 * 4, (0, 0)));
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[pixels.len() - 4..], &[0, 0, 255, 255]);
    }

    fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
        let payload = crate::telemetry::pack_7bit(body);
        let mut frame = vec![0xf0, 0, 0, 0x17, 0, 0, 5, kind];
        for size in [payload.len() + 2, payload.len()] {
            frame.extend([(size >> 7) as u8, (size & 0x7f) as u8]);
        }
        frame.extend(payload);
        frame.push(0xf7);
        frame
    }

    #[test]
    fn overview_survives_detail_cache_eviction_and_reset() {
        let mut display = DeckDisplay::default();
        let palette = None;
        let duration = Some(200.0);
        for tile in 0..257 {
            display.apply(
                Update::Detail {
                    start_ms: tile * 500,
                    pixels: vec![2; DETAIL_WIDTH * DETAIL_HEIGHT],
                },
                palette,
                duration,
            );
        }
        assert!(!display.detail.contains_key(&0));
        display.apply(Update::ClearDetail, palette, duration);
        assert_eq!(display.accumulated_overview[0].color, 2);
        display.clear_overview();
        assert!(display.accumulated_overview.is_empty());
    }

    #[test]
    fn playhead_follows_track_position_when_packet_time_advances() {
        let mut display = DeckDisplay::default();
        // Consecutive packets from the reverse scrub on deck D.
        for (body, expected_ms) in [
            ([3, 144, 93, 0, 0, 75, 76, 0, 0, 17, 2, 0, 0, 0, 0], 19_531),
            ([3, 165, 93, 0, 0, 72, 76, 0, 0, 15, 2, 0, 0, 0, 0], 19_528),
        ] {
            let Some((3, update)) = decode(&frame(5, &body)) else {
                panic!("expected a Deck D playhead packet");
            };
            display.apply(update, None, None);
            assert_eq!(display.playhead_ms, Some(expected_ms));
        }
        display.apply(Update::ClearDetail, None, None);
        assert_eq!(display.playhead_ms, None);
    }

    #[test]
    fn decodes_tempo_and_detail_for_alternate_decks() {
        let tempo = frame(4, b"\x02\x31\x32\x38.5\0\0- 1.5\0\0");
        assert!(matches!(
            decode(&tempo),
            Some((
                2,
                Update::Tempo {
                    bpm: 128.5,
                    percent: -1.5
                }
            ))
        ));

        let mut body = vec![3, 4, 0x68, 0x42, 0, 0, 1, 0, 0x70, 0x08];
        body.resize(10 + DETAIL_WIDTH * DETAIL_HEIGHT, 0);
        body[10 + 3] = 0x5e;
        body[10 + DETAIL_WIDTH + 3] = 0x5e;
        let Some((3, Update::Detail { start_ms, pixels })) = decode(&frame(9, &body)) else {
            panic!("expected a Deck D waveform tile");
        };
        assert_eq!(start_ms, 17_000);
        let column = waveform_column(&pixels, DETAIL_WIDTH, 3);
        assert_eq!(column.height, 2);
        assert_eq!(column.color, 0x5e);
    }
}

#[cfg(test)]
mod beat_grid_tests {
    use super::beat_grid;

    #[test]
    fn interpolates_anchors_and_extends_at_the_last_tempo() {
        let mut bytes = Vec::new();
        for (ms, value) in [
            (105i32, 4i32.to_le_bytes()),
            (2019, 4i32.to_le_bytes()),
            (3952, 125.0f32.to_le_bytes()),
        ] {
            bytes.extend(ms.to_le_bytes());
            bytes.extend(value);
        }
        bytes.extend([0; 16]);
        let beats = beat_grid(&bytes);
        assert!((beats[0] - 0.105).abs() < 1e-4);
        assert!((beats[4] - 2.019).abs() < 1e-4);
        assert!((beats[8] - 3.952).abs() < 1e-4);
        assert!((beats[9] - 4.432).abs() < 1e-3);
    }

    #[test]
    fn an_empty_grid_has_no_beats() {
        assert!(beat_grid(&[0; 2048]).is_empty());
    }
}

#[cfg(test)]
mod text_tests {
    use super::{ascii_text, utf16_text};

    #[test]
    fn reads_utf16_and_ascii_fields() {
        let mut title = Vec::new();
        for unit in "11B".encode_utf16() {
            title.extend(unit.to_le_bytes());
        }
        title.extend([0, 0, 0, 0]);
        assert_eq!(utf16_text(&title).as_deref(), Some("11B"));
        assert_eq!(ascii_text(b"105\0\0\0").as_deref(), Some("105"));
        assert_eq!(utf16_text(&[0; 8]), None);
    }
}
