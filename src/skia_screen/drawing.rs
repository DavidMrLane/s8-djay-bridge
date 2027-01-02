use super::*;
pub(super) fn paint(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_color(color);
    p.set_anti_alias(true);
    p
}

pub(super) fn fill(canvas: &Canvas, x: f32, y: f32, w: f32, h: f32, color: Color) {
    canvas.draw_rect(Rect::from_xywh(x, y, w, h), &paint(color));
}

pub(super) fn waveform_paint(color: Color) -> Paint {
    thread_local! {
        static WAVEFORM_PAINT: Paint = {
            let mut p = paint(Color::WHITE);
            let effect = RuntimeEffect::make_for_color_filter(
                "
                half4 main(half4 rgba) {
                    if (rgba.a == 0.0) return rgba;
                    rgba.rgb /= rgba.a;
                    half green = smoothstep(0.08, 0.30, rgba.g - max(rgba.r, rgba.b));
                    rgba.rb *= 1.0 - 0.35 * green;
                    // The S8 panel shows djay's ambers yellower than the Mac does.
                    half top = max(rgba.r, 0.001);
                    half gap = (rgba.r - rgba.g) / top;
                    half amber = smoothstep(0.25, 0.55, (rgba.r - rgba.b) / top)
                               * smoothstep(0.12, 0.22, gap)
                               * (1.0 - smoothstep(0.55, 0.75, gap));
                    rgba.g *= 1.0 - 0.14 * amber;
                    rgba.rgb *= rgba.a;
                    return rgba;
                }
                ",
                None,
            ).expect("compiling waveform color correction");
            p.set_color_filter(effect.make_color_filter(Data::new_empty(), None));
            p
        };
    }
    WAVEFORM_PAINT.with(|base| {
        let mut p = base.clone();
        p.set_color(color);
        p
    })
}

pub(super) fn draw_waveform_image(canvas: &Canvas, image: &Image, rect: Rect) {
    canvas.draw_image_rect(image, None, rect, &waveform_paint(Color::WHITE));
}

pub(super) fn fill_waveform(canvas: &Canvas, x: f32, y: f32, w: f32, h: f32, color: Color) {
    canvas.draw_rect(Rect::from_xywh(x, y, w, h), &waveform_paint(color));
}

#[cfg(test)]
#[test]
pub(super) fn waveform_correction_keeps_pink_and_saturates_green() {
    let mut surface = SkiaGpuContext::cpu().create_surface(6, 1).unwrap();
    let source = [
        [245, 45, 105],
        [35, 100, 220],
        [160, 45, 220],
        [110, 215, 90],
        [215, 220, 40],
        [40, 220, 215],
    ];
    for (index, &[r, g, b]) in source.iter().enumerate() {
        fill_waveform(
            surface.canvas(),
            index as f32,
            0.0,
            1.0,
            1.0,
            Color::from_rgb(r, g, b),
        );
    }
    let info = encdr_skia::ImageInfo::new(
        (6, 1),
        encdr_skia::ColorType::RGBA8888,
        encdr_skia::AlphaType::Unpremul,
        None,
    );
    let mut rgba = [0; 24];
    assert!(surface.read_pixels(&info, &mut rgba, 24, (0, 0)));
    assert_eq!(&rgba[..2], &[245, 45]);
    // djay's pink keeps its blue: without it the S8 shows it red.
    assert!((100..=106).contains(&rgba[2]));
    assert_eq!(&rgba[4..12], &[35, 100, 220, 255, 160, 45, 220, 255]);
    assert!(rgba[12] < 110 && rgba[14] < 90);
    assert_eq!(rgba[13], 215);
    assert_eq!(&rgba[16..], &[215, 220, 40, 255, 40, 220, 215, 255]);
}

pub(super) fn font(size: f32) -> Font {
    static TYPEFACE: OnceLock<Option<Typeface>> = OnceLock::new();
    let typeface =
        TYPEFACE.get_or_init(|| FontMgr::new().match_family_style("Arial", FontStyle::normal()));
    let mut font = typeface
        .as_ref()
        .map(|face| Font::new(face.clone(), size))
        .unwrap_or_else(|| {
            let mut font = Font::default();
            font.set_size(size);
            font
        });
    font.set_scale_x(0.90);
    font
}

