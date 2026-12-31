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

/// djay's section (phrase) colours along the track, one per slice of equal length.
///
/// They come from the overview djay sends C/D. When it sends none, each hot cue colours the
/// track up to the next one: djay's automatic cues sit on sections and carry their colour.
/// Without either, everything has the deck colour.
pub(super) struct Sections(Vec<Color>);

impl Sections {
    pub(super) fn new(
        deck: &performer::DeckDisplay,
        palette: Option<&[[u8; 3]; 256]>,
        duration: Option<f64>,
        accent: Color,
    ) -> Self {
        if palette.is_some() && deck.overview.iter().any(|column| column.height != 0) {
            let first = deck
                .overview
                .iter()
                .find(|column| column.height != 0)
                .map_or(accent, |column| performer_color(palette, column.color, accent));
            let colors = deck.overview.iter().scan(first, |current, column| {
                if column.height != 0 {
                    *current = performer_color(palette, column.color, accent);
                }
                Some(*current)
            });
            return Self(without_specks(colors.collect()));
        }
        let mut cues: Vec<(i32, u32)> = deck.cues.iter().flatten().copied().collect();
        cues.sort_by_key(|&(ms, _)| ms);
        let Some((&(_, first), duration)) =
            cues.first().zip(duration.filter(|seconds| *seconds > 0.0))
        else {
            return Self(vec![accent]);
        };
        const SLICES: usize = 480;
        Self(
            (0..SLICES)
                .map(|slice| {
                    let ms = (slice as f64 + 0.5) / SLICES as f64 * duration * 1000.0;
                    let argb = cues
                        .iter()
                        .rev()
                        .find(|&&(start, _)| f64::from(start) <= ms)
                        .map_or(first, |&(_, argb)| argb);
                    Color::from_rgb((argb >> 16) as u8, (argb >> 8) as u8, argb as u8)
                })
                .collect(),
        )
    }

    /// The colour at a position in the track, 0 to 1.
    pub(super) fn at(&self, position: f64) -> Color {
        let last = self.0.len() - 1;
        self.0[((position.max(0.0) * self.0.len() as f64) as usize).min(last)]
    }
}

/// Replaces runs of one or two slices with the colour before them when it returns right after.
/// Single columns of djay's overview can take a neighbouring shade inside a section.
fn without_specks(mut colors: Vec<Color>) -> Vec<Color> {
    for run in 1..=2 {
        for start in 1..colors.len().saturating_sub(run) {
            let before = colors[start - 1];
            if colors[start] != before && colors[start + run] == before {
                colors[start..start + run].fill(before);
            }
        }
    }
    colors
}

