use super::*;
pub(super) fn performer_color(
    palette: Option<&[[u8; 3]; 256]>,
    index: u8,
    fallback: Color,
) -> Color {
    palette.map_or(fallback, |palette| {
        let [r, g, b] = palette[usize::from(index)];
        Color::from_rgb(r, g, b)
    })
}

/// A whole-track overview from djay's analysis file: peaks in the deck colour, the average
/// level brighter inside them.
pub(super) fn draw_analysis_overview(canvas: &Canvas, columns: &[(u8, u8)], accent: Color) {
    let tallest = columns.iter().map(|&(peak, _)| peak).max().unwrap_or(0).max(1);
    let width = SCREEN_W / columns.len() as f32;
    let soft = Color::from_argb(150, accent.r(), accent.g(), accent.b());
    let core = Color::from_rgb(
        ((u16::from(accent.r()) + 255) / 2) as u8,
        ((u16::from(accent.g()) + 255) / 2) as u8,
        ((u16::from(accent.b()) + 255) / 2) as u8,
    );
    for (x, &(peak, average)) in columns.iter().enumerate() {
        for (level, color) in [(peak, soft), (average, core)] {
            let h = f32::from(level) / f32::from(tallest) * OVERVIEW_HEIGHT;
            if h > 0.0 {
                fill_waveform(canvas, x as f32 * width, OVERVIEW_TOP + (OVERVIEW_HEIGHT - h) / 2.0, width, h, color);
            }
        }
    }
}

pub(super) fn draw_performer_overview(
    canvas: &Canvas,
    deck: &performer::DeckDisplay,
    palette: Option<&[[u8; 3]; 256]>,
    duration: Option<f64>,
    accent: Color,
) {
    // The PERFORMER overview only fills the middle rows of its 16-row image; stretch the used
    // rows to the overview's full height so it reads like decks A/B.
    let used_rows = deck
        .overview
        .iter()
        .map(|column| column.height)
        .max()
        .unwrap_or(0);
    if let Some(image) = &deck.overview_image {
        let used = f32::from(used_rows.clamp(4, 16));
        let height = OVERVIEW_HEIGHT * 16.0 / used;
        canvas.save();
        canvas.clip_rect(
            Rect::from_xywh(0.0, OVERVIEW_TOP, SCREEN_W, OVERVIEW_HEIGHT),
            None,
            None,
        );
        draw_waveform_image(
            canvas,
            image,
            Rect::from_xywh(
                0.0,
                OVERVIEW_TOP + (OVERVIEW_HEIGHT - height) / 2.0,
                SCREEN_W,
                height,
            ),
        );
        canvas.restore();
        return;
    }
    let mut partial = [performer::Column::default(); 240];
    let (columns, max_height) = if !deck.overview.is_empty() {
        (deck.overview.as_slice(), 16.0)
    } else if !deck.accumulated_overview.is_empty() {
        (deck.accumulated_overview.as_slice(), 72.0)
    } else if let Some(duration) = duration.filter(|duration| *duration > 0.0) {
        for (&start_ms, tile) in &deck.detail {
            for (i, &column) in tile.columns.iter().enumerate() {
                let ms = f64::from(start_ms)
                    + i as f64 * deck.tile_ms() / performer::DETAIL_WIDTH as f64;
                let x = (ms / (duration * 1000.0) * partial.len() as f64) as usize;
                if let Some(bin) = partial.get_mut(x)
                    && column.height > bin.height
                {
                    *bin = column;
                }
            }
        }
        (partial.as_slice(), 72.0)
    } else {
        return;
    };
    // Normalise to the tallest column so the overview uses its full height.
    let tallest = columns
        .iter()
        .map(|column| f32::from(column.height))
        .fold(0.0, f32::max);
    let max_height = if tallest > 0.0 {
        tallest.min(max_height)
    } else {
        max_height
    };
    let width = SCREEN_W / columns.len() as f32;
    for (x, column) in columns
        .iter()
        .enumerate()
        .filter(|(_, column)| column.height != 0)
    {
        let h = f32::from(column.height) * OVERVIEW_HEIGHT / max_height;
        let color = performer_color(palette, column.color, accent);
        fill_waveform(
            canvas,
            x as f32 * width,
            OVERVIEW_TOP + (OVERVIEW_HEIGHT - h) / 2.0,
            width,
            h,
            color,
        );
    }
}