pub(super) fn text(canvas: &Canvas, value: &str, x: f32, y: f32, size: f32, color: Color) {
    canvas.draw_str(value, (x, y), &font(size), &paint(color));
}

pub(super) fn draw_value_overlay(canvas: &Canvas, label: &str, offset: Option<&str>) {
    let value_font = font(72.0);
    let (width, bounds) = value_font.measure_str(label, None);
    let center_x = SCREEN_W / 2.0;
    let center_y = SCREEN_H / 2.0;
    let value_y = if offset.is_some() {
        center_y - 10.0
    } else {
        center_y
    };
    let offset_font = font(18.0);
    let offset_width = offset.map_or(0.0, |label| offset_font.measure_str(label, None).0);
    let panel_width = width.max(offset_width) + 48.0;
    fill(
        canvas,
        center_x - panel_width / 2.0,
        center_y - 56.0,
        panel_width,
        112.0,
        Color::from_argb(220, 8, 11, 14),
    );
    canvas.draw_str(
        label,
        (center_x - width / 2.0, value_y - bounds.center_y()),
        &value_font,
        &paint(Color::WHITE),
    );
    if let Some(offset) = offset {
        canvas.draw_str(
            offset,
            (center_x - offset_width / 2.0, center_y + 42.0),
            &offset_font,
            &paint(Color::from_rgb(190, 205, 214)),
        );
    }
}

pub(super) fn open_key(camelot: &str) -> String {
    let Some((number, mode)) = camelot
        .strip_suffix('A')
        .map(|number| (number, 'm'))
        .or_else(|| camelot.strip_suffix('B').map(|number| (number, 'd')))
    else {
        return camelot.to_owned();
    };
    match number.parse::<u8>() {
        Ok(number @ 1..=12) => format!("{}{mode}", (number + 4) % 12 + 1),
        _ => camelot.to_owned(),
    }
}

pub(super) fn fit_width(value: &str, width: f32, size: f32) -> String {
    let font = font(size);
    if font.measure_str(value, None).0 <= width {
        return value.to_owned();
    }
    let budget = width - font.measure_str("…", None).0;
    let end = value
        .char_indices()
        .map(|(index, _)| index)
        .take_while(|&index| font.measure_str(&value[..index], None).0 <= budget)
        .last()
        .unwrap_or(0);
    format!("{}…", &value[..end])
}

/// The same amber correction as in `waveform_paint`, for colours drawn outside the waveform.
pub(super) fn panel_color(color: Color) -> Color {
    let step = |from: f32, to: f32, value: f32| {
        let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let (r, g, b) = (f32::from(color.r()), f32::from(color.g()), f32::from(color.b()));
    let top = r.max(0.255);
    let gap = (r - g) / top;
    let amber = step(0.25, 0.55, (r - b) / top)
        * step(0.12, 0.22, gap)
        * (1.0 - step(0.55, 0.75, gap));
    Color::from_rgb(color.r(), (g * (1.0 - 0.14 * amber)).round() as u8, color.b())
}

#[test]
fn panel_color_moves_ambers_to_orange_and_leaves_the_rest() {
    let same = [[215, 220, 40], [255, 224, 77], [245, 45, 105], [35, 100, 220], [160, 45, 220], [230, 235, 240]];
    for [r, g, b] in same {
        let color = panel_color(Color::from_rgb(r, g, b));
        assert_eq!((color.r(), color.b()), (r, b));
        assert!(g - color.g() <= 14, "{r} {g} {b} became {color:?}");
    }
    let amber = panel_color(Color::from_rgb(230, 170, 60));
    assert!((144..=150).contains(&amber.g()), "{amber:?}");
}

pub(super) fn cue_color(deck: &DeckUpdate, id: u32) -> Color {
    let rgb = deck.cue_colors.get(&id).copied().unwrap_or_else(|| {
        [
            0xffff5656, 0xff53d9ff, 0xffb77bff, 0xffffbd4a, 0xff67e184, 0xffff72ce, 0xfff5e95b,
            0xff7f9cff,
        ][id as usize % 8]
    });
    panel_color(Color::from_rgb(
        ((rgb >> 16) & 255) as u8,
        ((rgb >> 8) & 255) as u8,
        (rgb & 255) as u8,
    ))
}

pub(super) fn triangle(canvas: &Canvas, x: f32, y: f32, color: Color, down: bool) {
    let mut path = PathBuilder::new();
    path.move_to((x, y));
    if down {
        path.line_to((x - 5.0, y - 7.0));
        path.line_to((x + 5.0, y - 7.0));
    } else {
        path.line_to((x - 5.0, y + 7.0));
        path.line_to((x + 5.0, y + 7.0));
    }
    path.close();
    let mut p = paint(color);
    p.set_style(PaintStyle::Fill);
    canvas.draw_path(&path.detach(), &p);
}

pub(super) fn draw_cover(canvas: &Canvas, image: &Image, rect: Rect) {
    canvas.draw_image_rect(image, None, rect, &paint(Color::WHITE));
}

pub(super) fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "--:--".into();
    }
    let seconds = seconds as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// On for 400 ms, off for 400 ms.