/// A whole-track overview from djay's analysis file: peaks in the section colours, the average
/// level brighter inside them.
pub(super) fn draw_analysis_overview(canvas: &Canvas, columns: &[(u8, u8)], sections: &Sections) {
    let tallest = columns.iter().map(|&(peak, _)| peak).max().unwrap_or(0).max(1);
    let width = SCREEN_W / columns.len() as f32;
    for (x, &(peak, average)) in columns.iter().enumerate() {
        let accent = sections.at((x as f64 + 0.5) / columns.len() as f64);
        let soft = Color::from_argb(150, accent.r(), accent.g(), accent.b());
        let core = Color::from_rgb(
            ((u16::from(accent.r()) + 255) / 2) as u8,
            ((u16::from(accent.g()) + 255) / 2) as u8,
            ((u16::from(accent.b()) + 255) / 2) as u8,
        );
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

// Round track coordinates and scroll separately. Adjacent bars share an
// edge, and scrolling translates the same pixels without changing coverage.
fn screen_edge(track_position: f64, origin: f64, scale: f64) -> f32 {
    ((track_position * scale).round() - (origin * scale).round()) as f32
}

/// The peak and average level at a fractional sample position. None past the end.
/// Rises are immediate and falls gradual, the shape of a drum hit in djay's own detail.
fn level_at(levels: &[(u8, u8)], position: f64) -> Option<(f32, f32)> {
    let index = position as usize;
    let &(peak, average) = levels.get(index)?;
    let &(next_peak, next_average) = levels.get(index + 1).unwrap_or(&(peak, average));
    let part = position.fract() as f32;
    let mix = |from: u8, to: u8| f32::from(from) - f32::from(from.saturating_sub(to)) * part;
    Some((mix(peak, next_peak), mix(average, next_average)))
}

pub(super) fn draw_performer_detail(
    canvas: &Canvas,
    deck: &performer::DeckDisplay,
    palette: Option<&[[u8; 3]; 256]>,
    elapsed: f64,
    seconds: f64,
    playhead: f64,
    duration: Option<f64>,
    accent: Color,
    levels: Option<(&[(u8, u8)], f64)>,
    sections: &Sections,
) {
    let first_ms = (elapsed - seconds * playhead) * 1000.0;
    let scale = f64::from(SCREEN_W) / (seconds * 1000.0);
    let edge = |ms| screen_edge(ms, first_ms, scale);
    let last_ms = first_ms + seconds * 1000.0;
    canvas.save();
    canvas.clip_rect(
        Rect::from_xywh(0.0, DETAIL_TOP, SCREEN_W, DETAIL_HEIGHT),
        None,
        None,
    );
    // While detail tiles arrive, use the same track's overview in uncovered
    // portions of the window. Leave the area outside the track empty.
    let covered = |ms: f64| {
        deck.detail
            .range(..=ms as u32)
            .next_back()
            .is_some_and(|(&start, _)| ms < f64::from(start) + deck.tile_ms())
    };
    if let Some((levels, rate)) = levels.filter(|(levels, _)| !levels.is_empty()) {
        // djay only sends C/D a few beats around the playhead. Its analysis has the level of
        // the whole track, so draw that, dimmer, where the detail has not arrived.
        let track_ms = duration
            .filter(|seconds| *seconds > 0.0)
            .unwrap_or(levels.len() as f64 / rate)
            * 1000.0;
        for x in 0..SCREEN_W as u32 {
            let ms = first_ms + (f64::from(x) + 0.5) * (last_ms - first_ms) / f64::from(SCREEN_W);
            if ms < 0.0 || covered(ms) {
                continue;
            }
            let Some((peak, average)) = level_at(levels, ms / 1000.0 * rate) else {
                continue;
            };
            let accent = sections.at(ms / track_ms);
            let soft = Color::from_argb(80, accent.r(), accent.g(), accent.b());
            let core = Color::from_argb(140, accent.r(), accent.g(), accent.b());
            for (level, color) in [(peak, soft), (average, core)] {
                let h = level / 255.0 * (DETAIL_HEIGHT - 8.0);
                fill_waveform(canvas, x as f32, DETAIL_CENTER - h / 2.0, 1.0, h, color);
            }
        }
    } else if let Some(track_ms) = duration.map(|seconds| seconds * 1000.0)
        && !deck.overview.is_empty()
    {
        for x in 0..SCREEN_W as u32 {
            let ms = first_ms + (f64::from(x) + 0.5) * (last_ms - first_ms) / f64::from(SCREEN_W);
            if !(0.0..track_ms).contains(&ms) || covered(ms) {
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
            let x = edge(f64::from(start_ms));
            let width = edge(f64::from(start_ms) + deck.tile_ms()) - x;
            draw_waveform_image(
                canvas,
                image,
                Rect::from_xywh(x, DETAIL_TOP + 4.0, width, DETAIL_HEIGHT - 8.0),
            );
            continue;
        }
        for (index, column) in tile.columns.iter().enumerate() {
            if column.height == 0 {
                continue;
            }
            let ms = f64::from(start_ms)
                + index as f64 * deck.tile_ms() / performer::DETAIL_WIDTH as f64;
            // At wide zoom several columns share a pixel. Keep their
            // fractional coverage so narrow peaks remain visible.
            let x = (ms * scale - (first_ms * scale).round()) as f32;
            let width = (deck.tile_ms() * scale / performer::DETAIL_WIDTH as f64) as f32;
            if width > 0.0 && x < SCREEN_W && x + width > 0.0 {
                let h = f32::from(column.height) / 72.0 * (DETAIL_HEIGHT - 8.0);
                let color = performer_color(palette, column.color, accent);
                fill_waveform(canvas, x, DETAIL_CENTER - h / 2.0, width, h, color);
            }
        }
    }
    canvas.restore();
}

pub(super) fn draw_detail(
    canvas: &Canvas,
    d: &DeckUpdate,
    seconds: f64,
    elapsed: f64,
    playhead: f64,
) {
    const RATE: f64 = 315.0;
    let center = if elapsed.is_finite() {
        (elapsed.max(0.0) * RATE).min(u32::MAX as f64)
    } else {
        0.0
    };
    let span = seconds * RATE;
    let start = center - span * playhead;
    if !start.is_finite() || start + span >= u32::MAX as f64 {
        return;
    }
    // Keep bar widths fixed, then move the entire envelope by the remaining
    // fraction of a pixel. Add coverage on a transparent layer so adjoining
    // antialiased edges sum to full brightness instead of leaving dark gaps.
    let scale = f64::from(SCREEN_W) / span;
    // One-pixel horizontal filter. Increase the side weights with travel
    // per frame, keeping the peak centered and the paused view sharp.
    let travel = d.velocity.unwrap_or(0.0).abs() * RATE * scale / 60.0;
    let side = (travel * 46.0).round().min(46.0) as u8;
    let scroll = start * scale;
    let shift = (scroll.round() - scroll) as f32;
    canvas.save_layer_alpha_f(
        Rect::from_xywh(0.0, DETAIL_TOP, SCREEN_W, DETAIL_HEIGHT),
        1.0,
    );
    let bin_size = (span / f64::from(SCREEN_W)).ceil().max(1.0) as u64;
    let mut offset = if start <= 0.0 {
        0
    } else {
        (start as u64 / bin_size) * bin_size
    };
    // Include neighboring bars whose filtered edges reach the viewport.
    offset = offset.saturating_sub(2 * bin_size);
    let end = (start + span).ceil() as u64 + 2 * bin_size;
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
            let x = screen_edge(offset as f64, start, scale);
            let width = screen_edge((offset + bin_size) as f64, start, scale) - x;
            let x = x + shift;
            if x < SCREEN_W + 1.0 && x + width > -1.0 {
                let mut paint = waveform_paint(color);
                paint.set_blend_mode(encdr_skia::BlendMode::Plus);
                let y = DETAIL_CENTER - h / 2.0;
                if side > 0 {
                    paint.set_alpha(side);
                    for dx in [-1.0, 1.0] {
                        canvas.draw_rect(Rect::from_xywh(x + dx, y, width, h), &paint);
                    }
                    paint.set_alpha(255 - 2 * side);
                }
                canvas.draw_rect(Rect::from_xywh(x, y, width, h), &paint);
            }
        }
        offset += bin_size;
    }
    canvas.restore();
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
                Color::from_argb(184, 255, 224, 77)
            } else {
                Color::from_argb(72, 69, 255, 255)
            });
            p.set_stroke_width(if bar { 1.8 } else { 1.1 });
            canvas.draw_line((x, DETAIL_TOP + 1.0), (x, DETAIL_BOTTOM - 1.0), &p);
        }
    }
}

