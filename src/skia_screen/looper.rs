use super::*;

/// Loop length in beats from a PERFORMER loop and the deck tempo ("4", "1/2").
pub(super) fn performer_loop_label(deck: &performer::DeckDisplay) -> Option<String> {
    let (start, end) = deck.loop_ms?;
    let (bpm, _) = deck.tempo?;
    let beats = f64::from(end - start) / 1000.0 * bpm / 60.0;
    if !(beats.is_finite() && beats > 0.0) {
        return None;
    }
    let exponent = beats.log2().round();
    if (beats - 2f64.powf(exponent)).abs() > 0.1 * beats {
        return Some(format!("{beats:.1}"));
    }
    Some(if exponent >= 0.0 {
        format!("{}", 2f64.powf(exponent) as u32)
    } else {
        format!("1/{}", 2f64.powf(-exponent) as u32)
    })
}

/// djay Looper column colours, left to right. They belong to the column, not the loop pack.
const LOOPER_TRACK_COLORS: [(u8, u8, u8); 8] = [
    (30, 130, 230),
    (90, 80, 230),
    (150, 60, 210),
    (220, 80, 170),
    (230, 70, 90),
    (240, 140, 30),
    (235, 200, 40),
    (60, 200, 90),
];
const LOOPER_PAGES: u8 = 3;