pub(super) fn blink_phase() -> bool {
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_millis() / 400) % 2 == 0
}

/// A colour per key around the Camelot wheel (minor keys a little darker).
pub(super) fn key_color(camelot: &str) -> Option<Color> {
    let (number, minor) = match camelot.strip_suffix('A') {
        Some(number) => (number, true),
        None => (camelot.strip_suffix('B')?, false),
    };
    let number: u8 = number.parse().ok().filter(|n| (1..=12).contains(n))?;
    let hue = f32::from(number - 1) / 12.0 * 360.0;
    let (s, v) = if minor { (0.65, 0.80) } else { (0.50, 0.95) };
    Some(hsv(hue, s, v))
}

pub(super) fn hsv(h: f32, s: f32, v: f32) -> Color {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |v: f32| ((v + m) * 255.0).round() as u8;
    Color::from_rgb(to(r), to(g), to(b))
}

pub(super) fn is_light(color: Color) -> bool {
    0.299 * f32::from(color.r()) + 0.587 * f32::from(color.g()) + 0.114 * f32::from(color.b())
        > 150.0
}

/// djay's cue name (its phrase names such as "Intro", "Drop") as a tag to the right of the cue,
/// like djay's phrase labels.
pub(super) fn draw_cue_name(canvas: &Canvas, x: f32, name: &str, color: Color) {
    if name.trim().is_empty() {
        return;
    }
    // Default names ("Cue 3") show as just their number to keep the waveform clear.
    let name = match name.strip_prefix("Cue ") {
        Some(number) if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) => number,
        _ => name,
    };
    let label_font = font(12.0);
    let label = fit_text(&label_font, name, 110.0);
    let (width, _) = label_font.measure_str(&label, None);
    let left = x + 6.0;
    if left > SCREEN_W || left + width + 8.0 < 0.0 {
        return;
    }
    let tag = Rect::from_xywh(left, DETAIL_TOP + 3.0, width + 8.0, 16.0);
    canvas.draw_round_rect(
        tag,
        3.0,
        3.0,
        &paint(Color::from_argb(
            200,
            color.r() / 3,
            color.g() / 3,
            color.b() / 3,
        )),
    );
    let mut edge = paint(color);
    edge.set_style(PaintStyle::Stroke);
    edge.set_stroke_width(1.0);
    canvas.draw_round_rect(tag, 3.0, 3.0, &edge);
    canvas.draw_str(
        &label,
        (left + 4.0, DETAIL_TOP + 15.0),
        &label_font,
        &paint(Color::WHITE),
    );
}

pub(super) const FOLDER_BLUE: Color = Color::from_rgb(64, 156, 255);

/// A small folder icon: a tab on the top left and a rounded body.
pub(super) fn draw_folder(canvas: &Canvas, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let mut p = paint(color);
    p.set_anti_alias(true);
    let tab = Rect::from_xywh(x, y, w * 0.45, h * 0.3);
    canvas.draw_rrect(RRect::new_rect_xy(tab, 1.5, 1.5), &p);
    let body = Rect::from_xywh(x, y + h * 0.18, w, h * 0.82);
    canvas.draw_rrect(RRect::new_rect_xy(body, 2.0, 2.0), &p);
}