#[test]
fn scrolling_preserves_waveform_widths_at_every_zoom() {
    for seconds in DETAIL_WINDOWS {
        for rate in [60.0_f64, 315.0] {
            let scale = f64::from(SCREEN_W) / (seconds * rate);
            let step = (1.0 / scale).ceil();
            for i in 0..480 {
                let pos = i as f64 * step;
                let width = |origin| {
                    screen_edge(pos + step, origin, scale) - screen_edge(pos, origin, scale)
                };
                assert!(width(0.0) >= 1.0);
                for origin in [-0.51, 0.49, 1.25, 123.75] {
                    assert_eq!(width(origin), width(0.0));
                }
            }
        }
    }
}

#[test]
fn fractional_scroll_keeps_flat_waveform_bright() {
    let mut surface = SkiaGpuContext::cpu().create_surface(480, 272).unwrap();
    let mut deck = DeckUpdate::default();
    deck.duration = Some(12.0);
    deck.velocity = Some(1.0);
    deck.waveform_chunks
        .insert(0, Arc::new([180, 180, 180, 255].repeat(3780)));
    let info = encdr_skia::ImageInfo::new(
        (480, 1),
        encdr_skia::ColorType::RGBA8888,
        encdr_skia::AlphaType::Unpremul,
        None,
    );
    for phase in [0.0, 0.25, 0.5, 0.75] {
        let elapsed = 6.0 + phase / 40.0;
        surface.canvas().clear(Color::BLACK);
        draw_detail(surface.canvas(), &deck, 12.0, elapsed, 0.5);
        let mut row = [0; 1920];
        assert!(surface.read_pixels(&info, &mut row, 1920, (0, DETAIL_CENTER as i32)));
        for pixel in row.chunks_exact(4).skip(2).take(476) {
            assert!(pixel[0].abs_diff(180) <= 2, "{phase} {pixel:?}");
        }
    }
}

