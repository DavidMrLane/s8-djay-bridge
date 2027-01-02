use super::*;
pub(super) fn displayed_bpm(deck: &DeckUpdate, performer: &performer::DeckDisplay) -> Option<f64> {
    deck.title
        .as_ref()
        .and(performer.tempo)
        .map(|(bpm, _)| bpm)
        .or(deck.bpm)
}

pub(super) fn displayed_bpm_percent(
    deck: &DeckUpdate,
    performer: &performer::DeckDisplay,
) -> Option<f64> {
    deck.title
        .as_ref()
        .and(performer.tempo)
        .map(|(_, percent)| percent)
        .or_else(|| deck.speed_state.map(|speed| speed * 100.0))
        .filter(|percent| percent.is_finite() && *percent > -100.0)
}

pub(super) fn deck_header_color(deck: usize) -> Color {
    if deck < 2 {
        Color::WHITE
    } else {
        Color::from_rgb(56, 169, 255)
    }
}

pub(super) fn deck_letter(deck: usize) -> &'static str {
    ["A", "B", "C", "D"][deck.min(3)]
}

/// A filled tag naming the deck: white for A/B and blue for C/D, like the line at the top.
pub(super) fn draw_deck_tag(canvas: &Canvas, deck: usize, label: &str, rect: Rect, size: f32) {
    let mut background = paint(deck_header_color(deck));
    background.set_anti_alias(true);
    canvas.draw_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), &background);
    let label_font = font(size);
    let (_, bounds) = label_font.measure_str(label, None);
    canvas.draw_str(
        label,
        (
            rect.center_x() - bounds.center_x(),
            rect.center_y() - bounds.center_y(),
        ),
        &label_font,
        &paint(Color::from_rgb(12, 16, 20)),
    );
}