/// One side's Looper view: for each of the side's four tracks, a volume bar on the left and
/// the track's six loops on the right (loop 1 at the top, the playing loop solid). A white frame
/// marks the two loops of each column the pads control on this page.
pub(super) fn draw_looper(
    canvas: &Canvas,
    side: usize,
    page: u8,
    volumes: &[Option<f32>; 8],
    ghosts: &[Option<f32>; 8],
    playing: &[u8; 8],
    pack: Option<&LooperPack>,
    image: Option<&Image>,
) {
    fill(
        canvas,
        0.0,
        0.0,
        SCREEN_W,
        SCREEN_H,
        Color::from_rgb(12, 16, 20),
    );
    let first_loop = 1 + 2 * page;
    text(canvas, "LOOPER", 16.0, 28.0, 20.0, Color::WHITE);
    let info = format!(
        "Page {}/{LOOPER_PAGES} · {first_loop}–{}",
        page + 1,
        first_loop + 1
    );
    let info_font = font(15.0);
    let (info_width, _) = info_font.measure_str(&info, None);
    if let Some(pack) = pack {
        // The pack's picture, then its name.
        let mut name_x = 106.0;
        if let Some(image) = image {
            let rect = Rect::from_xywh(106.0, 8.0, 28.0, 28.0);
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), None, true);
            draw_cover(canvas, image, rect);
            canvas.restore();
            name_x = 142.0;
        }
        // The name gets the room up to the page number.
        let name_font = font(15.0);
        let name = fit_text(&name_font, &pack.name, SCREEN_W - 28.0 - info_width - name_x);
        canvas.draw_str(
            &name,
            (name_x, 28.0),
            &name_font,
            &paint(Color::from_rgb(170, 178, 186)),
        );
    }
    canvas.draw_str(
        &info,
        (SCREEN_W - 16.0 - info_width, 28.0),
        &info_font,
        &paint(Color::from_rgb(170, 178, 186)),
    );

    const TOP: f32 = 62.0;
    const BOTTOM: f32 = 240.0;
    const MARGIN: f32 = 12.0;
    const GAP: f32 = 10.0;
    const BAR: f32 = 12.0;
    const BAR_GAP: f32 = 4.0;
    const CELL_GAP: f32 = 3.0;
    let group = (SCREEN_W - 2.0 * MARGIN - 3.0 * GAP) / 4.0;
    let column = group - BAR - BAR_GAP;
    let cell = (BOTTOM - TOP - 5.0 * CELL_GAP) / 6.0;
    let cell_font = font(13.0);
    let label_font = font(14.0);
    for slot in 0..4 {
        let track = 4 * side + slot;
        let (r, g, b) = LOOPER_TRACK_COLORS[track];
        let color = Color::from_rgb(r, g, b);
        let bar_x = MARGIN + slot as f32 * (group + GAP);
        let x = bar_x + BAR + BAR_GAP;
        // Volume bar to the left of the loops, with its percentage above.
        fill(
            canvas,
            bar_x,
            TOP,
            BAR,
            BOTTOM - TOP,
            Color::from_rgb(28, 34, 40),
        );
        if let Some(volume) = volumes[track] {
            let height = (BOTTOM - TOP) * volume.clamp(0.0, 1.0);
            fill(canvas, bar_x, BOTTOM - height, BAR, height, color);
        }
        // Ghost marker: where the physical fader is while it has not caught the volume.
        if let Some(ghost) = ghosts[track] {
            let y = BOTTOM - (BOTTOM - TOP) * ghost.clamp(0.0, 1.0);
            fill(
                canvas,
                bar_x - 3.0,
                y - 2.0,
                BAR + 6.0,
                4.0,
                Color::from_argb(200, 255, 255, 255),
            );
            let mut outline = paint(Color::from_argb(160, 255, 255, 255));
            outline.set_style(PaintStyle::Stroke);
            outline.set_stroke_width(1.0);
            canvas.draw_rect(
                Rect::from_xywh(bar_x - 3.0, y - 2.0, BAR + 6.0, 4.0),
                &outline,
            );
        }
        let label =
            volumes[track].map_or_else(|| "—".to_string(), |v| format!("{:.0}%", v * 100.0));
        let (label_width, _) = label_font.measure_str(&label, None);
        canvas.draw_str(
            &label,
            (bar_x + (group - label_width) / 2.0, 52.0),
            &label_font,
            &paint(Color::WHITE),
        );
        // Six loop cells with the pack's loop names (or the loop number until the pack loads).
        for row in 0..6u8 {
            let y = TOP + f32::from(row) * (cell + CELL_GAP);
            let rect = Rect::from_xywh(x, y + 1.0, column, cell - 2.0);
            let on = playing[track] & (1 << row) != 0;
            if on {
                canvas.draw_round_rect(rect, 3.0, 3.0, &paint(color));
            }
            let mut outline = paint(Color::from_argb(150, r, g, b));
            outline.set_style(PaintStyle::Stroke);
            outline.set_stroke_width(1.0);
            canvas.draw_round_rect(rect, 3.0, 3.0, &outline);
            // A white frame around each column's two loops the pads control on this page.
            if row == 2 * page {
                let frame = Rect::from_xywh(x - 3.0, y - 2.0, column + 6.0, 2.0 * cell + CELL_GAP + 4.0);
                let mut edge = paint(Color::WHITE);
                edge.set_style(PaintStyle::Stroke);
                edge.set_stroke_width(2.0);
                canvas.draw_round_rect(frame, 5.0, 5.0, &edge);
            }
            let cell_label = pack
                .and_then(|pack| pack.loop_name(track, usize::from(row)))
                .map_or_else(|| format!("{}", row + 1), str::to_string);
            let cell_label = fit_text(&cell_font, &cell_label, column - 6.0);
            let (width, bounds) = cell_font.measure_str(&cell_label, None);
            let text_color = if on {
                Color::from_rgb(12, 16, 20)
            } else {
                Color::from_rgb(208, 214, 220)
            };
            canvas.draw_str(
                &cell_label,
                (
                    x + (column - width) / 2.0,
                    y + cell / 2.0 - bounds.center_y(),
                ),
                &cell_font,
                &paint(text_color),
            );
        }
        // Track number under the column, in the track's colour.
        let name = pack
            .and_then(|pack| pack.track_name(track))
            .unwrap_or_else(|| format!("Track {}", track + 1));
        let name = fit_text(&label_font, &name, group);
        let (name_width, _) = label_font.measure_str(&name, None);
        canvas.draw_str(
            &name,
            (bar_x + (group - name_width) / 2.0, 262.0),
            &label_font,
            &paint(color),
        );
    }
}