pub(super) fn draw_performer_detail(
    canvas: &Canvas,
    deck: &performer::DeckDisplay,
    palette: Option<&[[u8; 3]; 256]>,
    elapsed: f64,
    seconds: f64,
    duration: Option<f64>,
    accent: Color,
) {
    let first_ms = (elapsed - seconds * PLAYHEAD_FRACTION) * 1000.0;
    let width = (deck.tile_ms() / performer::DETAIL_WIDTH as f64 / (seconds * 1000.0)
        * f64::from(SCREEN_W)) as f32;
    let last_ms = first_ms + seconds * 1000.0;
    canvas.save();
    canvas.clip_rect(
        Rect::from_xywh(0.0, DETAIL_TOP, SCREEN_W, DETAIL_HEIGHT),
        None,
        None,
    );
    // While detail tiles arrive, use the same track's overview in uncovered
    // portions of the window. Leave the area outside the track empty.
    if let Some(track_ms) = duration.map(|seconds| seconds * 1000.0)
        && !deck.overview.is_empty()
    {
        for x in 0..SCREEN_W as u32 {
            let ms = first_ms + (f64::from(x) + 0.5) * (last_ms - first_ms) / f64::from(SCREEN_W);
            if !(0.0..track_ms).contains(&ms)
                || deck
                    .detail
                    .range(..=ms as u32)
                    .next_back()
                    .is_some_and(|(&start, _)| ms < f64::from(start) + deck.tile_ms())
            {
                continue;
            }
            let index = (ms / track_ms * deck.overview.len() as f64) as usize;
            if let Some(column) = deck.overview.get(index).filter(|column| column.height != 0) {
                let h = f32::from(column.height) / 16.0 * (DETAIL_HEIGHT - 8.0);
                let color = performer_color(palette, column.color, accent);
                fill_waveform(canvas, x as f32, DETAIL_CENTER - h / 2.0, 1.0, h, color);
            }
        }
    }
    for (&start_ms, tile) in deck
        .detail
        .range((first_ms - deck.tile_ms()).max(0.0) as u32..=last_ms as u32)
    {
        if let Some(image) = &tile.image {
            let x = ((f64::from(start_ms) - first_ms) / (seconds * 1000.0) * f64::from(SCREEN_W))
                as f32;
            draw_waveform_image(
                canvas,
                image,
                Rect::from_xywh(
                    x,
                    DETAIL_TOP + 4.0,
                    width * performer::DETAIL_WIDTH as f32,
                    DETAIL_HEIGHT - 8.0,
                ),
            );
            continue;
        }
        for (index, column) in tile.columns.iter().enumerate() {
            if column.height == 0 {
                continue;
            }
            let ms = f64::from(start_ms)
                + index as f64 * deck.tile_ms() / performer::DETAIL_WIDTH as f64;
            let x = ((ms - first_ms) / (seconds * 1000.0) * f64::from(SCREEN_W)) as f32;
            if (0.0..SCREEN_W).contains(&x) {
                let h = f32::from(column.height) / 72.0 * (DETAIL_HEIGHT - 8.0);
                let color = performer_color(palette, column.color, accent);
                fill_waveform(canvas, x, DETAIL_CENTER - h / 2.0, width, h, color);
            }
        }
    }
    canvas.restore();
}

