use crate::i18n;
use crate::model::{self, Mode, Pool, Snapshot, Time};
use crate::storage::{self, History};
use ab_glyph::{Font, FontVec, ScaleFont, VariableFont, point};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

type Rgb = [u8; 3];
const CANVAS: Rgb = [13, 13, 14];
const SURFACE: Rgb = [20, 21, 22];
const RAISED: Rgb = [27, 28, 30];
const HAIRLINE: Rgb = [38, 40, 42];
const TEXT: Rgb = [242, 242, 243];
const MUTE: Rgb = [156, 156, 157];
const FAINT: Rgb = [106, 107, 108];
const OK: Rgb = [89, 212, 153];
const WARN: Rgb = [255, 197, 51];
const BAD: Rgb = [255, 97, 97];
const UNKNOWN: Rgb = [85, 87, 90];

pub(crate) fn provider(key: &str) -> Rgb {
    match key {
        "claude" => [217, 119, 87],
        "codex" => [232, 232, 232],
        "antigravity" => [87, 166, 255],
        "copilot" => [143, 163, 184],
        "meshy" => [196, 224, 90],
        _ => UNKNOWN,
    }
}
pub(crate) fn status(left: Option<f64>) -> Rgb {
    match left {
        Some(v) if v >= 50.0 => OK,
        Some(v) if v >= 20.0 => WARN,
        Some(_) => BAD,
        None => UNKNOWN,
    }
}
fn mode_color(m: Mode) -> Rgb {
    match m {
        Mode::Full => OK,
        Mode::Balanced => WARN,
        Mode::Eco => BAD,
        Mode::Unknown => UNKNOWN,
    }
}
pub struct Fonts {
    regular: FontVec,
    bold: Option<FontVec>,
    variable: bool,
}
impl Fonts {
    pub fn load() -> anyhow::Result<Self> {
        let root = std::path::PathBuf::from(
            std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()),
        )
        .join("Fonts");
        let load = |name: &str| {
            std::fs::read(root.join(name))
                .ok()
                .and_then(|b| FontVec::try_from_vec(b).ok())
        };
        if let Some(regular) = load("SegUIVar.ttf") {
            Ok(Self {
                regular,
                bold: None,
                variable: true,
            })
        } else {
            Ok(Self {
                regular: load("segoeui.ttf")
                    .ok_or_else(|| anyhow::anyhow!("Segoe UI bulunamadı"))?,
                bold: load("segoeuib.ttf"),
                variable: false,
            })
        }
    }
    fn font(&mut self, weight: f32, px: f32) -> &FontVec {
        if self.variable {
            self.regular.set_variation(b"wght", weight);
            self.regular.set_variation(b"opsz", px.clamp(8.0, 36.0));
            &self.regular
        } else if weight >= 600.0 {
            self.bold.as_ref().unwrap_or(&self.regular)
        } else {
            &self.regular
        }
    }
    pub(crate) fn width(&mut self, s: &str, px: f32, weight: f32) -> f32 {
        let font = self.font(weight, px);
        let scaled = font.as_scaled(font.pt_to_px_scale(px * 0.75).unwrap_or(px.into()));
        s.chars()
            .map(|c| scaled.h_advance(font.glyph_id(if c.is_ascii_digit() { '0' } else { c })))
            .sum()
    }
    pub(crate) fn draw(
        &mut self,
        pm: &mut Pixmap,
        s: &str,
        pos: (f32, f32),
        px: f32,
        weight: f32,
        rgb: Rgb,
    ) {
        let font = self.font(weight, px);
        let scale = font.pt_to_px_scale(px * 0.75).unwrap_or(px.into());
        let scaled = font.as_scaled(scale);
        let mut pen = pos.0;
        let baseline = pos.1 + scaled.ascent() + (px - scaled.height()) / 2.0;
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        for c in s.chars() {
            let id = font.glyph_id(c);
            let natural_advance = scaled.h_advance(id);
            let advance = if c.is_ascii_digit() {
                scaled.h_advance(font.glyph_id('0'))
            } else {
                natural_advance
            };
            if let Some(g) = font.outline_glyph(id.with_scale_and_position(
                scale,
                point(pen + (advance - natural_advance) / 2.0, baseline),
            )) {
                let b = g.px_bounds();
                g.draw(|x, y, coverage| {
                    let x = b.min.x as i32 + x as i32;
                    let y = b.min.y as i32 + y as i32;
                    if x >= 0 && y >= 0 && x < w && y < h {
                        let i = ((y * w + x) * 4) as usize;
                        let d = &mut pm.data_mut()[i..i + 4];
                        let a = coverage.clamp(0.0, 1.0);
                        for k in 0..3 {
                            d[k] = (rgb[k] as f32 * a + d[k] as f32 * (1.0 - a)).round() as u8;
                        }
                        d[3] = (255.0 * a + d[3] as f32 * (1.0 - a)).round() as u8;
                    }
                });
            }
            pen += advance;
        }
    }
}
pub(crate) fn paint(rgb: Rgb, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(rgb[0], rgb[1], rgb[2], alpha);
    p.anti_alias = true;
    p
}
pub(crate) fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.5522848;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish()
}
fn round(pm: &mut Pixmap, rect: (f32, f32, f32, f32), r: f32, rgb: Rgb, scale: f32) {
    if let Some(path) = rounded_path(rect.0, rect.1, rect.2, rect.3, r) {
        pm.fill_path(
            &path,
            &paint(rgb, 255),
            tiny_skia::FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}
fn credit_icon_label(balance: f64) -> String {
    if balance >= 1000.0 {
        format!("{:.0}k", balance / 1000.0)
    } else {
        format!("{:.0}", balance.floor())
    }
}
pub fn icon(fonts: &mut Fonts, p: &Pool, now: Time, initial: bool, size: u32) -> Pixmap {
    let mut pm = Pixmap::new(size, size).unwrap();
    let n = size as f32;
    round(&mut pm, (0.0, 0.0, n, n), 2.0, CANVAS, 1.0);
    // The empty-state icon (nothing detected) is a single gray "…".
    let empty_state = p.key == "kotam";
    let initial = initial || empty_state;
    let left = p.narrowest(now).and_then(|w| w.left(now));
    let credit_balance = p
        .windows
        .iter()
        .filter(|_| p.key == "meshy")
        .find_map(|w| w.credit_balance(now));
    let unlimited = p
        .windows
        .iter()
        .any(|w| !w.extra() && w.unlimited && w.known(now));
    let color = if initial {
        UNKNOWN
    } else if credit_balance.is_some() {
        TEXT
    } else if unlimited {
        OK
    } else {
        status(left)
    };
    if !initial && (unlimited || left == Some(100.0)) {
        let r = n * 0.29;
        if let Some(path) = PathBuilder::from_circle(n / 2.0, n / 2.0 + 1.0, r) {
            pm.stroke_path(
                &path,
                &paint(color, 255),
                &Stroke {
                    width: (n * 0.15).max(2.0),
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    } else {
        let label = if initial {
            "…".into()
        } else if let Some(balance) = credit_balance {
            credit_icon_label(balance)
        } else {
            left.map_or_else(|| "?".into(), |v| format!("{:.0}", v.min(99.0)))
        };
        let mut px = n * if label.chars().count() > 2 {
            0.46
        } else {
            0.62
        };
        let width = fonts.width(&label, px, 700.0);
        if width > n * 0.94 {
            px *= n * 0.94 / width;
        }
        let width = fonts.width(&label, px, 700.0);
        fonts.draw(
            &mut pm,
            &label,
            ((n - width) / 2.0, (n - px) / 2.0 + 1.0),
            px,
            700.0,
            color,
        );
    }
    let d = if size <= 20 { 3.0 } else { 4.0 };
    if empty_state {
        return pm;
    }
    if let Some(path) = PathBuilder::from_circle(n - d / 2.0 - 1.0, d / 2.0 + 1.0, d / 2.0) {
        pm.fill_path(
            &path,
            &paint(provider(&p.key), 255),
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pm
}

struct Draw<'a> {
    fonts: &'a mut Fonts,
    pm: Option<&'a mut Pixmap>,
    scale: f32,
    offset: f32,
}
impl Draw<'_> {
    fn text(&mut self, s: &str, x: f32, y: f32, px: f32, weight: f32, color: Rgb) {
        if let Some(pm) = &mut self.pm {
            let y = y - self.offset;
            if y * self.scale < pm.height() as f32 && y + px > 0.0 {
                self.fonts.draw(
                    pm,
                    s,
                    (x * self.scale, y * self.scale),
                    px * self.scale,
                    weight,
                    color,
                );
            }
        }
    }
    fn right(&mut self, s: &str, x: f32, y: f32, px: f32, weight: f32, color: Rgb) {
        let w = self.fonts.width(s, px, weight);
        self.text(s, x - w, y, px, weight, color)
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgb) {
        if let Some(pm) = &mut self.pm {
            round(pm, (x, y - self.offset, w, h), r, color, self.scale);
        }
    }
    fn wrap(&mut self, s: &str, x: f32, mut y: f32, width: f32, color: Rgb) -> f32 {
        let mut line = String::new();
        for word in s.split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if self.fonts.width(&next, 12.0, 400.0) > width && !line.is_empty() {
                self.text(&line, x, y, 12.0, 400.0, color);
                y += 16.0;
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for c in word.chars() {
                line.push(c);
                if self.fonts.width(&line, 12.0, 400.0) > width {
                    line.pop();
                    self.text(&line, x, y, 12.0, 400.0, color);
                    y += 16.0;
                    line.clear();
                    line.push(c);
                }
            }
        }
        if !line.is_empty() {
            self.text(&line, x, y, 12.0, 400.0, color);
            y += 16.0;
        }
        y
    }
    fn graph(&mut self, values: &[(f64, Option<f64>)], y: f32) {
        let Some(pm) = &mut self.pm else { return };
        let mut path = PathBuilder::new();
        let mut connected = false;
        for (x, value) in values {
            if let Some(v) = value {
                let (x, y) = (
                    28.0 + 278.0 * (*x as f32).clamp(0.0, 1.0),
                    y - self.offset + 24.0 * (1.0 - (*v as f32) / 100.0),
                );
                if connected {
                    path.line_to(x, y)
                } else {
                    path.move_to(x, y)
                }
                connected = true;
            }
        }
        if let Some(path) = path.finish() {
            pm.stroke_path(
                &path,
                &paint(MUTE, 255),
                &Stroke {
                    width: 1.5,
                    ..Default::default()
                },
                Transform::from_scale(self.scale, self.scale),
                None,
            );
        }
    }
    fn pool(&mut self, p: &Pool, history: &[History], now: Time, mut y: f32) -> f32 {
        self.rect(28.0, y + 5.0, 8.0, 8.0, 4.0, provider(&p.key));
        let mode = p.mode(now);
        let mode_x = 352.0 - self.fonts.width(mode.label(), 12.0, 400.0);
        let name = model::pool_name(&p.key);
        self.text(name, 44.0, y, 13.0, 600.0, TEXT);
        if mode != Mode::Unknown {
            self.text(mode.label(), mode_x, y, 12.0, 400.0, mode_color(mode));
        }
        let plan_x = 44.0 + self.fonts.width(name, 13.0, 600.0) + 8.0;
        if !p.plan.is_empty() {
            if plan_x + self.fonts.width(&p.plan, 12.0, 400.0) <= mode_x - 8.0 {
                self.text(&p.plan, plan_x, y, 12.0, 400.0, MUTE);
            } else {
                y += 18.0;
                y = self.wrap(&p.plan, 44.0, y, 308.0, MUTE) - 18.0;
            }
        }
        y += 30.0;
        if p.windows.is_empty() {
            self.text(i18n::t("unknown"), 28.0, y, 12.0, 400.0, UNKNOWN);
            y += 16.0;
        }
        for (i, w) in p.windows.iter().enumerate() {
            if i > 0 {
                y += 12.0;
            }
            let left = w.left(now);
            if w.extra() {
                let label = left.map_or_else(
                    || i18n::t("extra_unknown").into(),
                    |v| i18n::extra(100.0 - v),
                );
                self.text(
                    &label,
                    28.0,
                    y,
                    12.0,
                    400.0,
                    if left.is_some() { MUTE } else { UNKNOWN },
                );
                y += 16.0;
                continue;
            }
            let credits = (p.key == "meshy").then(|| w.credit_balance(now)).flatten();
            if (w.unlimited && w.known(now)) || credits.is_some() {
                let label = if w.unlimited {
                    i18n::t("unlimited").into()
                } else {
                    i18n::credits(credits.unwrap_or_default())
                };
                self.text(&w.label(), 28.0, y, 12.0, 400.0, MUTE);
                self.right(&label, 352.0, y, 20.0, 600.0, TEXT);
                y += 24.0;
                if let Some(t) = w.reset {
                    self.text(&i18n::reset(t, now), 28.0, y, 12.0, 400.0, FAINT);
                    y += 16.0;
                }
                continue;
            }
            let label = left.map_or_else(|| i18n::t("unknown").into(), i18n::remaining);
            let value_px = if left.is_some() { 20.0 } else { 12.0 };
            let available = 324.0 - self.fonts.width(&label, value_px, 600.0) - 8.0;
            let end = self.wrap(&w.label(), 28.0, y + 4.0, available.max(32.0), MUTE);
            self.right(
                &label,
                352.0,
                y,
                value_px,
                600.0,
                if left.is_some() { TEXT } else { UNKNOWN },
            );
            y = (y + 28.0).max(end + 4.0);
            self.rect(28.0, y, 324.0, 6.0, 4.0, RAISED);
            if let Some(v) = left {
                self.rect(28.0, y, 324.0 * bar_fraction(v), 6.0, 4.0, status(left));
            }
            if let Some(v) = marker_fraction(w, now)
                && let Some(pm) = &mut self.pm
                && let Some(r) = Rect::from_xywh(
                    (28.0 + 324.0 * v) * self.scale,
                    (y - self.offset - 2.0) * self.scale,
                    self.scale,
                    10.0 * self.scale,
                )
            {
                pm.fill_rect(r, &paint(TEXT, 179), Transform::identity(), None);
            }
            y += 12.0;
            if left.is_none() {
                self.text(i18n::t("waiting"), 28.0, y, 12.0, 400.0, FAINT);
                y += 16.0;
            } else if let Some(t) = w.reset {
                let s = i18n::reset(t, now);
                self.text(&s, 28.0, y, 12.0, 400.0, FAINT);
                y += 16.0;
            }
            if let (Some(n), Some(total), Some(_)) = (w.remaining, w.entitlement, left) {
                self.text(
                    &i18n::count(n, Some(total), p.key == "meshy"),
                    28.0,
                    y,
                    12.0,
                    400.0,
                    FAINT,
                );
                y += 16.0;
            }
        }
        let trend = storage::trend(history, &p.key, now);
        if trend_drawable(&trend) {
            y += 12.0;
            self.text(i18n::t("trend"), 28.0, y, 12.0, 400.0, FAINT);
            y += 16.0;
            self.graph(&trend, y);
            let current = p.narrowest(now).and_then(|w| w.left(now));
            self.right(
                &trend_current_label(current),
                352.0,
                y + 5.0,
                12.0,
                400.0,
                FAINT,
            );
            y += 24.0;
        }
        for warning in &p.warnings {
            y += 8.0;
            y = self.wrap(&i18n::warning(warning), 28.0, y, 324.0, WARN);
        }
        if let Some(age) = p
            .observed
            .map(|t| (now - t).num_seconds().max(0) as f64 / 60.0)
            .or(p.age)
            .filter(|a| {
                *a > 10.0
                    || p.warnings
                        .iter()
                        .any(|w| w.starts_with("Claude rate limited;"))
            })
        {
            y += 8.0;
            self.text(&i18n::age(age), 28.0, y, 12.0, 400.0, FAINT);
            y += 16.0;
        }
        y
    }
    fn content(&mut self, s: &Snapshot, history: &[History], now: Time) -> f32 {
        let mut y = 52.0;
        if s.pools.is_empty() {
            y = self.wrap(i18n::t("empty"), 16.0, y + 8.0, 348.0, TEXT);
            y = self.wrap(i18n::t("supported"), 16.0, y + 12.0, 348.0, MUTE);
            y = self.wrap(i18n::t("custom"), 16.0, y + 12.0, 348.0, FAINT);
            return y + 16.0;
        }
        for p in &s.pools {
            let start = y;
            // Measure through the same layout, then paint its background and contents.
            let old = self.pm.take();
            let end = self.pool(p, history, now, y + 12.0) + 12.0;
            self.pm = old;
            self.rect(16.0, start, 348.0, end - start, 8.0, HAIRLINE);
            self.rect(17.0, start + 1.0, 346.0, end - start - 2.0, 7.0, SURFACE);
            self.pool(p, history, now, y + 12.0);
            y = end + 8.0;
        }
        y += 4.0;
        y = self.wrap(i18n::t("legend"), 16.0, y, 348.0, FAINT);
        y + 16.0
    }
}
/// The 24-hour line is drawn only once known points cover at least two hours;
/// a few minutes of history would render as a stray dash at the right edge.
fn trend_drawable(trend: &[(f64, Option<f64>)]) -> bool {
    let known: Vec<f64> = trend
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(x, _)| *x)
        .collect();
    match (known.first(), known.last()) {
        (Some(first), Some(last)) => known.len() >= 3 && last - first >= 2.0 / 24.0,
        _ => false,
    }
}

// An unknown current value is "?", never "Unlimited".
fn trend_current_label(current: Option<f64>) -> String {
    current.map_or_else(|| "?".into(), i18n::tooltip_percent)
}
fn bar_fraction(left: f64) -> f32 {
    (left / 100.0).clamp(0.0, 1.0) as f32
}
fn marker_fraction(w: &model::Window, now: Time) -> Option<f32> {
    w.left(now)?;
    Some((1.0 - w.elapsed(now)?) as f32)
}
pub struct PanelImage {
    pub image: Pixmap,
    pub max_scroll: f32,
}
#[allow(clippy::too_many_arguments)]
pub fn panel(
    fonts: &mut Fonts,
    s: &Snapshot,
    history: &[History],
    now: Time,
    scale: f32,
    max_height: f32,
    scroll: f32,
    busy: bool,
    hover: bool,
) -> PanelImage {
    let full = Draw {
        fonts,
        pm: None,
        scale,
        offset: 0.0,
    }
    .content(s, history, now);
    let h = full.min(max_height).max(80.0);
    let max_scroll = (full - h).max(0.0);
    let mut image = Pixmap::new((380.0 * scale).round() as u32, (h * scale).ceil() as u32).unwrap();
    image.fill(Color::from_rgba8(CANVAS[0], CANVAS[1], CANVAS[2], 255));
    let mut d = Draw {
        fonts,
        pm: Some(&mut image),
        scale,
        offset: scroll.clamp(0.0, max_scroll),
    };
    d.content(s, history, now);
    d.offset = 0.0;
    if max_scroll > 0.0 {
        let track = (h - 48.0).max(1.0);
        let thumb = (track * h / full).max(12.0).min(track);
        let top = 44.0 + (track - thumb) * scroll.clamp(0.0, max_scroll) / max_scroll;
        d.rect(373.0, 44.0, 1.0, track, 0.0, HAIRLINE);
        d.rect(373.0, top, 1.0, thumb, 0.0, FAINT);
    }
    d.rect(0.0, 0.0, 380.0, 44.0, 0.0, CANVAS);
    d.text("Kotam", 16.0, 16.0, 15.0, 600.0, TEXT);
    let updated = s.measured.map_or_else(
        || {
            if s.pools.iter().any(|p| !p.warnings.is_empty()) {
                i18n::t("no_data").into()
            } else {
                i18n::t("waiting_data").into()
            }
        },
        i18n::updated,
    );
    let button = i18n::t(if busy { "refreshing" } else { "refresh" });
    let bw = d.fonts.width(button, 12.0, 400.0) + 16.0;
    if hover && !busy {
        d.rect(364.0 - bw, 12.0, bw, 24.0, 4.0, RAISED);
    }
    d.right(button, 356.0, 16.0, 12.0, 400.0, MUTE);
    d.right(&updated, 364.0 - bw - 8.0, 16.0, 12.0, 400.0, MUTE);
    // Apply the panel's corner alpha only once after rendering.
    let mut mask = Pixmap::new(image.width(), image.height()).unwrap();
    round(&mut mask, (0.0, 0.0, 380.0, h), 12.0, TEXT, scale);
    for (pixel, m) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.data().as_chunks::<4>().0)
    {
        if m[3] < 255 {
            for c in pixel {
                *c = ((*c as u16 * m[3] as u16) / 255) as u8;
            }
        }
    }
    PanelImage { image, max_scroll }
}
pub fn icon_rgba(pm: &Pixmap) -> Vec<u8> {
    let mut data = pm.data().to_vec();
    for p in data.as_chunks_mut::<4>().0 {
        if p[3] != 0 && p[3] != 255 {
            for i in 0..3 {
                p[i] = ((p[i] as u16 * 255 / p[3] as u16).min(255)) as u8;
            }
        }
    }
    data
}
pub fn icon_sheet(fonts: &mut Fonts, snapshot: &Snapshot, now: Time) -> Pixmap {
    let mut image = Pixmap::new(380, (snapshot.pools.len().max(1) as u32) * 48 + 16).unwrap();
    image.fill(Color::from_rgba8(CANVAS[0], CANVAS[1], CANVAS[2], 255));
    for (index, pool) in snapshot.pools.iter().enumerate() {
        let y = 8 + index as i32 * 48;
        fonts.draw(
            &mut image,
            model::pool_name(&pool.key),
            (16.0, y as f32 + 12.0),
            13.0,
            600.0,
            TEXT,
        );
        for (x, size) in [(224, 16), (268, 24), (316, 32)] {
            let pm = icon(fonts, pool, now, false, size);
            image.draw_pixmap(
                x,
                y + (40 - size as i32) / 2,
                pm.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    image
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remaining_and_equal_pace_marker() {
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let w = model::Window {
            name: "5-hour".into(),
            used: Some(40.0),
            reset: Some(now + chrono::Duration::hours(4)),
            ..Default::default()
        };
        assert_eq!(bar_fraction(w.left(now).unwrap()), 0.6);
        assert_eq!(marker_fraction(&w, now), Some(0.8));
    }
    #[test]
    fn short_history_hides_the_trend_line() {
        let hour = 1.0 / 24.0;
        let short = [
            (1.0 - hour, Some(50.0)),
            (1.0 - hour / 2.0, Some(49.0)),
            (1.0, Some(48.0)),
        ];
        assert!(!trend_drawable(&short));
        let long = [
            (1.0 - 3.0 * hour, Some(60.0)),
            (1.0 - hour, None),
            (1.0 - hour / 2.0, Some(55.0)),
            (1.0, Some(50.0)),
        ];
        assert!(trend_drawable(&long));
        assert!(!trend_drawable(&[(0.0, Some(1.0)), (1.0, Some(2.0))]));
    }

    #[test]
    fn unknown_trend_value_is_a_question_mark() {
        assert_eq!(trend_current_label(None), "?");
        assert_ne!(trend_current_label(None), i18n::t("unlimited"));
        assert!(trend_current_label(Some(40.0)).contains("40"));
    }
    fn pixel(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * pm.width() + x) * 4) as usize;
        pm.data()[i..i + 4].try_into().unwrap()
    }
    #[test]
    fn unlimited_icon_is_a_filled_ring_and_empty_state_is_gray_dots() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let pool = Pool {
            key: "copilot".into(),
            windows: vec![model::Window {
                name: "premium".into(),
                unlimited: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let pm = icon(&mut fonts, &pool, now, false, 32);
        // Top of the ring is in the "ok" color, the center is empty (no text).
        let top = pixel(&pm, 16, 8);
        assert!(
            (0..3).all(|k| top[k].abs_diff(OK[k]) <= 4),
            "ring pixel {top:?}"
        );
        assert_eq!(&pixel(&pm, 16, 17)[..3], &CANVAS[..]);
        let empty = Pool {
            key: "kotam".into(),
            ..Default::default()
        };
        let pm = icon(&mut fonts, &empty, now, false, 32);
        // Only gray: no provider dot and nothing colored.
        assert!(
            pm.data()
                .chunks(4)
                .all(|p| p[3] == 0 || (p[0].abs_diff(p[1]) <= 4 && p[1].abs_diff(p[2]) <= 4))
        );
        assert!(pm.data().chunks(4).any(|p| p[3] == 255 && p[0] >= 40));
    }
    #[test]
    fn credit_balance_icon_labels() {
        assert_eq!(credit_icon_label(439.0), "439");
        assert_eq!(credit_icon_label(1000.0), "1k");
        assert_eq!(credit_icon_label(12000.0), "12k");
        let now = chrono::Utc::now();
        let s = model::parse(
            r#"{"meshy":{"windows":[{"name":"credits used","remaining":439}]}}"#,
            now,
        )
        .unwrap();
        assert_eq!(i18n::tooltip(&s.pools[4], now, false), "Meshy · 439 kredi");
    }
}
