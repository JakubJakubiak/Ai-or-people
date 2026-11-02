//! 2D drawing on tiny-skia pixmaps: rays, phone, captions, end card.

use std::collections::HashMap;
use std::path::Path;

use ab_glyph::{Font, FontVec, OutlineCurve, VariableFont};
use image::{ImageBuffer, Rgba, RgbaImage, imageops};
use tiny_skia::{
    Color, FillRule, IntSize, Mask, Paint, Path as SkPath, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

pub const W: u32 = 1080;
pub const H: u32 = 1920;
pub const SRC_W: u32 = 1080;
pub const SRC_H: u32 = 2400;

const BG: (u8, u8, u8) = (124, 58, 237);
const RAY: (u8, u8, u8) = (142, 82, 245);
const WHITE: (u8, u8, u8) = (255, 255, 255);
const YELLOW: (u8, u8, u8) = (251, 191, 36);

/// The media card inside a 1080x2400 game screenshot (source pixels).
const CARD: (f32, f32, f32, f32) = (43.0, 530.0, 994.0, 1350.0);
const PHONE_TOP: f32 = 420.0;

fn rgba(c: (u8, u8, u8), a: u8) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, a)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

pub fn ease_out_back(t: f32) -> f32 {
    let (c1, c3) = (1.70158_f32, 2.70158_f32);
    let u = t - 1.0;
    1.0 + c3 * u * u * u + c1 * u * u
}

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> SkPath {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * (1.0 - 0.552_284_75);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + k, x + k, y, x + r, y);
    pb.close();
    pb.finish().expect("rounded rectangle")
}

fn fill(pm: &mut Pixmap, path: &SkPath, c: Color, tf: Transform) {
    pm.fill_path(path, &paint(c), FillRule::Winding, tf, None);
}

// ------------------------------------------------------------------ text

#[derive(Copy, Clone, PartialEq)]
pub enum Anchor {
    /// Left edge on the baseline.
    LeftBase,
    /// Centred horizontally and vertically (by font metrics, like PIL's "mm").
    Middle,
}

/// SF Pro as a variable font; one instance per (weight, optical size class).
pub struct Fonts {
    by_style: HashMap<(u16, bool), FontVec>,
}

impl Fonts {
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(path)?;
        let mut by_style = HashMap::new();
        for weight in [700_u16, 760, 800, 900] {
            for big in [false, true] {
                let mut f = FontVec::try_from_vec(bytes.clone())?;
                f.set_variation(b"wdth", 100.0);
                f.set_variation(b"opsz", if big { 96.0 } else { 28.0 });
                f.set_variation(b"GRAD", 400.0);
                f.set_variation(b"wght", f32::from(weight));
                by_style.insert((weight, big), f);
            }
        }
        Ok(Self { by_style })
    }

    pub fn get(&self, weight: u16, size: f32) -> &FontVec {
        &self.by_style[&(weight, size >= 60.0)]
    }
}

fn em(font: &FontVec) -> f32 {
    font.units_per_em().unwrap_or(1000.0)
}

pub fn text_width(font: &FontVec, size: f32, s: &str) -> f32 {
    let sc = size / em(font);
    s.chars().map(|c| font.h_advance_unscaled(font.glyph_id(c))).sum::<f32>() * sc
}