/// Looper pack picker over the Looper view: the highlighted pack with its neighbours.
pub(super) fn draw_pack_picker(
    canvas: &Canvas,
    packs: &[PackEntry],
    selected: usize,
    current: Option<&LooperPack>,
    images: &HashMap<String, Image>,
) {
    const X: f32 = 40.0;
    const Y: f32 = 46.0;
    const W: f32 = SCREEN_W - 80.0;
    const H: f32 = 190.0;
    let panel = Rect::from_xywh(X, Y, W, H);
    canvas.draw_round_rect(panel, 10.0, 10.0, &paint(Color::from_argb(240, 18, 22, 27)));
    let mut edge = paint(Color::from_rgb(90, 98, 106));
    edge.set_style(PaintStyle::Stroke);
    edge.set_stroke_width(1.5);
    canvas.draw_round_rect(panel, 10.0, 10.0, &edge);
    text(
        canvas,
        "LOOPER PACK",
        X + 16.0,
        Y + 26.0,
        15.0,
        Color::from_rgb(170, 178, 186),
    );
    let count = format!("{}/{}", selected + 1, packs.len());
    let count_font = font(15.0);
    let (count_width, _) = count_font.measure_str(&count, None);
    canvas.draw_str(
        &count,
        (X + W - 16.0 - count_width, Y + 26.0),
        &count_font,
        &paint(Color::from_rgb(170, 178, 186)),
    );
    let row_font = font(20.0);
    for offset in -1i32..=1 {
        let index = selected as i32 + offset;
        if index < 0 || index as usize >= packs.len() {
            continue;
        }
        let pack = &packs[index as usize];
        let y = Y + 88.0 + offset as f32 * 40.0;
        if offset == 0 {
            canvas.draw_round_rect(
                Rect::from_xywh(X + 10.0, y - 26.0, W - 20.0, 36.0),
                6.0,
                6.0,
                &paint(Color::from_argb(90, 255, 255, 255)),
            );
        }
        let loaded = current.is_some_and(|current| current.id == pack.id);
        // The pack's picture to the left of its name.
        let mut name_x = X + 20.0;
        if let Some(image) = images.get(&pack.id) {
            let rect = Rect::from_xywh(X + 16.0, y - 23.0, 30.0, 30.0);
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(rect, 4.0, 4.0), None, true);
            draw_cover(canvas, image, rect);
            if offset != 0 {
                fill(canvas, rect.left, rect.top, rect.width(), rect.height(), Color::from_argb(120, 18, 22, 27));
            }
            canvas.restore();
            name_x = X + 56.0;
        }
        let label = fit_text(
            &row_font,
            &format!("{}{}", pack.name, if loaded { "  ✓" } else { "" }),
            X + W - 20.0 - name_x,
        );
        let color = if offset == 0 {
            Color::WHITE
        } else {
            Color::from_rgb(130, 138, 146)
        };
        canvas.draw_str(&label, (name_x, y), &row_font, &paint(color));
    }
    text(
        canvas,
        "Turn Browse to choose · press Browse to load",
        X + 16.0,
        Y + H - 14.0,
        13.0,
        Color::from_rgb(170, 178, 186),
    );
}

/// Shortens `value` with an ellipsis until it fits in `width`.
pub(super) fn fit_text(font: &Font, value: &str, width: f32) -> String {
    if font.measure_str(value, None).0 <= width {
        return value.to_string();
    }
    let mut chars: Vec<char> = value.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate = format!("{}…", chars.iter().collect::<String>().trim_end());
        if font.measure_str(&candidate, None).0 <= width {
            return candidate;
        }
    }
    String::new()
}