#[test]
fn moving_peak_spreads_evenly_and_pause_restores_sharpness() {
    let mut surface = SkiaGpuContext::cpu().create_surface(480, 272).unwrap();
    let mut deck = DeckUpdate::default();
    deck.waveform_chunks
        .insert(800, Arc::new([200, 200, 200, 255].repeat(8)));
    let info = encdr_skia::ImageInfo::new(
        (3, 1),
        encdr_skia::ColorType::RGBA8888,
        encdr_skia::AlphaType::Unpremul,
        None,
    );
    for speed in [1.0, -1.0, 0.0] {
        deck.velocity = Some(speed);
        surface.canvas().clear(Color::BLACK);
        draw_detail(surface.canvas(), &deck, 12.0, 6.0, 0.5);
        let mut row = [0; 12];
        assert!(surface.read_pixels(&info, &mut row, 12, (101, DETAIL_CENTER as i32)));
        assert_eq!(row[0], row[8]);
        assert_eq!(row[0] > 0, speed != 0.0);
        assert!(row[4] > row[0]);
        assert!((2 * i32::from(row[0]) + i32::from(row[4]) - 200).abs() <= 2);
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    #[test]
    fn sections_follow_the_djay_overview_then_the_cues_then_the_deck_colour() {
        let accent = Color::from_rgb(9, 9, 9);
        let mut palette = [[0u8; 3]; 256];
        palette[1] = [10, 0, 0];
        palette[2] = [0, 20, 0];
        let mut deck = performer::DeckDisplay::default();
        let sections = Sections::new(&deck, Some(&palette), Some(100.0), accent);
        assert_eq!(sections.at(0.5), accent);

        deck.cues[1] = Some((50_000, 0xff00_00ff));
        deck.cues[0] = Some((10_000, 0xffff_0000));
        let sections = Sections::new(&deck, Some(&palette), Some(100.0), accent);
        assert_eq!(sections.at(0.0), Color::from_rgb(255, 0, 0));
        assert_eq!(sections.at(0.4), Color::from_rgb(255, 0, 0));
        assert_eq!(sections.at(0.6), Color::from_rgb(0, 0, 255));
        assert_eq!(sections.at(1.0), Color::from_rgb(0, 0, 255));

        let column = |color, height| performer::Column { color, height };
        deck.overview = vec![column(0, 0), column(1, 5), column(0, 0), column(2, 5)];
        let sections = Sections::new(&deck, Some(&palette), Some(100.0), accent);
        assert_eq!(sections.at(0.1), Color::from_rgb(10, 0, 0));
        assert_eq!(sections.at(0.6), Color::from_rgb(10, 0, 0));
        assert_eq!(sections.at(0.9), Color::from_rgb(0, 20, 0));
    }

    #[test]
    fn specks_inside_a_section_take_its_colour() {
        let (a, b) = (Color::from_rgb(1, 1, 1), Color::from_rgb(2, 2, 2));
        let mixed = vec![a, b, a, b, b, a, a, b, b, b];
        assert_eq!(without_specks(mixed), [a, a, a, a, a, a, a, b, b, b]);
        assert_eq!(without_specks(vec![a]), [a]);
    }

    #[test]
    fn levels_rise_at_once_fall_gradually_and_end_with_the_track() {
        let levels = [(0, 10), (100, 20), (50, 10)];
        assert_eq!(level_at(&levels, 0.5), Some((0.0, 10.0)));
        assert_eq!(level_at(&levels, 1.5), Some((75.0, 15.0)));
        assert_eq!(level_at(&levels, 2.5), Some((50.0, 10.0)));
        assert_eq!(level_at(&levels, 3.0), None);
    }
}