fn text_path(font: &FontVec, size: f32, s: &str, x: f32, baseline: f32) -> Option<SkPath> {
    let sc = size / em(font);
    let mut pb = PathBuilder::new();
    let mut pen = x;
    for ch in s.chars() {
        let id = font.glyph_id(ch);
        if let Some(outline) = font.outline(id) {
            let map = |p: ab_glyph::Point| (pen + p.x * sc, baseline - p.y * sc);
            let mut last: Option<ab_glyph::Point> = None;
            let mut open = false;
            for curve in &outline.curves {
                let start = match curve {
                    OutlineCurve::Line(a, _) | OutlineCurve::Quad(a, _, _) | OutlineCurve::Cubic(a, _, _, _) => *a,
                };
                if last.map(|l| l.x != start.x || l.y != start.y).unwrap_or(true) {
                    if open {
                        pb.close();
                    }
                    let (sx, sy) = map(start);
                    pb.move_to(sx, sy);
                    open = true;
                }
                match curve {
                    OutlineCurve::Line(_, b) => {
                        let (bx, by) = map(*b);
                        pb.line_to(bx, by);
                        last = Some(*b);
                    }
                    OutlineCurve::Quad(_, c, b) => {
                        let (cx, cy) = map(*c);
                        let (bx, by) = map(*b);
                        pb.quad_to(cx, cy, bx, by);
                        last = Some(*b);
                    }
                    OutlineCurve::Cubic(_, c1, c2, b) => {
                        let (c1x, c1y) = map(*c1);
                        let (c2x, c2y) = map(*c2);
                        let (bx, by) = map(*b);
                        pb.cubic_to(c1x, c1y, c2x, c2y, bx, by);
                        last = Some(*b);
                    }
                }
            }
            if open {
                pb.close();
            }
        }
        pen += font.h_advance_unscaled(id) * sc;
    }
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    pm: &mut Pixmap,
    font: &FontVec,
    size: f32,
    s: &str,
    x: f32,
    y: f32,
    anchor: Anchor,
    colour: Color,
    tf: Transform,
) {
    let sc = size / em(font);
    let (left, baseline) = match anchor {
        Anchor::LeftBase => (x, y),
        Anchor::Middle => {
            let asc = font.ascent_unscaled() * sc;
            let dsc = font.descent_unscaled() * sc;
            (x - text_width(font, size, s) / 2.0, y + (asc + dsc) / 2.0)
        }
    };
    if let Some(path) = text_path(font, size, s, left, baseline) {
        fill(pm, &path, colour, tf);
    }
}

// ------------------------------------------------------------ background

/// Violet sunburst that turns slowly behind the phone.
pub fn background(pm: &mut Pixmap, t: f32) {
    pm.fill(rgba(BG, 255));
    let (cx, cy) = (W as f32 / 2.0, H as f32 * 0.56);
    let rot = (t * 6.0).to_radians();
    let radius = 2600.0_f32;
    let step = 10.0_f32.to_radians();
    let colour = rgba(RAY, 255);
    for i in 0..18 {
        let a0 = rot + (i as f32) * 2.0 * step;
        let a1 = a0 + step;
        let mut pb = PathBuilder::new();
        pb.move_to(cx, cy);
        pb.line_to(cx + radius * a0.cos(), cy + radius * a0.sin());
        pb.line_to(cx + radius * a1.cos(), cy + radius * a1.sin());
        pb.close();
        if let Some(p) = pb.finish() {
            fill(pm, &p, colour, Transform::identity());
        }
    }
}

pub fn sparkle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, colour: (u8, u8, u8)) {
    let k = r * 0.22;
    let pts = [
        (cx, cy - r),
        (cx + k, cy - k),
        (cx + r, cy),
        (cx + k, cy + k),
        (cx, cy + r),
        (cx - k, cy + k),
        (cx - r, cy),
        (cx - k, cy - k),
    ];
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for p in &pts[1..] {
        pb.line_to(p.0, p.1);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        fill(pm, &path, rgba(colour, 255), Transform::identity());
    }
}

// ----------------------------------------------------------------- phone

struct Geom {
    sw: u32,
    sh: u32,
    bezel: u32,
    radius: f32,
    pw: u32,
    ph: u32,
}

impl Geom {
    fn new(scale: f32) -> Self {
        let sw = (780.0 * scale).round() as u32;
        let sh = (sw as f32 * SRC_H as f32 / SRC_W as f32).round() as u32;
        let bezel = (sw as f32 * 0.024).round() as u32;
        let radius = (sw as f32 * 0.075).round();
        Self { sw, sh, bezel, radius, pw: sw + 2 * bezel, ph: sh + 2 * bezel }
    }
}

fn box_blur(data: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    let mut tmp = vec![0.0_f32; data.len()];
    // horizontal
    for y in 0..h {
        let row = &data[y * w..(y + 1) * w];
        let mut sum: f32 = row[..=r.min(w - 1)].iter().sum();
        for x in 0..w {
            tmp[y * w + x] = sum * norm;
            let add = x + r + 1;
            if add < w {
                sum += row[add];
            }
            if x >= r {
                sum -= row[x - r];
            }
        }
    }
    // vertical
    for x in 0..w {
        let mut sum: f32 = (0..=r.min(h - 1)).map(|y| tmp[y * w + x]).sum();
        for y in 0..h {
            data[y * w + x] = sum * norm;
            let add = y + r + 1;
            if add < h {
                sum += tmp[add * w + x];
            }
            if y >= r {
                sum -= tmp[(y - r) * w + x];
            }
        }
    }
}