pub(super) fn draw_deck(
    canvas: &Canvas,
    index: usize,
    d: &DeckUpdate,
    cover_image: Option<&Image>,
    performer: &performer::DeckDisplay,
    performer_palette: Option<&[[u8; 3]; 256]>,
    detail_seconds: f64,
    style: WaveformStyle,
    detail_position: Option<f64>,
    comment: Option<&str>,
    grid: Option<&Grid>,
    file_wave: Option<&crate::file_waveform::FileWave>,
) {
    let alternate = style == WaveformStyle::Alternate;
    let playhead_fraction = style.playhead_fraction();
    let playhead_x = SCREEN_W * playhead_fraction as f32;
    let accent = if index % 2 == 0 {
        Color::from_rgb(255, 157, 46)
    } else {
        Color::from_rgb(56, 169, 255)
    };
    fill(
        canvas,
        0.0,
        0.0,
        SCREEN_W,
        SCREEN_H,
        Color::from_rgb(15, 20, 24),
    );
    fill(canvas, 0.0, 0.0, SCREEN_W, 3.0, deck_header_color(index));
    if let Some(cover) = cover_image {
        draw_cover(canvas, cover, Rect::from_xywh(0.0, 6.0, 54.0, 54.0));
    }
    draw_deck_tag(canvas, index, deck_letter(index), Rect::from_xywh(0.0, 62.0, 54.0, 24.0), 24.0);
    let comment_x = 60.0;
    let tx = if d.artwork.is_some() || cover_image.is_some() {
        60.0
    } else {
        2.0
    };
    const STATS_LEFT: f32 = 348.0;
    const STATS_RIGHT: f32 = SCREEN_W - 12.0;
    let title = d.title.as_deref().unwrap_or("Waiting for track");
    let artist = d
        .artist
        .as_deref()
        .unwrap_or("SYSTEM ONE telemetry connected");
    let available = STATS_LEFT - tx - 12.0;
    let title_size = 22.0;
    let artist_size = 16.0;
    let comment_size = 14.0;
    text(
        canvas,
        &fit_width(title, available, title_size),
        tx,
        27.0,
        title_size,
        Color::from_rgb(242, 245, 247),
    );
    text(
        canvas,
        &fit_width(artist, available, artist_size),
        tx,
        49.0,
        artist_size,
        Color::from_rgb(155, 168, 177),
    );

    if let Some(comment) = comment {
        text(
            canvas,
            &fit_width(comment, STATS_LEFT - 12.0 - comment_x, comment_size),
            comment_x,
            69.0,
            comment_size,
            Color::from_rgb(155, 168, 177),
        );
    }

    let track_duration = d
        .duration
        .filter(|duration| duration.is_finite() && *duration > 0.0);
    let performer_playhead =
        if d.waveform_chunks.is_empty() && (d.title.is_some() || performer.playhead_ms.is_some()) {
            performer.playhead_ms.map(|ms| f64::from(ms) / 1000.0)
        } else {
            None
        };
    let elapsed_seconds = performer_playhead.or_else(|| {
        d.position
            .zip(track_duration)
            .map(|(position, duration)| position * duration)
    });
    // Before the first Play, decks C/D only report where their waveform starts.
    let elapsed = elapsed_seconds
        .or_else(|| {
            (d.waveform_chunks.is_empty() && d.title.is_some())
                .then_some(performer.initial_detail_ms)
                .flatten()
                .map(|ms| f64::from(ms) / 1000.0)
        })
        .map(format_time)
        .unwrap_or_else(|| "--:--".into());
    let duration = d
        .duration
        .map(format_time)
        .unwrap_or_else(|| "--:--".into());
    let bpm = displayed_bpm(d, performer)
        .map(|bpm| format!("{bpm:.1}"))
        .unwrap_or_else(|| "—".into());
    let percent = displayed_bpm_percent(d, performer)
        .map(|percent| format!("{percent:+.2}%"))
        .unwrap_or_else(|| "—".into());
    // Last 30 seconds: remaining time in red, blinking, like djay.
    let remaining = elapsed_seconds.zip(track_duration).map(|(e, d)| d - e);
    let ending = remaining.is_some_and(|r| (0.0..=30.0).contains(&r));
    let blink_on = blink_phase();
    let time = match remaining {
        Some(r) if ending => format!("-{}", format_time(r.max(0.0))),
        _ => format!("{elapsed} / {duration}"),
    };
    let key = d.key.as_deref();
    let rows = [
        time,
        key.map(open_key).unwrap_or_else(|| "—".into()),
        bpm,
        percent,
    ];
    // Four rows filling the header down to the overview waveform.
    const STATS_SIZE: f32 = 18.0;
    let stats_font = font(STATS_SIZE);
    for (index, value) in rows.iter().enumerate() {
        let y = 22.0 + index as f32 * 20.5;
        let width = stats_font.measure_str(value, None).0;
        let x = STATS_RIGHT - width;
        let mut color = Color::WHITE;
        match index {
            0 if ending => {
                color = if blink_on {
                    Color::from_rgb(255, 60, 60)
                } else {
                    Color::from_rgb(110, 30, 30)
                };
            }
            // Key and BPM in rounded tags; the key tag takes the key's colour.
            1 | 2 if value != "—" => {
                let tag = if index == 1 {
                    key.and_then(key_color)
                        .unwrap_or(Color::from_rgb(70, 80, 88))
                } else {
                    Color::from_rgb(52, 60, 68)
                };
                let rect = Rect::from_xywh(x - 7.0, y - 15.0, width + 14.0, 19.0);
                let mut p = paint(tag);
                p.set_anti_alias(true);
                canvas.draw_rrect(RRect::new_rect_xy(rect, 9.5, 9.5), &p);
                if index == 1 && is_light(tag) {
                    color = Color::from_rgb(15, 20, 24);
                }
            }
            _ => {}
        }
        canvas.draw_str(value, (x, y), &stats_font, &paint(color));
    }

    fill(
        canvas,
        0.0,
        OVERVIEW_TOP,
        SCREEN_W,
        OVERVIEW_HEIGHT,
        Color::from_rgb(12, 16, 20),
    );
    if let Some(bytes) = &d.overview_waveform
        && let Some(image) = Image::from_encoded(Data::new_copy(bytes.as_slice()))
    {
        draw_waveform_image(
            canvas,
            &image,
            Rect::from_xywh(0.0, OVERVIEW_TOP, SCREEN_W, OVERVIEW_HEIGHT),
        );
    }
    let sections = Sections::new(performer, performer_palette, track_duration, accent);
    if d.overview_waveform.is_none() && d.title.is_some() {
        // djay often sends C/D a blank or partial overview; its analysis file has the whole one.
        let whole = grid
            .map(|grid| grid.overview.as_slice())
            .filter(|columns| !columns.is_empty())
            .or(file_wave.map(|wave| wave.columns.as_slice()));
        // The original style keeps djay's section colours whenever djay sent any.
        let whole = whole.filter(|_| {
            alternate
                || (performer.overview_image.is_none()
                    && performer.overview.iter().all(|column| column.height == 0))
        });
        match whole {
            Some(columns) => draw_analysis_overview(canvas, columns, &sections),
            None => draw_performer_overview(canvas, performer, performer_palette, d.duration, accent),
        }
    }
    if alternate && ending && !blink_on {
        // Last 30 seconds: the whole overview blinks.
        fill(
            canvas,
            0.0,
            OVERVIEW_TOP,
            SCREEN_W,
            OVERVIEW_HEIGHT,
            Color::from_argb(110, 255, 40, 40),
        );
    }
    if let Some(position) = performer_playhead
        .zip(track_duration)
        .map(|(elapsed, duration)| elapsed / duration)
        .or(d.position)
    {
        let px = position.clamp(0.0, 1.0) as f32 * SCREEN_W;
        if alternate {
            // The part already played is darker, like djay.
            fill(
                canvas,
                0.0,
                OVERVIEW_TOP,
                px,
                OVERVIEW_HEIGHT,
                Color::from_argb(150, 0, 0, 0),
            );
        }
        let mut p = paint(Color::from_rgb(255, 69, 69));
        p.set_stroke_width(2.0);
        canvas.draw_line((px, OVERVIEW_TOP), (px, OVERVIEW_TOP + OVERVIEW_HEIGHT), &p);
    }
    if let Some(duration) = d.duration.filter(|v| *v > 0.0) {
        for (&id, &pos) in &d.cue_positions {
            let x =
                (cue_seconds(d, pos).unwrap_or(pos) / duration).clamp(0.0, 1.0) as f32 * SCREEN_W;
            triangle(
                canvas,
                x.clamp(5.0, SCREEN_W - 5.0),
                OVERVIEW_TOP + 8.0,
                cue_color(d, id),
                true,
            );
        }
        if let Some(seconds) = d.temp_cue_position.and_then(|pos| cue_seconds(d, pos)) {
            let x = (seconds / duration).clamp(0.0, 1.0) as f32 * SCREEN_W;
            triangle(
                canvas,
                x.clamp(5.0, SCREEN_W - 5.0),
                OVERVIEW_TOP + 8.0,
                Color::WHITE,
                true,
            );
        }
        // Decks C/D: hot cues from the PERFORMER feed on the overview too.
        for &(ms, argb) in performer.cues.iter().flatten() {
            let x = (f64::from(ms) / 1000.0 / duration).clamp(0.0, 1.0) as f32 * SCREEN_W;
            let color = panel_color(Color::from_rgb(
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8,
            ));
            triangle(
                canvas,
                x.clamp(5.0, SCREEN_W - 5.0),
                OVERVIEW_TOP + 8.0,
                color,
                true,
            );
        }
    }

    fill(
        canvas,
        0.0,
        DETAIL_TOP,
        SCREEN_W,
        DETAIL_HEIGHT,
        Color::from_rgb(8, 11, 14),
    );
    let performer_detail =
        d.waveform_chunks.is_empty() && (d.title.is_some() || performer.playhead_ms.is_some());
    let elapsed = if performer_detail {
        let elapsed = elapsed_seconds
            .or_else(|| performer.initial_detail_ms.map(|ms| f64::from(ms) / 1000.0))
            .unwrap_or(0.0);
        draw_performer_detail(
            canvas,
            performer,
            performer_palette,
            elapsed,
            detail_seconds,
            playhead_fraction,
            track_duration,
            accent,
            grid.map(|grid| (grid.levels.as_slice(), grid.levels_rate))
                .filter(|(levels, _)| !levels.is_empty())
                .or(file_wave.map(|wave| {
                    (wave.levels.as_slice(), crate::file_waveform::LEVELS_PER_SECOND)
                })),
            &sections,
        );
        elapsed
    } else {
        let elapsed = detail_position.or(elapsed_seconds).unwrap_or(0.0);
        draw_detail(canvas, d, detail_seconds, elapsed, playhead_fraction);
        elapsed
    };
    let detail_x =
        |seconds: f64| playhead_x + ((seconds - elapsed) / detail_seconds) as f32 * SCREEN_W;
    if d.duration.is_some() {
        let has_engaged_region = d.loop_regions.values().any(|&(_, _, status)| status == 2);
        for &(start, end, status) in d.loop_regions.values() {
            if let (Some(start), Some(end)) = (cue_seconds(d, start), cue_seconds(d, end)) {
                // Region status can arrive independently of the auto-loop toggle.
                let active = status == 2
                    || (!has_engaged_region
                        && d.loop_enabled == Some(true)
                        && status == 1
                        && (start..end).contains(&elapsed));
                if !active {
                    continue;
                }
                let x = |seconds| detail_x(seconds).clamp(0.0, SCREEN_W);
                let (left, right) = (x(start), x(end));
                if right > left {
                    fill(
                        canvas,
                        left,
                        DETAIL_TOP,
                        right - left,
                        DETAIL_HEIGHT,
                        Color::from_argb(72, 61, 225, 157),
                    );
                }
            }
        }
    }
    // Decks C/D: the PERFORMER feed reports the engaged loop in milliseconds.
    if performer_detail && let Some((start_ms, end_ms)) = performer.loop_ms {
        let x = |ms: i32| detail_x(f64::from(ms) / 1000.0).clamp(0.0, SCREEN_W);
        let (left, right) = (x(start_ms), x(end_ms));
        if right > left {
            fill(
                canvas,
                left,
                DETAIL_TOP,
                right - left,
                DETAIL_HEIGHT,
                Color::from_argb(72, 61, 225, 157),
            );
        }
    }
    // Decks C/D: beat lines from djay's analysis, styled like the A/B grid (bars in yellow).
    // Prefer the grid djay sends live for the loaded track; fall back to its analysis file.
    let grid = performer.grid.as_deref().or(grid);
    if performer_detail && let Some(grid) = grid {
        let from = (elapsed - detail_seconds * playhead_fraction) as f32;
        let to = (elapsed + detail_seconds * (1.0 - playhead_fraction)) as f32;
        let first = grid.beats.partition_point(|&time| time < from);
        for (index, &time) in grid.beats.iter().enumerate().skip(first) {
            if time > to {
                break;
            }
            let x = detail_x(f64::from(time));
            let bar = grid.is_bar(index);
            let mut p = paint(if bar {
                Color::from_rgb(255, 224, 77)
            } else {
                Color::from_argb(110, 69, 255, 255)
            });
            p.set_stroke_width(if bar { 1.5 } else { 0.75 });
            canvas.draw_line((x, DETAIL_TOP + 1.0), (x, DETAIL_BOTTOM - 1.0), &p);
        }
    }
    let mut playhead = paint(Color::from_rgb(255, 69, 69));
    playhead.set_stroke_width(2.0);
    canvas.draw_line(
        (playhead_x, DETAIL_TOP),
        (playhead_x, DETAIL_BOTTOM),
        &playhead,
    );
    // Decks C/D: hot cues from the PERFORMER feed, drawn like the A/B cue markers.
    if performer_detail {
        for &(ms, argb) in performer.cues.iter().flatten() {
            let x = detail_x(f64::from(ms) / 1000.0);
            if (0.0..=SCREEN_W).contains(&x) {
                let color = panel_color(Color::from_rgb(
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8,
            ));
                triangle(canvas, x, DETAIL_TOP + 7.0, color, true);
                triangle(canvas, x, DETAIL_BOTTOM - 7.0, color, false);
            }
        }
    }
    if d.duration.is_some() {
        for (&id, &pos) in &d.cue_positions {
            let seconds = cue_seconds(d, pos).unwrap_or(pos);
            let cx = detail_x(seconds);
            if (0.0..=SCREEN_W).contains(&cx) {
                triangle(canvas, cx, DETAIL_TOP + 7.0, cue_color(d, id), true);
                triangle(canvas, cx, DETAIL_BOTTOM - 7.0, cue_color(d, id), false);
            }
            if alternate && let Some(name) = d.cue_names.get(&id) {
                draw_cue_name(canvas, cx, name, cue_color(d, id));
            }
        }
        if let Some(seconds) = d.temp_cue_position.and_then(|pos| cue_seconds(d, pos)) {
            let x = detail_x(seconds);
            if (0.0..=SCREEN_W).contains(&x) {
                triangle(canvas, x, DETAIL_TOP + 7.0, Color::WHITE, true);
            }
        }
    }
}

