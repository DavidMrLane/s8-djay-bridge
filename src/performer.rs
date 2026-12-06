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
    Tempo { bpm: f64, percent: f64 },
    Playhead { position_ms: i32 },
    Overview { part: usize, pixels: Vec<u8> },
    Detail { start_ms: u32, pixels: Vec<u8> },
    Palette(Box<[[u8; 3]; 256]>),
    ClearDetail,
}

pub fn decode(frame: &[u8]) -> Option<(usize, Update)> {
    if !frame.starts_with(&[0xf0, 0, 0, 0x17, 0, 0, 5]) || frame.last() != Some(&0xf7) {
        return None;
    }
    let kind = *frame.get(7)?;
    if !matches!(kind, 4 | 5 | 7 | 9 | 0x30) {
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
    let rgba: Vec<u8> = pixels
        .iter()
        .flat_map(|&index| {
            let [r, g, b] = palette[usize::from(index)];
            [r, g, b, if index == 0 { 0 } else { 255 }]
        })
        .collect();
    let dimensions = (width as i32, height as i32);
    let info = ImageInfo::new(dimensions, ColorType::RGBA8888, AlphaType::Unpremul, None);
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
            Update::Overview { part, pixels } => {
                let total = OVERVIEW_WIDTH * OVERVIEW_HEIGHT;
                let count = total.div_ceil(OVERVIEW_PACKET_SIZE);
                if self.overview_parts.get(&part) == Some(&pixels) {
                    return;
                }
                self.overview_parts.insert(part, pixels);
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
                let columns = std::array::from_fn(|x| waveform_column(&pixels, DETAIL_WIDTH, x));
                if let Some(duration) =
                    duration.filter(|duration| duration.is_finite() && *duration > 0.0)
                {
                    self.accumulated_overview
                        .resize(OVERVIEW_WIDTH, Column::default());
                    for (index, &column) in columns.iter().enumerate() {
                        let ms = f64::from(start_ms)
                            + index as f64 * DETAIL_TILE_MS / DETAIL_WIDTH as f64;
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
        let image = waveform_image(&[2, 3], 1, 2, &palette).unwrap();
        let info = ImageInfo::new((1, 2), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let mut pixels = [0; 8];
        let mut surface = SkiaGpuContext::cpu().create_surface(1, 2).unwrap();
        surface.canvas().draw_image(&image, (0, 0), None);
        assert!(surface.read_pixels(&info, &mut pixels, 4, (0, 0)));
        assert_eq!(pixels, [255, 0, 0, 255, 0, 0, 255, 255]);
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
