use super::*;
/// A band over the last row while djay is behind, with the seconds it has taken so far and a
/// moving mark that shows the bridge is alive.
pub(super) fn draw_browser_wait(canvas: &Canvas, label: &str, elapsed: Option<Duration>) {
    const TOP: f32 = 222.0;
    const HEIGHT: f32 = 29.0;
    const AMBER: Color = Color::from_rgb(255, 190, 60);
    let label = elapsed.map_or_else(
        || label.to_string(),
        |elapsed| format!("{label}   {} s", elapsed.as_secs()),
    );
    fill(canvas, 0.0, TOP, SCREEN_W, HEIGHT, AMBER);
    let width = font(17.0).measure_str(&label, None).0;
    text(canvas, &label, (SCREEN_W - width) / 2.0, TOP + 19.0, 17.0, Color::from_rgb(12, 16, 20));
    if let Some(elapsed) = elapsed {
        const MARK: f32 = 80.0;
        let travel = (elapsed.as_secs_f32() / 1.5).fract() * (SCREEN_W + MARK) - MARK;
        fill(canvas, travel, TOP + HEIGHT - 4.0, MARK, 4.0, Color::from_rgb(12, 16, 20));
    }
}

pub(super) fn draw_load_warning(canvas: &Canvas) {
    fill(
        canvas,
        0.0,
        0.0,
        SCREEN_W,
        SCREEN_H,
        Color::from_argb(210, 8, 11, 14),
    );
    fill(
        canvas,
        57.0,
        82.0,
        366.0,
        108.0,
        Color::from_rgb(28, 35, 42),
    );
    text(canvas, "Deck is playing", 76.0, 116.0, 23.0, Color::WHITE);
    text(
        canvas,
        "Pause the deck before loading a track.",
        76.0,
        143.0,
        16.0,
        Color::WHITE,
    );
    text(
        canvas,
        "Back to dismiss",
        76.0,
        171.0,
        15.0,
        Color::from_rgb(255, 187, 96),
    );
}

pub(super) fn draw_browser_sort(canvas: &Canvas, sort: LibrarySort) {
    fill(
        canvas,
        74.0,
        78.0,
        332.0,
        100.0,
        Color::from_rgb(22, 30, 36),
    );
    text(
        canvas,
        "SORT BY",
        92.0,
        102.0,
        13.0,
        Color::from_rgb(155, 168, 177),
    );
    text(canvas, sort.label(), 92.0, 136.0, 25.0, Color::WHITE);
    let direction = if sort.ascending {
        "Ascending"
    } else {
        "Descending"
    };
    text(
        canvas,
        direction,
        92.0,
        162.0,
        15.0,
        Color::from_rgb(155, 168, 177),
    );
}

