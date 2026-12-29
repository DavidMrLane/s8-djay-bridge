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

pub(super) fn draw_deck(
    canvas: &Canvas,
    index: usize,
    d: &DeckUpdate,
    cover_image: Option<&Image>,
    performer: &performer::DeckDisplay,
    performer_palette: Option<&[[u8; 3]; 256]>,
    detail_seconds: f64,
    detail_position: Option<f64>,
    comment: Option<&str>,
) {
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
    let tx = if d.artwork.is_some() || cover_image.is_some() {
        60.0
    } else {
        2.0
    };
    const STATS_LEFT: f32 = 348.0;
    const STATS_RIGHT: f32 = SCREEN_W - 2.0;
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
            &fit_width(comment, available, comment_size),
            tx,
            69.0,
            comment_size,
            Color::from_rgb(155, 168, 177),
        );
    }

    let track_duration = d
        .duration
        .filter(|duration| duration.is_finite() && *duration > 0.0);
    let performer_playhead = if d.waveform_chunks.is_empty() && d.title.is_some() {
        performer.playhead_ms.map(|ms| f64::from(ms) / 1000.0)
    } else {
        None
    };
    let elapsed_seconds = performer_playhead.or_else(|| {
        d.position
            .zip(track_duration)
            .map(|(position, duration)| position * duration)
    });
    let elapsed = elapsed_seconds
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
    let rows = [
        format!("{elapsed} / {duration}"),
        d.key.as_deref().map(open_key).unwrap_or_else(|| "—".into()),
        bpm,
        percent,
    ];
    const STATS_SIZE: f32 = 15.0;
    let stats_font = font(STATS_SIZE);
    for (index, value) in rows.iter().enumerate() {
        let y = 19.0 + index as f32 * 18.0;
        let width = stats_font.measure_str(value, None).0;
        canvas.draw_str(
            value,
            (STATS_RIGHT - width, y),
            &stats_font,
            &paint(Color::WHITE),
        );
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
    if d.overview_waveform.is_none() && d.title.is_some() {
        draw_performer_overview(canvas, performer, performer_palette, d.duration, accent);
    }
    if let Some(position) = performer_playhead
        .zip(track_duration)
        .map(|(elapsed, duration)| elapsed / duration)
        .or(d.position)
    {
        let px = position.clamp(0.0, 1.0) as f32 * SCREEN_W;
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
    }

    fill(
        canvas,
        0.0,
        DETAIL_TOP,
        SCREEN_W,
        DETAIL_HEIGHT,
        Color::from_rgb(8, 11, 14),
    );
    let elapsed = if d.waveform_chunks.is_empty() && d.title.is_some() {
        let elapsed = elapsed_seconds
            .or_else(|| performer.initial_detail_ms.map(|ms| f64::from(ms) / 1000.0))
            .unwrap_or(0.0);
        draw_performer_detail(
            canvas,
            performer,
            performer_palette,
            elapsed,
            detail_seconds,
            track_duration,
            accent,
        );
        elapsed
    } else {
        let elapsed = detail_position.or(elapsed_seconds).unwrap_or(0.0);
        draw_detail(canvas, d, detail_seconds, elapsed);
        elapsed
    };
    let detail_x =
        |seconds: f64| SCREEN_W / 2.0 + ((seconds - elapsed) / detail_seconds) as f32 * SCREEN_W;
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
    let mut playhead = paint(Color::from_rgb(255, 69, 69));
    playhead.set_stroke_width(2.0);
    canvas.draw_line((240.0, DETAIL_TOP), (240.0, DETAIL_BOTTOM), &playhead);
    if d.duration.is_some() {
        for (&id, &pos) in &d.cue_positions {
            let seconds = cue_seconds(d, pos).unwrap_or(pos);
            let cx = detail_x(seconds);
            if (0.0..=SCREEN_W).contains(&cx) {
                triangle(canvas, cx, DETAIL_TOP + 7.0, cue_color(d, id), true);
                triangle(canvas, cx, DETAIL_BOTTOM - 7.0, cue_color(d, id), false);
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
