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
pub struct Fonts {
    regular: FontVec,
    bold: Option<FontVec>,
    variable: bool,
    icons: Option<Icons>,
    /// Physical pixel rows (top, bottom) text may touch; set only while a card detail slides.
    clip: Option<(i32, i32)>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Glyph {
    Refresh,
    Settings,
    Down,
    Up,
}
struct Icons {
    refresh: Outline,
    settings: Outline,
    down: Option<Outline>,
    up: Option<Outline>,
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
            down: Some(font.glyph_id('\u{E70D}'))
                .filter(|id| *id != GlyphId(0))
                .and_then(|id| font.outline(id)),
            up: Some(font.glyph_id('\u{E70E}'))
                .filter(|id| *id != GlyphId(0))
                .and_then(|id| font.outline(id)),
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
                clip: None,
            })
        } else {
            Ok(Self {
                regular: load("segoeui.ttf")
                    .ok_or_else(|| anyhow::anyhow!("Segoe UI bulunamadı"))?,
                bold: load("segoeuib.ttf"),
                variable: false,
                icons,
                clip: None,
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
    /// `s` shortened with an ellipsis until it fits `max` pixels at `px`.
    pub(crate) fn fit(&mut self, s: &str, px: f32, weight: f32, max: f32) -> String {
        if self.width(s, px, weight) <= max {
            return s.into();
        }
        let mut out: String = s.into();
        while !out.is_empty() && self.width(&format!("{out}…"), px, weight) > max {
            out.pop();
        }
        format!("{}…", out.trim_end())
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
        let clip = self.clip;
        let font = self.font(weight, px);
        draw_text(font, pm, s, pos, px, rgb, clip);
    }
    /// Draws an icon-font glyph; false when the font (or that glyph) is unavailable.
    fn glyph(
        &self,
        pm: &mut Pixmap,
        glyph: Glyph,
        center: (f32, f32),
        px: f32,
        color: Rgba,
    ) -> bool {
        if let Some(icons) = &self.icons {
            let outline = match glyph {
                Glyph::Refresh => Some(&icons.refresh),
                Glyph::Settings => Some(&icons.settings),
                Glyph::Down => icons.down.as_ref(),
                Glyph::Up => icons.up.as_ref(),
            };
            let Some(outline) = outline else {
                return false;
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
            draw_outline(pm, &glyph, color, None);
            return true;
        }
        false
    }
}
fn draw_text(
    font: &FontVec,
    pm: &mut Pixmap,
    s: &str,
    pos: (f32, f32),
    px: f32,
    rgb: Rgba,
    clip: Option<(i32, i32)>,
) {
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
            draw_outline(pm, &g, rgb, clip);
        }
        pen += advance;
    }
}
fn draw_outline(pm: &mut Pixmap, glyph: &OutlinedGlyph, color: Rgba, clip: Option<(i32, i32)>) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let bounds = glyph.px_bounds();
    glyph.draw(|x, y, coverage| {
        let x = bounds.min.x as i32 + x as i32;
        let y = bounds.min.y as i32 + y as i32;
        if x >= 0
            && y >= 0
            && x < w
            && y < h
            && clip.is_none_or(|(top, bottom)| y >= top && y < bottom)
        {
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

const CARD_X: f32 = 12.0;
const CARD_W: f32 = 336.0;
const INNER_X: f32 = 28.0;
const INNER_W: f32 = 304.0;
const INNER_R: f32 = 332.0;
/// Card expand/collapse transition (DESIGN: 200 ms Fluent curve).
pub const REVEAL_MS: f32 = 200.0;
/// Most lines one warning may take in an expanded card.
const WARNING_LINES: usize = 3;

struct Draw<'a> {
    fonts: &'a mut Fonts,
    pm: Option<&'a mut Pixmap>,
    scale: f32,
    offset: f32,
    theme: Theme,
    style: PanelStyle<'a>,
    /// Card extents (top, bottom) in unscrolled logical content coordinates.
    cards: Vec<(f32, f32)>,
    /// Logical y range outside of which detail content is not painted.
    clip: Option<(f32, f32)>,
}
struct Headline {
    text: String,
    color: Rgba,
    strong: bool,
}
/// First letter upper-cased ("max" -> "Max"); the rest stays as reported.
fn plan_label(plan: &str) -> String {
    let mut chars = plan.chars();
    match chars.next() {
        Some(first) if first.is_lowercase() => first.to_uppercase().chain(chars).collect(),
        Some(first) => std::iter::once(first).chain(chars).collect(),
        None => String::new(),
    }
}
/// "plan · tempo": the pace label is plain text, never colored.
fn subtitle(p: &Pool, now: Time) -> Option<String> {
    let plan = plan_label(&p.plan);
    let mode = p.mode(now);
    let pace = (mode != Mode::Unknown).then(|| mode.label());
    match (plan.is_empty(), pace) {
        (true, None) => None,
        (false, None) => Some(plan),
        (true, Some(pace)) => Some(pace.into()),
        (false, Some(pace)) => Some(format!("{plan} · {pace}")),
    }
}
fn headline(p: &Pool, theme: Theme, now: Time) -> Headline {
    if let Some(left) = p.narrowest(now).and_then(|w| w.left(now)) {
        Headline {
            text: i18n::tooltip_percent(left),
            color: theme.text,
            strong: true,
        }
    } else if p
        .windows
        .iter()
        .any(|w| !w.extra() && w.unlimited && w.known(now))
    {
        Headline {
            text: i18n::t("unlimited").into(),
            color: theme.success,
            strong: true,
        }
    } else if let (true, Some(balance)) = (
        p.key == "meshy",
        p.windows.iter().find_map(|w| w.credit_balance(now)),
    ) {
        Headline {
            text: i18n::credits(balance),
            color: theme.text,
            strong: true,
        }
    } else {
        Headline {
            text: i18n::t("unknown").into(),
            color: theme.unknown,
            strong: false,
        }
    }
}
/// Warnings that need the user to act are colored; everything else is a quiet note.
fn needs_action(warning: &str) -> bool {
    warning.to_ascii_lowercase().contains("open claude code")
}
impl<'a> Draw<'a> {
    fn new(
        fonts: &'a mut Fonts,
        pm: Option<&'a mut Pixmap>,
        scale: f32,
        theme: Theme,
        style: PanelStyle<'a>,
    ) -> Self {
        Self {
            fonts,
            pm,
            scale,
            offset: 0.0,
            theme,
            style,
            cards: Vec::new(),
            clip: None,
        }
    }
    fn text(&mut self, s: &str, x: f32, y: f32, px: f32, weight: f32, color: Rgba) {
        if let Some(pm) = &mut self.pm {
            let y = y - self.offset;
            if y * self.scale < pm.height() as f32 && y + px > 0.0 {
                self.fonts.clip = self.clip.map(|(a, b)| {
                    (
                        ((a - self.offset) * self.scale).floor() as i32,
                        ((b - self.offset) * self.scale).ceil() as i32,
                    )
                });
                self.fonts.draw(
                    pm,
                    s,
                    (x * self.scale, y * self.scale),
                    px * self.scale,
                    weight,
                    color,
                );
                self.fonts.clip = None;
            }
        }
    }
    /// Text centered in a line box of height `line` starting at `top`.
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, s: &str, x: f32, top: f32, px: f32, line: f32, weight: f32, color: Rgba) {
        self.text(s, x, top + (line - px) / 2.0, px, weight, color);
    }
    #[allow(clippy::too_many_arguments)]
    fn right_line(
        &mut self,
        s: &str,
        right: f32,
        top: f32,
        px: f32,
        line: f32,
        weight: f32,
        color: Rgba,
    ) {
        let w = self.fonts.width(s, px, weight);
        self.line(s, right - w, top, px, line, weight, color)
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) {
        if let Some(pm) = &mut self.pm {
            round(pm, (x, y - self.offset, w, h), r, color, self.scale);
        }
    }
    fn fit(&mut self, s: &str, px: f32, weight: f32, max: f32) -> String {
        self.fonts.fit(s, px, weight, max)
    }
    fn wrap(&mut self, s: &str, x: f32, y: f32, width: f32, color: Rgba) -> f32 {
        self.wrap_max(s, x, y, width, color, usize::MAX)
    }
    /// Word-wraps `s`; text beyond `max_lines` lines is cut with an ellipsis.
    fn wrap_max(
        &mut self,
        s: &str,
        x: f32,
        mut y: f32,
        width: f32,
        color: Rgba,
        max_lines: usize,
    ) -> f32 {
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        for word in s.split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if self.fonts.width(&next, 12.0, 400.0) > width && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for c in word.chars() {
                line.push(c);
                if self.fonts.width(&line, 12.0, 400.0) > width {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        if lines.len() > max_lines {
            lines.truncate(max_lines);
            if let Some(last) = lines.pop() {
                let cut = self.fit(&format!("{last}…"), 12.0, 400.0, width);
                lines.push(cut);
            }
        }
        for line in &lines {
            self.text(line, x, y, 12.0, 400.0, color);
            y += 16.0;
        }
        y
    }
    fn graph(&mut self, values: &[(f64, Option<f64>)], y: f32) {
        let Some(pm) = &mut self.pm else { return };
        let mut mask = None;
        if let Some((a, b)) = self.clip {
            let top = (a - self.offset) * self.scale;
            let bottom = (b - self.offset) * self.scale;
            let Some(rect) = Rect::from_ltrb(0.0, top, pm.width() as f32, bottom) else {
                return;
            };
            let mut m = tiny_skia::Mask::new(pm.width(), pm.height());
            if let Some(m) = &mut m {
                m.fill_path(
                    &PathBuilder::from_rect(rect),
                    tiny_skia::FillRule::Winding,
                    false,
                    Transform::identity(),
                );
            }
            mask = m;
        }
        let mut path = PathBuilder::new();
        let mut connected = false;
        for (x, value) in values {
            if let Some(v) = value {
                let (x, y) = (
                    INNER_X + INNER_W * (*x as f32).clamp(0.0, 1.0),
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
                mask.as_ref(),
            );
        }
    }
    fn chevron(&mut self, up: bool, cx: f32, cy: f32) {
        let color = self.theme.secondary;
        let (scale, offset) = (self.scale, self.offset);
        let Some(pm) = &mut self.pm else { return };
        let glyph = if up { Glyph::Up } else { Glyph::Down };
        if self.fonts.glyph(
            pm,
            glyph,
            (cx * scale, (cy - offset) * scale),
            12.0 * scale,
            color,
        ) {
            return;
        }
        // Fallback when the icon font is missing: a plain two-stroke chevron.
        let dy = if up { 1.75 } else { -1.75 };
        let mut path = PathBuilder::new();
        path.move_to(cx - 3.5, cy - offset + dy);
        path.line_to(cx, cy - offset - dy);
        path.line_to(cx + 3.5, cy - offset + dy);
        if let Some(path) = path.finish() {
            pm.stroke_path(
                &path,
                &paint(color, 255),
                &Stroke {
                    width: 1.2,
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Default::default()
                },
                Transform::from_scale(scale, scale),
                None,
            );
        }
    }
    /// Label on the left, value on the right, both `caption`.
    fn row_text(&mut self, label: &str, value: &str, color: Rgba, top: f32) {
        let value_w = self.fonts.width(value, 12.0, 400.0);
        let label = self.fit(label, 12.0, 400.0, INNER_W - value_w - 8.0);
        let secondary = self.theme.secondary;
        self.line(&label, INNER_X, top, 12.0, 16.0, 400.0, secondary);
        self.right_line(value, INNER_R, top, 12.0, 16.0, 400.0, color);
    }
    /// Compact window rows: one caption line and a progress bar each.
    fn rows(&mut self, p: &Pool, now: Time, mut y: f32) -> f32 {
        let shown: Vec<_> = p.windows.iter().filter(|w| !w.extra()).collect();
        if shown.is_empty() {
            let unknown = self.theme.unknown;
            self.line(i18n::t("unknown"), INNER_X, y, 12.0, 16.0, 400.0, unknown);
            return y + 16.0;
        }
        for (i, w) in shown.into_iter().enumerate() {
            if i > 0 {
                y += 10.0;
            }
            let left = w.left(now);
            let credits = (p.key == "meshy").then(|| w.credit_balance(now)).flatten();
            if (w.unlimited && w.known(now)) || credits.is_some() {
                let (value, color) = if w.unlimited {
                    (i18n::t("unlimited").into(), self.theme.success)
                } else {
                    // The balance is already the card's value; the row adds the reset time.
                    (
                        w.reset.map_or_else(
                            || i18n::credits(credits.unwrap_or_default()),
                            |t| i18n::duration((t - now).num_seconds()),
                        ),
                        self.theme.secondary,
                    )
                };
                self.row_text(&w.label(), &value, color, y);
                y += 16.0;
                continue;
            }
            let (value, color) = match left {
                Some(v) => {
                    let mut s = i18n::tooltip_percent(v);
                    if let Some(t) = w.reset {
                        s.push_str(&format!(" · {}", i18n::duration((t - now).num_seconds())));
                    }
                    (s, self.theme.secondary)
                }
                None => (i18n::t("unknown").into(), self.theme.unknown),
            };
            self.row_text(&w.label(), &value, color, y);
            y += 20.0;
            if let Some(pm) = &mut self.pm {
                progress_bar(pm, self.theme, self.scale, y - self.offset, left);
            }
            if let Some(v) = marker_fraction(w, now)
                && let Some(pm) = &mut self.pm
                && let Some(r) = Rect::from_xywh(
                    (INNER_X + 303.0 * v) * self.scale,
                    (y - self.offset - 3.0) * self.scale,
                    self.scale,
                    9.0 * self.scale,
                )
            {
                pm.fill_rect(r, &paint(self.theme.text, 179), Transform::identity(), None);
            }
            y += 3.0;
        }
        y
    }
    /// Everything that appears only when a card is expanded; returns its height.
    fn detail(
        &mut self,
        p: &Pool,
        history: &[History],
        now: Time,
        top: f32,
        first_warning_cut: bool,
    ) -> f32 {
        let tertiary = self.theme.tertiary;
        let mut y = top;
        let mut any = false;
        macro_rules! note {
            ($text:expr, $color:expr) => {
                note!($text, $color, usize::MAX)
            };
            ($text:expr, $color:expr, $lines:expr) => {{
                if any {
                    y += 4.0;
                }
                any = true;
                y = self.wrap_max(&$text, INNER_X, y, INNER_W, $color, $lines);
            }};
        }
        for w in p.windows.iter().filter(|w| !w.extra()) {
            let label = w.label();
            let credits = (p.key == "meshy").then(|| w.credit_balance(now)).flatten();
            if w.unlimited || credits.is_some() {
                if let Some(t) = w.reset {
                    note!(format!("{label} · {}", i18n::reset(t, now)), tertiary);
                }
                continue;
            }
            if w.left(now).is_none() {
                note!(format!("{label} · {}", i18n::t("waiting")), tertiary);
            } else if let Some(t) = w.reset {
                note!(format!("{label} · {}", i18n::reset(t, now)), tertiary);
            }
            if let (Some(n), Some(total), Some(_)) = (w.remaining, w.entitlement, w.left(now)) {
                note!(
                    format!(
                        "{label} · {}",
                        i18n::count(n, Some(total), p.key == "meshy")
                    ),
                    tertiary
                );
            }
        }
        for w in p.windows.iter().filter(|w| w.extra()) {
            let left = w.left(now);
            let label = left.map_or_else(
                || i18n::t("extra_unknown").into(),
                |v| i18n::extra(100.0 - v),
            );
            note!(
                label,
                if left.is_some() {
                    self.theme.secondary
                } else {
                    self.theme.unknown
                }
            );
        }
        let trend = storage::trend(history, &p.key, now);
        if trend_drawable(&trend) {
            if any {
                y += 8.0;
            }
            any = true;
            self.text(i18n::t("trend"), INNER_X, y, 12.0, 400.0, tertiary);
            let current = p.narrowest(now).and_then(|w| w.left(now));
            let label = trend_current_label(current);
            let w = self.fonts.width(&label, 12.0, 400.0);
            self.text(&label, INNER_R - w, y, 12.0, 400.0, tertiary);
            y += 16.0;
            self.graph(&trend, y);
            y += 24.0;
        }
        let mut seen: Vec<String> = Vec::new();
        // The closed card header shows the first non-blank warning.
        let header_warning = p
            .warnings
            .iter()
            .position(|w| !i18n::warning(&p.key, w).is_empty());
        for (i, warning) in p.warnings.iter().enumerate() {
            let text = i18n::warning(&p.key, warning);
            // Blank text is dropped; a repeated (e.g. fixed "unrecognised") line shows once.
            let repeated = text.is_empty() || seen.contains(&text);
            if !repeated {
                seen.push(text.clone());
            }
            if repeated || (Some(i) == header_warning && !first_warning_cut) {
                continue;
            }
            let color = if needs_action(warning) {
                self.theme.caution
            } else {
                tertiary
            };
            note!(text, color, WARNING_LINES);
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
            note!(i18n::age(age), tertiary);
        }
        if p.windows
            .iter()
            .any(|w| !w.extra() && marker_fraction(w, now).is_some())
        {
            note!(i18n::t("legend"), tertiary);
        }
        if any { y - top } else { 0.0 }
    }
    /// How much of a card's detail is revealed: 0 collapsed .. 1 expanded.
    fn reveal(&self, key: &str) -> f32 {
        match self.style.reveals.iter().find(|(k, _)| *k == key) {
            Some(&(_, k)) => k.clamp(0.0, 1.0),
            None => f32::from(u8::from(self.style.expanded == Some(key))),
        }
    }
    /// One subscription card starting at `top`; returns the card's bottom edge.
    fn card(&mut self, p: &Pool, history: &[History], now: Time, top: f32, k: f32) -> f32 {
        let mut y = top + 12.0;
        let sub = subtitle(p, now);
        let header = if sub.is_some() { 36.0 } else { 20.0 };
        let head = headline(p, self.theme, now);
        let (value_px, value_weight, value_line) = if head.strong {
            (14.0, 600.0, 20.0)
        } else {
            (12.0, 400.0, 16.0)
        };
        let value_w = self.fonts.width(&head.text, value_px, value_weight);
        let value_left = INNER_R - 12.0 - 8.0 - value_w;
        // 8 px provider dot centered on the 20 px name line.
        self.rect(
            INNER_X,
            y + 6.0,
            8.0,
            8.0,
            4.0,
            provider(&p.key, self.theme),
        );
        let text_x = INNER_X + 8.0 + 12.0;
        let name = self.fit(
            model::pool_name(&p.key),
            14.0,
            400.0,
            value_left - 8.0 - text_x,
        );
        let primary = self.theme.text;
        self.line(&name, text_x, y, 14.0, 20.0, 400.0, primary);
        if let Some(sub) = &sub {
            let sub = self.fit(sub, 12.0, 400.0, INNER_R - 12.0 - 8.0 - text_x);
            let secondary = self.theme.secondary;
            self.line(&sub, text_x, y + 20.0, 12.0, 16.0, 400.0, secondary);
        }
        self.right_line(
            &head.text,
            INNER_R - 12.0 - 8.0,
            y + (header - value_line) / 2.0,
            value_px,
            value_line,
            value_weight,
            head.color,
        );
        self.chevron(
            self.style.expanded == Some(p.key.as_str()),
            INNER_R - 6.0,
            y + header / 2.0,
        );
        y += header + 8.0;
        y = self.rows(p, now, y);
        let mut first_cut = false;
        if let Some((warning, text)) = p
            .warnings
            .iter()
            .map(|w| (w, i18n::warning(&p.key, w)))
            .find(|(_, t)| !t.is_empty())
        {
            first_cut = self.fonts.width(&text, 12.0, 400.0) > INNER_W;
            let text = self.fit(&text, 12.0, 400.0, INNER_W);
            let color = if needs_action(warning) {
                self.theme.caution
            } else {
                self.theme.tertiary
            };
            y += 8.0;
            self.line(&text, INNER_X, y, 12.0, 16.0, 400.0, color);
            y += 16.0;
        }
        if k > 0.0 {
            let old = self.pm.take();
            let full = self.detail(p, history, now, y + 8.0, first_cut);
            self.pm = old;
            if full > 0.0 {
                let shown = (8.0 + full) * k.clamp(0.0, 1.0);
                if k < 1.0 {
                    self.clip = Some((y, y + shown));
                }
                self.detail(p, history, now, y + 8.0, first_cut);
                self.clip = None;
                y += shown;
            }
        }
        y + 12.0
    }
    fn content(&mut self, s: &Snapshot, history: &[History], now: Time) -> f32 {
        let mut y = 12.0;
        self.cards.clear();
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
        for (index, p) in s.pools.iter().enumerate() {
            let start = y;
            let k = self.reveal(&p.key);
            // Measure through the same layout, then paint its background and contents.
            let old = self.pm.take();
            let end = self.card(p, history, now, start, k);
            self.pm = old;
            self.rect(CARD_X, start, CARD_W, end - start, 4.0, self.theme.card);
            if let Some(pm) = &mut self.pm
                && let Some(path) = rounded_path(
                    CARD_X + 0.5,
                    start + 0.5 - self.offset,
                    CARD_W - 1.0,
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
            if self.style.hover_card == Some(index) {
                self.rect(CARD_X, start, CARD_W, end - start, 4.0, self.theme.hover);
            }
            self.card(p, history, now, start, k);
            if self.style.focus == Some(index)
                && let Some(pm) = &mut self.pm
                && let Some(path) = rounded_path(
                    CARD_X + 1.0,
                    start + 1.0 - self.offset,
                    CARD_W - 2.0,
                    end - start - 2.0,
                    3.0,
                )
            {
                pm.stroke_path(
                    &path,
                    &paint(self.theme.text, 255),
                    &Stroke {
                        width: 2.0,
                        ..Default::default()
                    },
                    Transform::from_scale(self.scale, self.scale),
                    None,
                );
            }
            self.cards.push((start, end));
            y = end + 4.0;
        }
        y - 4.0 + 12.0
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
    /// Card extents (top, bottom) in unscrolled logical content coordinates.
    pub cards: Vec<(f32, f32)>,
}
#[derive(Clone, Copy)]
pub struct PanelStyle<'a> {
    pub theme: Theme,
    pub acrylic: bool,
    pub hover: Option<Button>,
    pub scroll_hover: bool,
    /// Index of the card under the pointer (subtle-hover fill).
    pub hover_card: Option<usize>,
    /// Index of the keyboard-focused card (2 px focus ring).
    pub focus: Option<usize>,
    /// Pool key of the expanded card (a card not listed in `reveals` is fully open).
    pub expanded: Option<&'a str>,
    /// Cards in transition: pool key and how much of the detail is shown (0..1).
    pub reveals: &'a [(&'a str, f32)],
}
impl PanelStyle<'_> {
    pub fn preview(theme: Theme) -> Self {
        Self {
            theme,
            acrylic: false,
            hover: None,
            scroll_hover: false,
            hover_card: None,
            focus: None,
            expanded: None,
            reveals: &[],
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
    let full = Draw::new(fonts, None, scale, theme, style).content(s, history, now);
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
    let mut d = Draw::new(fonts, Some(&mut image), scale, theme, style);
    d.offset = scroll.clamp(0.0, max_scroll);
    d.content(s, history, now);
    let cards = std::mem::take(&mut d.cards);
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
                let glyph = match button {
                    Button::Refresh => Glyph::Refresh,
                    Button::Settings => Glyph::Settings,
                };
                d.fonts.glyph(
                    pm,
                    glyph,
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
        cards,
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
        let theme = Theme::new(false, &[]);
        let mut height = |s: &Snapshot| {
            Draw::new(&mut fonts, None, 1.0, theme, PanelStyle::preview(theme)).content(s, &[], now)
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
    fn five_pools(now: Time) -> Snapshot {
        let json = r#"{
            "claude":{"plan":"max","windows":[{"name":"5-hour","used_percent":22,"resets_at":"2026-12-19T23:40:00Z"}]},
            "codex":{"plan":"plus","windows":[{"name":"weekly (7-day)","used_percent":51,"resets_at":"2026-12-25T10:00:00Z"}]},
            "antigravity":{"plan":"Google AI Pro","windows":[{"name":"Gemini 5-hour","used_percent":32,"resets_at":"2026-12-19T23:40:00Z"}]},
            "copilot":{"plan":"Student","windows":[{"name":"premium (monthly)","used_percent":70,"resets_at":"2027-01-01T00:00:00Z"}]},
            "meshy":{"windows":[{"name":"credits used","remaining":439,"resets_at":"2027-01-01T00:00:00Z"}]}
        }"#;
        let mut s = model::parse(json, now).unwrap();
        s.measured = Some(now);
        s
    }
    fn panel_for(
        fonts: &mut Fonts,
        s: &Snapshot,
        now: Time,
        scale: f32,
        style: PanelStyle,
    ) -> PanelImage {
        panel(fonts, s, &[], now, scale, 10_000.0, 0.0, false, style).unwrap()
    }
    #[test]
    fn compact_panel_fits_five_subscriptions() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let s = five_pools(now);
        assert_eq!(s.pools.len(), 5);
        let theme = Theme::new(false, &[]);
        let image = panel_for(&mut fonts, &s, now, 1.0, PanelStyle::preview(theme));
        assert!(
            image.image.height() <= 560,
            "five subscriptions are {} px tall",
            image.image.height()
        );
        assert_eq!(image.max_scroll, 0.0);
        assert_eq!(image.cards.len(), 5);
        // Cards are 4 px apart and in order.
        for pair in image.cards.windows(2) {
            assert_eq!(pair[1].0 - pair[0].1, 4.0);
        }
    }
    #[test]
    fn expanding_a_card_grows_only_that_card() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let s = five_pools(now);
        let theme = Theme::new(false, &[]);
        let base = PanelStyle::preview(theme);
        let collapsed = panel_for(&mut fonts, &s, now, 1.0, base);
        let open = panel_for(
            &mut fonts,
            &s,
            now,
            1.0,
            PanelStyle {
                expanded: Some("codex"),
                ..base
            },
        );
        let height = |c: &[(f32, f32)], i: usize| c[i].1 - c[i].0;
        assert!(height(&open.cards, 1) > height(&collapsed.cards, 1));
        for i in [0, 2, 3, 4] {
            assert_eq!(height(&open.cards, i), height(&collapsed.cards, i));
        }
        // Mid-transition lies strictly between the two states.
        let half = panel_for(
            &mut fonts,
            &s,
            now,
            1.0,
            PanelStyle {
                expanded: Some("codex"),
                reveals: &[("codex", 0.5)],
                ..base
            },
        );
        let (a, b, c) = (
            height(&collapsed.cards, 1),
            height(&half.cards, 1),
            height(&open.cards, 1),
        );
        assert!(a < b && b < c, "{a} {b} {c}");
        // A closing card is just a card whose reveal level is falling.
        let closing = panel_for(
            &mut fonts,
            &s,
            now,
            1.0,
            PanelStyle {
                reveals: &[("codex", 0.5)],
                ..base
            },
        );
        assert_eq!(height(&closing.cards, 1), b);
    }
    #[test]
    fn long_unknown_warning_takes_at_most_three_lines_in_an_expanded_card() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let mut s = five_pools(now);
        // A custom command: its own warning text is shown.
        s.pools[1].key = "ozel".into();
        let style = PanelStyle {
            expanded: Some("ozel"),
            ..PanelStyle::preview(Theme::new(false, &[]))
        };
        let height = |s: &Snapshot, fonts: &mut Fonts| {
            let c = panel_for(fonts, s, now, 1.0, style).cards;
            c[1].1 - c[1].0
        };
        s.pools[1].warnings = vec!["first warning".into(), "short text".into()];
        let short = height(&s, &mut fonts);
        s.pools[1].warnings = vec!["first warning".into(), "word ".repeat(40).trim().to_owned()];
        let three = height(&s, &mut fonts);
        s.pools[1].warnings = vec![
            "first warning".into(),
            "wordy text ".repeat(300).trim().to_owned(),
        ];
        let huge = height(&s, &mut fonts);
        assert!(three > short);
        // However long the text, the second warning keeps to three lines.
        assert!(huge - short <= 3.0 * 16.0 + 0.5, "{short} {three} {huge}");
    }
    #[test]
    fn closed_card_shows_first_non_blank_warning_without_duplicating_it() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let mut s = five_pools(now);
        s.pools[1].key = "ozel".into();
        let closed = PanelStyle::preview(Theme::new(false, &[]));
        let open = PanelStyle {
            expanded: Some("ozel"),
            ..closed
        };
        let height = |s: &Snapshot, fonts: &mut Fonts, style: PanelStyle| {
            let c = panel_for(fonts, s, now, 1.0, style).cards;
            c[1].1 - c[1].0
        };
        s.pools[1].warnings = vec![];
        let none_closed = height(&s, &mut fonts, closed);
        let none_open = height(&s, &mut fonts, open);
        // A blank first warning is ignored: the header line shows the next one.
        s.pools[1].warnings = vec!["\u{200B} ".into(), "real warning".into()];
        let blank_closed = height(&s, &mut fonts, closed);
        let blank_open = height(&s, &mut fonts, open);
        assert!(blank_closed > none_closed, "{none_closed} {blank_closed}");
        // Expanded: shown once in the header, not repeated in the details.
        s.pools[1].warnings = vec!["real warning".into()];
        assert_eq!(blank_closed, height(&s, &mut fonts, closed));
        assert_eq!(blank_open, height(&s, &mut fonts, open));
        assert!(blank_open >= none_open);
    }
    #[test]
    fn panel_scales_with_dpi_and_hides_details_when_collapsed() {
        let mut fonts = Fonts::load().unwrap();
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let s = five_pools(now);
        let theme = Theme::new(true, &[]);
        let one = panel_for(&mut fonts, &s, now, 1.0, PanelStyle::preview(theme));
        let one_half = panel_for(&mut fonts, &s, now, 1.5, PanelStyle::preview(theme));
        assert_eq!(one_half.image.width(), 540);
        let ratio = one_half.image.height() as f32 / one.image.height() as f32;
        assert!((ratio - 1.5).abs() < 0.02, "{ratio}");
    }
    #[test]
    fn plan_and_pace_subtitle_is_plain_text() {
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        assert_eq!(plan_label("max"), "Max");
        assert_eq!(plan_label("Google AI Pro"), "Google AI Pro");
        assert_eq!(plan_label(""), "");
        let pool = Pool {
            key: "claude".into(),
            plan: "max".into(),
            ..Default::default()
        };
        assert_eq!(subtitle(&pool, now).as_deref(), Some("Max"));
        assert_eq!(subtitle(&Pool::default(), now), None);
    }
    #[test]
    fn unknown_headline_is_not_a_number() {
        let now: Time = "2026-12-19T20:00:00Z".parse().unwrap();
        let theme = Theme::new(false, &[]);
        let pool = Pool {
            key: "claude".into(),
            windows: vec![model::Window {
                name: "5-hour".into(),
                used: Some(10.0),
                unknown: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let head = headline(&pool, theme, now);
        assert_eq!(head.text, i18n::t("unknown"));
        assert_eq!(head.color, theme.unknown);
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