pub(super) fn draw_browser(
    canvas: &Canvas,
    deck: usize,
    library: &LibrarySnapshot,
    highlighted_row: Option<u32>,
    artwork: &HashMap<u32, Image>,
    sort: LibrarySort,
) {
    let accent = deck_header_color(deck);
    fill(
        canvas,
        0.0,
        0.0,
        SCREEN_W,
        SCREEN_H,
        Color::from_rgb(12, 16, 20),
    );
    fill(canvas, 0.0, 0.0, SCREEN_W, 3.0, accent);
    // Blue folder before the current list's name, so you can see where you are.
    draw_folder(canvas, 3.0, 7.0, 18.0, 14.0, FOLDER_BLUE);
    text(
        canvas,
        &fit_width(&library.title.to_uppercase(), 354.0, 15.0),
        26.0,
        19.0,
        15.0,
        Color::WHITE,
    );
    // The deck that a press on Browse loads the track into.
    draw_deck_tag(
        canvas,
        deck,
        &format!("DECK {}", deck_letter(deck)),
        Rect::from_xywh(SCREEN_W - 72.0, 4.0, 70.0, 18.0),
        15.0,
    );
    fill(
        canvas,
        0.0,
        23.0,
        SCREEN_W,
        15.0,
        Color::from_rgb(20, 27, 32),
    );
    text(
        canvas,
        "TITLE",
        2.0,
        34.0,
        12.0,
        Color::from_rgb(126, 139, 149),
    );
    let show_track_columns = library.rows.iter().any(|row| row.kind == "Track");
    if show_track_columns {
        for (label, x) in [("ARTIST", 240.0), ("BPM", 390.0), ("KEY", 435.0)] {
            text(canvas, label, x, 34.0, 12.0, Color::from_rgb(126, 139, 149));
        }
    }
    let title_right = if show_track_columns {
        234.0
    } else {
        SCREEN_W - 2.0
    };
    let known_end = library.rows.last().map_or(0, |row| u64::from(row.id) + 1);
    let total = library.row_count.unwrap_or(known_end).max(known_end);
    let visible_count = usize::try_from(total).unwrap_or(usize::MAX);
    let first = highlighted_row
        .map(|id| (id as usize).saturating_sub(3))
        .unwrap_or(0)
        .min(visible_count.saturating_sub(7));
    let end = (first + 7).min(visible_count);
    for (row_index, position) in (first..end).enumerate() {
        let row_id = u32::try_from(position).ok();
        let row = row_id.and_then(|id| library.row(id));
        let y = 40.0 + row_index as f32 * 29.0;
        if row_id == highlighted_row && row_id.is_some() {
            fill(canvas, 0.0, y, SCREEN_W, 29.0, Color::from_rgb(88, 61, 32));
        } else if row_index % 2 == 0 {
            fill(canvas, 0.0, y, SCREEN_W, 29.0, Color::from_rgb(18, 24, 28));
        }
        let Some(row) = row else { continue };
        let title_x = if row.kind == "Track" {
            let cover = Rect::from_xywh(0.0, y + 2.0, 25.0, 25.0);
            if let Some(image) = artwork.get(&row.id) {
                draw_cover(canvas, image, cover);
            } else {
                canvas.draw_rect(cover, &paint(Color::from_rgb(26, 33, 39)));
            }
            30.0
        } else {
            // Folders and playlists get the blue folder too.
            draw_folder(canvas, 4.0, y + 8.0, 17.0, 13.0, FOLDER_BLUE);
            26.0
        };
        text(
            canvas,
            &fit_width(
                if row.title.is_empty() {
                    &row.kind
                } else {
                    &row.title
                },
                title_right - title_x,
                16.0,
            ),
            title_x,
            y + 20.0,
            16.0,
            Color::from_rgb(242, 245, 247),
        );
        if show_track_columns && row.kind == "Track" {
            text(
                canvas,
                &fit_width(&row.artist, 143.0, 14.0),
                240.0,
                y + 20.0,
                14.0,
                Color::from_rgb(155, 168, 177),
            );
            text(
                canvas,
                &row.bpm.map(|v| format!("{v:.0}")).unwrap_or_default(),
                390.0,
                y + 20.0,
                14.0,
                Color::WHITE,
            );
            text(
                canvas,
                &row.key.as_deref().map(open_key).unwrap_or_default(),
                435.0,
                y + 20.0,
                14.0,
                Color::WHITE,
            );
        }
    }
    if library.rows.is_empty() {
        // Reached only after asking djay again for a while (see empty_list_may_be_loading).
        let message = if library.row_count == Some(0) {
            "EMPTY LIST · PRESS BACK"
        } else {
            "WAITING FOR LIBRARY TELEMETRY"
        };
        text(
            canvas,
            message,
            104.0,
            145.0,
            14.0,
            Color::from_rgb(76, 89, 99),
        );
    }
    fill(
        canvas,
        0.0,
        251.0,
        SCREEN_W,
        1.0,
        Color::from_rgb(39, 50, 59),
    );
    let count = if total == 0 {
        "0 OF 0".to_string()
    } else {
        format!("{}–{} OF {}", first + 1, end, total)
    };
    let count_width = font(12.0).measure_str(&count, None).0;
    text(
        canvas,
        &count,
        (SCREEN_W - count_width) / 2.0,
        269.0,
        12.0,
        Color::from_rgb(126, 139, 149),
    );
    let time = highlighted_row
        .and_then(|id| library.row(id))
        .and_then(|row| row.duration)
        .map(format_time);
    let preview = time.map_or_else(|| "PREVIEW".into(), |time| format!("PREVIEW  {time}"));
    if show_track_columns {
        let label = sort.label();
        let width = font(12.0).measure_str(label, None).0;
        let x = 2.0;
        text(canvas, label, x, 269.0, 12.0, accent);
        triangle(
            canvas,
            x + width + 12.0,
            if sort.ascending { 260.0 } else { 267.0 },
            accent,
            !sort.ascending,
        );
    }
    let preview_width = font(12.0).measure_str(&preview, None).0;
    text(
        canvas,
        &preview,
        SCREEN_W - preview_width - 2.0,
        269.0,
        12.0,
        accent,
    );
}