pub(super) fn draw_detail(canvas: &Canvas, d: &DeckUpdate, seconds: f64) {
    const RATE: f64 = 315.0;
    let elapsed = d
        .position
        .zip(d.duration)
        .map(|(p, len)| p * len)
        .unwrap_or(0.0);
    let center = if elapsed.is_finite() {
        (elapsed.max(0.0) * RATE).min(u32::MAX as f64)
    } else {
        0.0
    };
    let span = seconds * RATE;
    let start = center - span * PLAYHEAD_FRACTION;
    if !start.is_finite() || start + span >= u32::MAX as f64 {
        return;
    }
    // Anchor each envelope bar to track sample coordinates so the waveform does
    // not shift by fractional pixels as the 12 second viewport scrolls.
    let bin_size = (span / f64::from(SCREEN_W)).ceil().max(1.0) as u64;
    let mut offset = if start <= 0.0 {
        0
    } else {
        (start as u64 / bin_size) * bin_size
    };
    let end = (start + span).ceil() as u64;
    while offset < end {
        let mut rgb = [0u64; 3];
        let mut peak = 0u8;
        let mut count = 0u64;
        for sample in offset..offset.saturating_add(bin_size) {
            if let Some((&chunk_offset, bytes)) = d.waveform_chunks.range(..=sample).next_back() {
                let local = sample - chunk_offset;
                if local < (bytes.len() / 4) as u64 {
                    let at = local as usize * 4;
                    for channel in 0..3 {
                        rgb[channel] += u64::from(bytes[at + channel]);
                    }
                    peak = peak.max(bytes[at + 3]);
                    count += 1;
                }
            }
        }
        if count > 0 {
            let color = Color::from_rgb(
                (rgb[0] / count) as u8,
                (rgb[1] / count) as u8,
                (rgb[2] / count) as u8,
            );
            let h = (f32::from(peak) / 255.0 * (DETAIL_HEIGHT - 8.0)).max(1.0);
            let x = (offset as f64 - start) as f32 / span as f32 * SCREEN_W;
            let width = bin_size as f32 / span as f32 * SCREEN_W;
            if x < SCREEN_W && x + width > 0.0 {
                fill_waveform(canvas, x, DETAIL_CENTER - h / 2.0, width, h, color);
            }
        }
        offset += bin_size;
    }
    let Some(rate) = d.sample_rate.filter(|r| *r > 0.0) else {
        return;
    };
    // Captured grids use absolute track samples only when the reported track
    // start is zero. Interpolate beats between received anchors as the GUI does.
    if d.track_start != Some(0.0) {
        return;
    }
    let mut grid_lines = Vec::with_capacity(d.beat_grid.len().saturating_mul(4));
    for anchor in &d.beat_grid {
        grid_lines.push((anchor.sample, anchor.beat));
    }
    for pair in d.beat_grid.windows(2) {
        let first = pair[0];
        let next = pair[1];
        let beat_span = next.beat - first.beat;
        if !next.sample.is_finite() || next.sample <= first.sample || !(2..=16).contains(&beat_span)
        {
            continue;
        }
        for step in 1..beat_span {
            let sample = first.sample
                + (next.sample - first.sample) * f64::from(step) / f64::from(beat_span);
            grid_lines.push((sample, first.beat + step));
        }
    }
    for (anchor_sample, beat) in grid_lines {
        let sample = anchor_sample / rate * RATE;
        let x = ((sample - start) / span) as f32 * SCREEN_W;
        if (0.0..=SCREEN_W).contains(&x) {
            let bar = beat.rem_euclid(4) == 0;
            let mut p = paint(if bar {
                Color::from_rgb(255, 224, 77)
            } else {
                Color::from_argb(110, 69, 255, 255)
            });
            p.set_stroke_width(if bar { 1.5 } else { 0.75 });
            canvas.draw_line((x, DETAIL_TOP + 1.0), (x, DETAIL_BOTTOM - 1.0), &p);
        }
    }
}