pub(super) fn cue_seconds(deck: &DeckUpdate, position: f64) -> Option<f64> {
    if !position.is_finite() || position < 0.0 {
        return None;
    }
    if let Some(rate) = deck.sample_rate.filter(|r| *r > 0.0) {
        Some(position / rate)
    } else if let (Some(length), Some(duration)) =
        (deck.length_samples.filter(|n| *n > 0), deck.duration)
    {
        Some(position / length as f64 * duration)
    } else {
        None
    }
}

#[test]
fn waveform_styles_move_the_playhead_and_toggle_back() {
    let mut surface = SkiaGpuContext::cpu().create_surface(480, 272).unwrap();
    let info = encdr_skia::ImageInfo::new(
        (480, 1),
        encdr_skia::ColorType::RGBA8888,
        encdr_skia::AlphaType::Unpremul,
        None,
    );
    let mut state = ScreenState::default();
    state.decks[0].title = Some("Track".into());
    state.decks[0].duration = Some(200.0);
    state.decks[0].position = Some(0.5);
    for (style, playhead) in [
        (WaveformStyle::Original, 240),
        (WaveformStyle::Alternate, 144),
        (WaveformStyle::Alternate.toggled(), 240),
    ] {
        state.waveform_style = style;
        state.render(surface.canvas(), 0, 1);
        let mut row = [0; 1920];
        assert!(surface.read_pixels(&info, &mut row, 1920, (0, DETAIL_CENTER as i32)));
        for x in [144, 240] {
            assert_eq!(row[x * 4] > 200, x == playhead, "{style:?} {x}");
        }
    }
}