/// Soft drop shadow of the phone at scale 1, pre-blurred.
pub fn phone_shadow() -> Pixmap {
    let g = Geom::new(1.0);
    let (w, h) = (g.pw + 120, g.ph + 120);
    let mut pm = Pixmap::new(w, h).expect("shadow pixmap");
    fill(
        &mut pm,
        &rrect(60.0, 80.0, g.pw as f32, g.ph as f32, g.radius + g.bezel as f32),
        Color::from_rgba8(0, 0, 0, 128),
        Transform::identity(),
    );
    let mut alpha: Vec<f32> = pm.data().chunks_exact(4).map(|p| f32::from(p[3])).collect();
    for _ in 0..3 {
        box_blur(&mut alpha, w as usize, h as usize, 17);
    }
    for (px, a) in pm.data_mut().chunks_exact_mut(4).zip(alpha) {
        px.copy_from_slice(&[0, 0, 0, a.round().clamp(0.0, 255.0) as u8]);
    }
    pm
}

/// Draws the phone with the 1080x2400 RGBA screenshot `src` on its screen.
/// `scale > 1` zooms into the phone around source row `focus_y`.
pub fn draw_phone(pm: &mut Pixmap, shadow: &Pixmap, src: &[u8], scale: f32, focus_y: f32, shake: i32) {
    let g1 = Geom::new(1.0);
    let g = Geom::new(scale);

    let view = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(SRC_W, SRC_H, src).expect("source frame size");
    let screen = imageops::resize(&view, g.sw, g.sh, imageops::FilterType::Triangle);
    let screen_pm = Pixmap::from_vec(screen.into_raw(), IntSize::from_wh(g.sw, g.sh).expect("size")).expect("screen");

    let (pw, ph, b) = (g.pw as f32, g.ph as f32, g.bezel as f32);
    let mut layer = Pixmap::new(g.pw, g.ph).expect("phone layer");
    let outer = g.radius + b;
    fill(&mut layer, &rrect(0.0, 0.0, pw, ph, outer), Color::from_rgba8(58, 58, 70, 255), Transform::identity());
    let inset = 6.0 * scale;
    fill(
        &mut layer,
        &rrect(inset, inset, pw - 2.0 * inset, ph - 2.0 * inset, outer),
        Color::from_rgba8(10, 10, 13, 255),
        Transform::identity(),
    );
    let mut mask = Mask::new(g.pw, g.ph).expect("mask");
    mask.fill_path(&rrect(b, b, g.sw as f32, g.sh as f32, g.radius), FillRule::Winding, true, Transform::identity());
    layer.draw_pixmap(g.bezel as i32, g.bezel as i32, screen_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));

    let x = ((W as f32 - pw) / 2.0).floor() as i32 + shake;
    let y = if scale == 1.0 {
        PHONE_TOP as i32
    } else {
        let fy = PHONE_TOP + g1.bezel as f32 + focus_y * g1.sh as f32 / SRC_H as f32;
        (fy - (fy - PHONE_TOP) * scale).round() as i32
    };
    if scale == 1.0 {
        pm.draw_pixmap(x - 60, y - 60, shadow.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    pm.draw_pixmap(x, y, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

// -------------------------------------------------------------- captions

/// Two-part headline that pops in (scale overshoot) when it appears.
pub fn caption(pm: &mut Pixmap, fonts: &Fonts, white: &str, yellow: &str, age: f32, y: f32, backing: bool) {
    let s = 0.6 + 0.4 * ease_out_back((age / 0.22).min(1.0));
    let mut size = 120.0_f32;
    let (mut font, mut gap, mut tw);
    loop {
        font = fonts.get(900, size);
        gap = text_width(font, size, &format!("{white} ")) - text_width(font, size, white);
        tw = text_width(font, size, white) + gap + text_width(font, size, yellow);
        if tw > W as f32 * 0.92 && size > 60.0 {
            size -= 6.0;
        } else {
            break;
        }
    }
    let sc = size / em(font);
    let asc = font.ascent_unscaled() * sc;
    let desc = -font.descent_unscaled() * sc;
    let (lw, lh) = (tw + 60.0, asc + desc + 60.0);
    let tf = Transform::from_translate(W as f32 / 2.0, y + lh / 2.0).pre_scale(s, s).pre_translate(-lw / 2.0, -lh / 2.0);

    if backing {
        fill(pm, &rrect(0.0, 10.0, lw, lh - 20.0, 40.0), Color::from_rgba8(76, 29, 149, 235), tf);
    }
    let base = 30.0 + asc;
    let wx = 30.0;
    let yx = 30.0 + text_width(font, size, white) + gap;
    let shadow = Color::from_rgba8(30, 10, 70, 160);
    draw_text(pm, font, size, white, wx, base + 8.0, Anchor::LeftBase, shadow, tf);
    draw_text(pm, font, size, yellow, yx, base + 8.0, Anchor::LeftBase, shadow, tf);
    draw_text(pm, font, size, white, wx, base, Anchor::LeftBase, rgba(WHITE, 255), tf);
    draw_text(pm, font, size, yellow, yx, base, Anchor::LeftBase, rgba(YELLOW, 255), tf);
}

/// Hook headline: two big centred lines, white over yellow.
pub fn stacked(pm: &mut Pixmap, fonts: &Fonts, white: &str, yellow: &str, age: f32, y: f32) {
    let s = 0.6 + 0.4 * ease_out_back((age / 0.22).min(1.0));
    for (k, (text, colour)) in [(white, WHITE), (yellow, YELLOW)].into_iter().enumerate() {
        let mut size = 170.0_f32;
        while text_width(fonts.get(900, size), size, text) > W as f32 * 0.9 {
            size -= 6.0;
        }
        let font = fonts.get(900, size);
        let cy = y + k as f32 * 190.0;
        let cx = W as f32 / 2.0;
        let tf = Transform::from_translate(cx, cy).pre_scale(s, s).pre_translate(-cx, -cy);
        draw_text(pm, font, size, text, cx, cy + 10.0, Anchor::Middle, Color::from_rgba8(20, 6, 50, 170), tf);
        draw_text(pm, font, size, text, cx, cy, Anchor::Middle, rgba(colour, 255), tf);
    }
}

/// Short white flash at a cut.
pub fn flash(pm: &mut Pixmap, age: f32) {
    if age < 0.1 {
        let a = (200.0 * (1.0 - age / 0.1)).round() as u8;
        let mut pb = PathBuilder::new();
        pb.push_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, W as f32, H as f32).expect("rect"));
        if let Some(p) = pb.finish() {
            fill(pm, &p, Color::from_rgba8(255, 255, 255, a), Transform::identity());
        }
    }
}

/// 3-2-1 bubble over the phone in the quiz scene (`t` in scene seconds).
pub fn countdown(pm: &mut Pixmap, fonts: &Fonts, t: f32) {
    if t >= 2.1 {
        return;
    }
    let n = 3 - (t / 0.7) as i32;
    let age = t - (3 - n) as f32 * 0.7;
    let s = 0.5 + 0.5 * ease_out_back((age / 0.25).min(1.0));
    let r = (150.0 * s).round();
    let (cx, cy) = (W as f32 / 2.0, 1180.0);
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    if let Some(circle) = pb.finish() {
        fill(pm, &circle, Color::from_rgba8(124, 58, 237, 235), Transform::identity());
        let stroke = Stroke { width: 10.0, ..Stroke::default() };
        pm.stroke_path(&circle, &paint(rgba(WHITE, 255)), &stroke, Transform::identity(), None);
    }
    let size = (200.0 * s).round();
    draw_text(pm, fonts.get(900, size), size, &n.to_string(), cx, cy + 8.0, Anchor::Middle, rgba(WHITE, 255), Transform::identity());
}

// ------------------------------------------------------------- full shots

/// Hook shot: the media card of the game fills the whole frame, darker at the
/// top, with a slow push-in (`zoom` >= 1).
pub fn full_bleed(pm: &mut Pixmap, src: &[u8], zoom: f32) {
    let (cx0, cy0, cw, ch) = CARD;
    let s = H as f32 / ch * zoom;
    let (ww, hh) = (W as f32 / s, H as f32 / s);
    let (x0, y0) = ((cx0 + cw / 2.0 - ww / 2.0).round() as u32, (cy0 + ch / 2.0 - hh / 2.0).round() as u32);
    let view = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(SRC_W, SRC_H, src).expect("source frame size");
    let sub = imageops::crop_imm(&view, x0, y0, ww.round() as u32, hh.round() as u32);
    let mut out: RgbaImage = imageops::resize(&*sub, W, H, imageops::FilterType::Triangle);
    for (y, row) in out.rows_mut().enumerate() {
        let a = (190.0 - (y as f32 * 0.35).round()).max(0.0) / 255.0;
        if a <= 0.0 {
            continue;
        }
        for px in row {
            px.0[0] = (f32::from(px.0[0]) * (1.0 - a) + 20.0 * a) as u8;
            px.0[1] = (f32::from(px.0[1]) * (1.0 - a) + 6.0 * a) as u8;
            px.0[2] = (f32::from(px.0[2]) * (1.0 - a) + 50.0 * a) as u8;
        }
    }
    let shot = Pixmap::from_vec(out.into_raw(), IntSize::from_wh(W, H).expect("size")).expect("hook frame");
    pm.draw_pixmap(0, 0, shot.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// Closing card: icon, name, "Free on Google Play".
pub fn end_card(pm: &mut Pixmap, fonts: &Fonts, icon: &RgbaImage, t: f32, global_t: f32) {
    background(pm, global_t);
    let k = ease_out_back((t / 0.4).min(1.0));
    let icon_s = ((300.0 * k).round() as u32).max(1);
    let resized = imageops::resize(icon, icon_s, icon_s, imageops::FilterType::Lanczos3);
    let icon_pm = Pixmap::from_vec(resized.into_raw(), IntSize::from_wh(icon_s, icon_s).expect("size")).expect("icon");
    let mut mask = Mask::new(icon_s, icon_s).expect("mask");
    mask.fill_path(
        &rrect(0.0, 0.0, icon_s as f32, icon_s as f32, icon_s as f32 * 0.22),
        FillRule::Winding,
        true,
        Transform::identity(),
    );
    let (ix, iy) = ((W - icon_s) as i32 / 2, 470 + (300 - icon_s as i32) / 2);
    let mut layer = Pixmap::new(icon_s, icon_s).expect("icon layer");
    layer.draw_pixmap(0, 0, icon_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
    pm.draw_pixmap(ix, iy, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

    if t > 0.3 {
        caption(pm, fonts, "Human or", "AI?", t - 0.3, 840.0, false);
    }
    let cx = W as f32 / 2.0;
    if t > 0.8 {
        draw_text(pm, fonts.get(760, 56.0), 56.0, "Train your eye for AI fakes", cx, 1060.0, Anchor::Middle, rgba(WHITE, 255), Transform::identity());
    }
    if t > 1.2 {
        let k2 = ease_out_back(((t - 1.2) / 0.3).min(1.0));
        let (bw, bh) = ((720.0 * k2).round(), (150.0 * k2).round());
        if bw > 10.0 {
            let (bx, by) = ((W as f32 - bw) / 2.0, 1200.0 + (150.0 - bh) / 2.0);
            fill(pm, &rrect(bx, by, bw, bh, bh / 2.0), Color::from_rgba8(0, 0, 0, 255), Transform::identity());
            if k2 > 0.6 {
                let mid = by + bh / 2.0;
                draw_text(pm, fonts.get(700, 36.0), 36.0, "FREE ON", cx, mid - 26.0, Anchor::Middle, Color::from_rgba8(220, 220, 230, 255), Transform::identity());
                draw_text(pm, fonts.get(800, 64.0), 64.0, "Google Play", cx, mid + 22.0, Anchor::Middle, rgba(WHITE, 255), Transform::identity());
            }
        }
    }
    if t > 1.8 {
        draw_text(pm, fonts.get(700, 44.0), 44.0, "Photos \u{b7} Videos \u{b7} Music", cx, 1440.0, Anchor::Middle, Color::from_rgba8(255, 255, 255, 230), Transform::identity());
    }
    sparkle(pm, 200.0, 560.0, 34.0, YELLOW);
    sparkle(pm, 880.0, 700.0, 24.0, WHITE);
    sparkle(pm, 860.0, 1520.0, 28.0, YELLOW);
}

/// Paints over the ad banner at the bottom of the screenshot with the colour
/// of the row above it, so the promo never shows an ad.
pub fn hide_ad(frame: &mut [u8], ad_top: u32) {
    let row = (SRC_W * 4) as usize;
    let (head, tail) = frame.split_at_mut(ad_top as usize * row);
    let reference = &head[(ad_top as usize - 4) * row..(ad_top as usize - 3) * row];
    for line in tail.chunks_exact_mut(row) {
        line.copy_from_slice(reference);
    }
}
