use crate::i18n;
use crate::model::{self, Mode, Pool, Snapshot, Time};
use crate::storage::{self, History};
use ab_glyph::{
    Font, FontVec, GlyphId, Outline, OutlinedGlyph, PxScaleFactor, ScaleFont, VariableFont, point,
};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::theme::{Rgba, Theme};

pub(crate) fn provider(key: &str, theme: Theme) -> Rgba {
    match key {
        "claude" => [217, 119, 87, 255],
        "codex" if theme.light => [26, 26, 26, 255],
        "codex" => [232, 232, 232, 255],
        "antigravity" | "gemini" => [87, 166, 255, 255],
        "copilot" => [143, 163, 184, 255],
        "meshy" => [196, 224, 90, 255],
        _ => theme.unknown,
    }
}
fn mode_color(m: Mode, theme: Theme) -> Rgba {
    match m {
        Mode::Full => theme.accent,
        Mode::Balanced => theme.caution,
        Mode::Eco => theme.critical,
        Mode::Unknown => theme.unknown,
    }
}
pub struct Fonts {
    regular: FontVec,
    bold: Option<FontVec>,
    variable: bool,
    icons: Option<Icons>,
}
struct Icons {
    refresh: Outline,
    settings: Outline,
    units_per_em: f32,
}
impl Icons {
    fn load(font: FontVec) -> Option<Self> {
        let refresh = font.glyph_id('\u{E72C}');
        let settings = font.glyph_id('\u{E713}');
        if refresh == GlyphId(0) || settings == GlyphId(0) {
            return None;
        }
        Some(Self {
            refresh: font.outline(refresh)?,
            settings: font.outline(settings)?,
            units_per_em: font.units_per_em()?,
        })
    }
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
        // Keep only the two glyph outlines, releasing the icon font's file buffer.
        let icons = load("SegoeIcons.ttf")
            .and_then(Icons::load)
            .or_else(|| load("segmdl2.ttf").and_then(Icons::load));
        if let Some(regular) = load("SegUIVar.ttf") {
            Ok(Self {
                regular,
                bold: None,
                variable: true,
                icons,
            })
        } else {
            Ok(Self {
                regular: load("segoeui.ttf")
                    .ok_or_else(|| anyhow::anyhow!("Segoe UI bulunamadı"))?,
                bold: load("segoeuib.ttf"),
                variable: false,
                icons,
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
        rgb: Rgba,
    ) {
        let font = self.font(weight, px);
        draw_text(font, pm, s, pos, px, rgb);
    }
    fn icon(&self, pm: &mut Pixmap, button: Button, center: (f32, f32), px: f32, color: Rgba) {
        if let Some(icons) = &self.icons {
            let outline = match button {
                Button::Refresh => &icons.refresh,
                Button::Settings => &icons.settings,
            };
            let scale = px / icons.units_per_em;
            let bounds = outline.bounds;
            let x = center.0 - (bounds.min.x + bounds.max.x) * scale / 2.0;
            let y = center.1 + (bounds.min.y + bounds.max.y) * scale / 2.0;
            let glyph = OutlinedGlyph::new(
                GlyphId(0).with_scale_and_position(px, point(x, y)),
                outline.clone(),
                PxScaleFactor {
                    horizontal: scale,
                    vertical: scale,
                },
            );
            draw_outline(pm, &glyph, color);
        }
    }
}
fn draw_text(font: &FontVec, pm: &mut Pixmap, s: &str, pos: (f32, f32), px: f32, rgb: Rgba) {
    let scale = font.pt_to_px_scale(px * 0.75).unwrap_or(px.into());
    let scaled = font.as_scaled(scale);
    let mut pen = pos.0;
    let baseline = pos.1 + scaled.ascent() + (px - scaled.height()) / 2.0;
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
            draw_outline(pm, &g, rgb);
        }
        pen += advance;
    }
}
fn draw_outline(pm: &mut Pixmap, glyph: &OutlinedGlyph, color: Rgba) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let bounds = glyph.px_bounds();
    glyph.draw(|x, y, coverage| {
        let x = bounds.min.x as i32 + x as i32;
        let y = bounds.min.y as i32 + y as i32;
        if x >= 0 && y >= 0 && x < w && y < h {
            let i = ((y * w + x) * 4) as usize;
            let d = &mut pm.data_mut()[i..i + 4];
            let a = coverage.clamp(0.0, 1.0) * color[3] as f32 / 255.0;
            for k in 0..3 {
                d[k] = (color[k] as f32 * a + d[k] as f32 * (1.0 - a)).round() as u8;
            }
            d[3] = (255.0 * a + d[3] as f32 * (1.0 - a)).round() as u8;
        }
    });
}
pub(crate) fn paint(rgb: Rgba, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(
        rgb[0],
        rgb[1],
        rgb[2],
        (u16::from(rgb[3]) * u16::from(alpha) / 255) as u8,
    );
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
fn round(pm: &mut Pixmap, rect: (f32, f32, f32, f32), r: f32, rgb: Rgba, scale: f32) {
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
pub fn icon(
    fonts: &mut Fonts,
    p: &Pool,
    now: Time,
    initial: bool,
    size: u32,
    theme: Theme,
) -> Pixmap {
    let mut pm = Pixmap::new(size, size).unwrap();
    let n = size as f32;
    round(&mut pm, (0.0, 0.0, n, n), 2.0, theme.base, 1.0);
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
        theme.unknown
    } else if credit_balance.is_some() {
        theme.text
    } else if unlimited {
        theme.success
    } else {
        theme.status(left)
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
            &paint(provider(&p.key, theme), 255),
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
    theme: Theme,
}
impl Draw<'_> {
    fn text(&mut self, s: &str, x: f32, y: f32, px: f32, weight: f32, color: Rgba) {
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
    fn right(&mut self, s: &str, x: f32, y: f32, px: f32, weight: f32, color: Rgba) {
        let w = self.fonts.width(s, px, weight);
        self.text(s, x - w, y, px, weight, color)
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) {
        if let Some(pm) = &mut self.pm {
            round(pm, (x, y - self.offset, w, h), r, color, self.scale);
        }
    }
    fn wrap(&mut self, s: &str, x: f32, mut y: f32, width: f32, color: Rgba) -> f32 {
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
                    28.0 + 304.0 * (*x as f32).clamp(0.0, 1.0),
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
                &paint(self.theme.secondary, 255),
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
        self.rect(28.0, y + 5.0, 8.0, 8.0, 4.0, provider(&p.key, self.theme));
        let mode = p.mode(now);
        let mode_x = 332.0 - self.fonts.width(mode.label(), 12.0, 400.0);
        let name = model::pool_name(&p.key);
        self.text(name, 44.0, y, 14.0, 600.0, self.theme.text);
        if mode != Mode::Unknown {
            self.text(
                mode.label(),
                mode_x,
                y,
                12.0,
                400.0,
                mode_color(mode, self.theme),
            );
        }
        let plan_x = 44.0 + self.fonts.width(name, 14.0, 600.0) + 8.0;
        if !p.plan.is_empty() {
            if plan_x + self.fonts.width(&p.plan, 12.0, 400.0) <= mode_x - 8.0 {
                self.text(&p.plan, plan_x, y, 12.0, 400.0, self.theme.secondary);
            } else {
                y += 18.0;
                y = self.wrap(&p.plan, 44.0, y, 288.0, self.theme.secondary) - 18.0;
            }
        }
        y += 30.0;
        if p.windows.is_empty() {
            self.text(i18n::t("unknown"), 28.0, y, 12.0, 400.0, self.theme.unknown);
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
                    if left.is_some() {
                        self.theme.secondary
                    } else {
                        self.theme.unknown
                    },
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
                self.text(&w.label(), 28.0, y, 12.0, 400.0, self.theme.secondary);
                self.right(
                    &label,
                    332.0,
                    y,
                    20.0,
                    600.0,
                    if w.unlimited {
                        self.theme.success
                    } else {
                        self.theme.text
                    },
                );
                y += 28.0;
                if let Some(t) = w.reset {
                    self.text(
                        &i18n::reset(t, now),
                        28.0,
                        y,
                        12.0,
                        400.0,
                        self.theme.tertiary,
                    );
                    y += 16.0;
                }
                continue;
            }
            let label = left.map_or_else(|| i18n::t("unknown").into(), i18n::remaining);
            let value_px = if left.is_some() { 20.0 } else { 12.0 };
            let available = 304.0 - self.fonts.width(&label, value_px, 600.0) - 8.0;
            let end = self.wrap(
                &w.label(),
                28.0,
                y + 4.0,
                available.max(32.0),
                self.theme.secondary,
            );
            self.right(
                &label,
                332.0,
                y,
                value_px,
                600.0,
                if left.is_some() {
                    self.theme.text
                } else {
                    self.theme.unknown
                },
            );
            y = (y + 28.0).max(end + 4.0);
            if let Some(pm) = &mut self.pm {
                progress_bar(pm, self.theme, self.scale, y - self.offset, left);
            }
            if let Some(v) = marker_fraction(w, now)
                && let Some(pm) = &mut self.pm
                && let Some(r) = Rect::from_xywh(
                    (28.0 + 303.0 * v) * self.scale,
                    (y - self.offset - 3.0) * self.scale,
                    self.scale,
                    9.0 * self.scale,
                )
            {
                pm.fill_rect(r, &paint(self.theme.text, 179), Transform::identity(), None);
            }
            y += 12.0;
            if left.is_none() {
                self.text(
                    i18n::t("waiting"),
                    28.0,
                    y,
                    12.0,
                    400.0,
                    self.theme.tertiary,
                );
                y += 16.0;
            } else if let Some(t) = w.reset {
                let s = i18n::reset(t, now);
                self.text(&s, 28.0, y, 12.0, 400.0, self.theme.tertiary);
                y += 16.0;
            }
            if let (Some(n), Some(total), Some(_)) = (w.remaining, w.entitlement, left) {
                self.text(
                    &i18n::count(n, Some(total), p.key == "meshy"),
                    28.0,
                    y,
                    12.0,
                    400.0,
                    self.theme.tertiary,
                );
                y += 16.0;
            }
        }
        let trend = storage::trend(history, &p.key, now);
        if trend_drawable(&trend) {
            y += 12.0;
            self.text(i18n::t("trend"), 28.0, y, 12.0, 400.0, self.theme.tertiary);
            let current = p.narrowest(now).and_then(|w| w.left(now));
            self.right(
                &trend_current_label(current),
                332.0,
                y,
                12.0,
                400.0,
                self.theme.tertiary,
            );
            y += 16.0;
            self.graph(&trend, y);
            y += 24.0;
        }
        for warning in &p.warnings {
            y += 8.0;
            y = self.wrap(&i18n::warning(warning), 28.0, y, 304.0, self.theme.caution);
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
            self.text(&i18n::age(age), 28.0, y, 12.0, 400.0, self.theme.tertiary);
            y += 16.0;
        }
        y
    }
    fn content(&mut self, s: &Snapshot, history: &[History], now: Time) -> f32 {
        let mut y = 12.0;
        for note in &s.app_notes {
            y = self.wrap(i18n::t(note), 12.0, y, 336.0, self.theme.caution) + 4.0;
        }
        if s.pools.is_empty() {
            y = self.wrap(i18n::t("empty"), 12.0, y + 8.0, 336.0, self.theme.text);
            y = self.wrap(
                i18n::t("supported"),
                12.0,
                y + 12.0,
                336.0,
                self.theme.secondary,
            );
            y = self.wrap(
                i18n::t("custom"),
                12.0,
                y + 12.0,
                336.0,
                self.theme.tertiary,
            );
            return y + 16.0;
        }
        for p in &s.pools {
            let start = y;
            // Measure through the same layout, then paint its background and contents.
            let old = self.pm.take();
            let end = self.pool(p, history, now, y + 12.0) + 12.0;
            self.pm = old;
            self.rect(12.0, start, 336.0, end - start, 4.0, self.theme.card);
            if let Some(pm) = &mut self.pm
                && let Some(path) = rounded_path(
                    12.5,
                    start + 0.5 - self.offset,
                    335.0,
                    end - start - 1.0,
                    3.5,
                )
            {
                pm.stroke_path(
                    &path,
                    &paint(self.theme.stroke, 255),
                    &Stroke {
                        width: 1.0,
                        ..Default::default()
                    },
                    Transform::from_scale(self.scale, self.scale),
                    None,
                );
            }
            self.pool(p, history, now, y + 12.0);
            y = end + 4.0;
        }
        y += 4.0;
        y = self.wrap(i18n::t("legend"), 12.0, y, 336.0, self.theme.tertiary);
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
fn progress_bar(pm: &mut Pixmap, theme: Theme, scale: f32, y: f32, left: Option<f64>) {
    round(pm, (28.0, y + 1.0, 304.0, 1.0), 0.5, theme.tertiary, scale);
    if let Some(v) = left {
        round(
            pm,
            (28.0, y, 304.0 * bar_fraction(v), 3.0),
            1.5,
            theme.status(left),
            scale,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Refresh,
    Settings,
}
#[derive(Clone, Copy, Default)]
pub struct Footer {
    pub top: f32,
    pub refresh_x: f32,
    pub settings_x: f32,
    pub settings_width: f32,
    pub refresh_width: f32,
}
impl Footer {
    pub fn hit(self, x: f32, y: f32, busy: bool) -> Option<Button> {
        if !(self.top + 8.0..self.top + 40.0).contains(&y) {
            return None;
        }
        if (self.settings_x..self.settings_x + self.settings_width).contains(&x) {
            Some(Button::Settings)
        } else if !busy && (self.refresh_x..self.refresh_x + self.refresh_width).contains(&x) {
            Some(Button::Refresh)
        } else {
            None
        }
    }
}

pub struct PanelImage {
    pub image: Pixmap,
    pub max_scroll: f32,
    pub footer: Footer,
}
#[derive(Clone, Copy)]
pub struct PanelStyle {
    pub theme: Theme,
    pub acrylic: bool,
    pub hover: Option<Button>,
    pub scroll_hover: bool,
}
impl PanelStyle {
    pub fn preview(theme: Theme) -> Self {
        Self {
            theme,
            acrylic: false,
            hover: None,
            scroll_hover: false,
        }
    }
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
    style: PanelStyle,
) -> anyhow::Result<PanelImage> {
    let theme = style.theme;
    let full = Draw {
        fonts,
        pm: None,
        scale,
        offset: 0.0,
        theme,
    }
    .content(s, history, now);
    let h = (full + 48.0).min(max_height).max(80.0);
    let top = h - 48.0;
    let max_scroll = (full - top).max(0.0);
    let mut image = Pixmap::new((360.0 * scale).round() as u32, (h * scale).ceil() as u32)
        .ok_or_else(|| anyhow::anyhow!("Panel görüntüsü oluşturulamadı"))?;
    if !style.acrylic {
        image.fill(Color::from_rgba8(
            theme.base[0],
            theme.base[1],
            theme.base[2],
            theme.base[3],
        ));
    }
    let mut d = Draw {
        fonts,
        pm: Some(&mut image),
        scale,
        offset: scroll.clamp(0.0, max_scroll),
        theme,
    };
    d.content(s, history, now);
    d.offset = 0.0;
    if max_scroll > 0.0 {
        let track = (top - 24.0).max(1.0);
        let thumb = (track * top / full).max(12.0).min(track);
        let y = 12.0 + (track - thumb) * scroll.clamp(0.0, max_scroll) / max_scroll;
        let width = if style.scroll_hover { 6.0 } else { 2.0 };
        d.rect(356.0 - width, y, width, thumb, width / 2.0, theme.tertiary);
    }
    d.rect(0.0, top, 360.0, 48.0, 0.0, theme.footer);
    d.rect(0.0, top, 360.0, 1.0, 0.0, theme.stroke);
    let updated = if busy {
        i18n::t("refreshing").into()
    } else {
        s.measured.map_or_else(
            || {
                if s.pools.iter().any(|p| !p.warnings.is_empty()) {
                    i18n::t("no_data").into()
                } else {
                    i18n::t("waiting_data").into()
                }
            },
            i18n::updated,
        )
    };
    let has_icons = d.fonts.icons.is_some();
    let width = |fonts: &mut Fonts, label: &str| {
        if has_icons {
            32.0
        } else {
            (fonts.width(label, 12.0, 400.0) + 16.0).max(32.0)
        }
    };
    let settings_width = width(d.fonts, i18n::t("settings_short"));
    let refresh_width = width(d.fonts, i18n::t("refresh"));
    let settings_x = 348.0 - settings_width;
    let refresh_x = settings_x - 4.0 - refresh_width;
    let footer = Footer {
        top,
        refresh_x,
        settings_x,
        refresh_width,
        settings_width,
    };
    d.text(&updated, 12.0, top + 18.0, 12.0, 400.0, theme.secondary);
    for (button, x, width, label) in [
        (
            Button::Refresh,
            refresh_x,
            refresh_width,
            i18n::t("refresh"),
        ),
        (
            Button::Settings,
            settings_x,
            settings_width,
            i18n::t("settings_short"),
        ),
    ] {
        let disabled = busy && button == Button::Refresh;
        if style.hover == Some(button) && !disabled {
            d.rect(x, top + 8.0, width, 32.0, 4.0, theme.hover);
        }
        let color = if disabled { theme.unknown } else { theme.text };
        if has_icons {
            if let Some(pm) = &mut d.pm {
                d.fonts.icon(
                    pm,
                    button,
                    ((x + width / 2.0) * scale, (top + 24.0) * scale),
                    16.0 * scale,
                    color,
                );
            }
        } else {
            let text_width = d.fonts.width(label, 12.0, 400.0);
            d.text(
                label,
                x + (width - text_width) / 2.0,
                top + 18.0,
                12.0,
                400.0,
                color,
            );
        }
    }
    Ok(PanelImage {
        image,
        max_scroll,
        footer,
    })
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
pub fn icon_sheet(fonts: &mut Fonts, snapshot: &Snapshot, now: Time, theme: Theme) -> Pixmap {
    let mut image = Pixmap::new(380, (snapshot.pools.len().max(1) as u32) * 48 + 16).unwrap();
    image.fill(Color::from_rgba8(
        theme.base[0],
        theme.base[1],
        theme.base[2],
        255,
    ));
    for (index, pool) in snapshot.pools.iter().enumerate() {
        let y = 8 + index as i32 * 48;
        fonts.draw(
            &mut image,
            model::pool_name(&pool.key),
            (16.0, y as f32 + 12.0),
            13.0,
            600.0,
            theme.text,
        );
        for (x, size) in [(224, 16), (268, 24), (316, 32)] {
            let pm = icon(fonts, pool, now, false, size, theme);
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
    fn app_notes_are_added_to_and_removed_from_the_panel() {
        let Ok(mut fonts) = Fonts::load() else {
            return;
        };
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let mut s = model::empty(Some(now));
        let mut height = |s: &Snapshot| {
            Draw {
                fonts: &mut fonts,
                pm: None,
                scale: 1.0,
                offset: 0.0,
                theme: Theme::new(false, &[]),
            }
            .content(s, &[], now)
        };
        let plain = height(&s);
        s.app_notes = vec!["widget_fallback"];
        let with = height(&s);
        assert!(with > plain);
        s.app_notes.clear();
        assert_eq!(height(&s), plain);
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
        let theme = Theme::new(false, &[]);
        let pm = icon(&mut fonts, &pool, now, false, 32, theme);
        // Top of the ring is in the "ok" color, the center is empty (no text).
        let top = pixel(&pm, 16, 8);
        assert!(
            (0..3).all(|k| top[k].abs_diff(theme.success[k]) <= 4),
            "ring pixel {top:?}"
        );
        assert_eq!(&pixel(&pm, 16, 17)[..3], &theme.base[..3]);
        let empty = Pool {
            key: "kotam".into(),
            ..Default::default()
        };
        let pm = icon(&mut fonts, &empty, now, false, 32, theme);
        // Only gray: no provider dot and nothing colored.
        assert!(
            pm.data()
                .chunks(4)
                .all(|p| p[3] == 0 || (p[0].abs_diff(p[1]) <= 4 && p[1].abs_diff(p[2]) <= 4))
        );
        assert!(pm.data().chunks(4).any(|p| p[3] == 255 && p[0] >= 40));
    }
    #[test]
    fn progress_ratio_and_unknown_fill() {
        let theme = Theme::new(false, &[]);
        let mut known = Pixmap::new(360, 12).unwrap();
        progress_bar(&mut known, theme, 1.0, 4.0, Some(50.0));
        assert_eq!(pixel(&known, 100, 5), theme.accent);
        assert_eq!(pixel(&known, 200, 4), [0; 4]);
        let mut unknown = Pixmap::new(360, 12).unwrap();
        progress_bar(&mut unknown, theme, 1.0, 4.0, None);
        assert_eq!(pixel(&unknown, 100, 4), [0; 4]);
        assert_eq!(pixel(&unknown, 100, 5), [139; 4]);
        assert_eq!(pixel(&unknown, 100, 6), [0; 4]);
    }
    #[test]
    fn panel_backdrop_and_footer_hit_regions() {
        let mut fonts = Fonts::load().unwrap();
        let now = chrono::Utc::now();
        let snapshot = Snapshot::default();
        for light in [false, true] {
            let theme = Theme::new(light, &[]);
            let style = PanelStyle::preview(theme);
            let solid = panel(
                &mut fonts,
                &snapshot,
                &[],
                now,
                1.0,
                500.0,
                0.0,
                false,
                style,
            )
            .expect("solid panel image");
            assert_eq!(solid.image.width(), 360);
            assert_eq!(pixel(&solid.image, 1, 1), theme.base);
            let acrylic = panel(
                &mut fonts,
                &snapshot,
                &[],
                now,
                1.0,
                500.0,
                0.0,
                false,
                PanelStyle {
                    acrylic: true,
                    ..style
                },
            )
            .expect("acrylic panel image");
            assert_eq!(pixel(&acrylic.image, 1, 1), [0; 4]);
            let f = acrylic.footer;
            assert_eq!(pixel(&acrylic.image, 2, f.top as u32 + 5), theme.footer);
            assert_eq!(
                f.hit(f.refresh_x + 1.0, f.top + 10.0, false),
                Some(Button::Refresh)
            );
            assert_eq!(f.hit(f.refresh_x + 1.0, f.top + 10.0, true), None);
            assert_eq!(
                f.hit(f.settings_x + 1.0, f.top + 10.0, true),
                Some(Button::Settings)
            );
        }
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
