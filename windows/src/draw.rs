//! CPU rasterisation for editor controls, level meters and static artwork.
//! Capture textures never enter this module. No render loop or GPU context.
mod masks;
mod meters;
mod panels;
use crate::studio::{Appearance, ACCENTS};
use ab_glyph::{point, Font, FontArc, ScaleFont};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn r(self) -> f32 {
        self.x + self.w
    }
    pub fn b(self) -> f32 {
        self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn inset(self, d: f32) -> Rect {
        rect(self.x + d, self.y + d, self.w - d * 2., self.h - d * 2.)
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.r() && y >= self.y && y < self.b()
    }
    pub fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        rect(
            x,
            y,
            self.r().max(other.r()) - x,
            self.b().max(other.b()) - y,
        )
    }
    pub fn fit(self, aspect: f32) -> Rect {
        let w = self.w.min(self.h * aspect);
        let h = w / aspect;
        rect(self.cx() - w * 0.5, self.cy() - h * 0.5, w, h)
    }
}
pub type Ink = u32;
fn colour(rgb: Ink) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}
pub const WHITE: Ink = 0xeeeef3;
pub const MUTED: Ink = 0xb6bbc5;
pub const DIM: Ink = 0x858995;
// Non-RGB tokens keep theme colours distinct from literal artwork and swatches.
pub const ACCENT: Ink = 0x01000000;
pub const SELECTED: Ink = 0x01000001;
pub const BASE: Ink = 0x191b20;
pub const CARD: Ink = 0x151619;
pub const RAIL: Ink = 0x111215;
pub const DIALOG: Ink = 0x1e2026;
pub const BORDER: Ink = 0x303236;
pub const LIGHT: Ink = 0x2d2f35;
pub const RED: Ink = 0xf0475a;
pub const MINT: Ink = 0x70e2c2;

pub fn mix(a: Ink, b: Ink, percent: u32) -> Ink {
    let channel = |shift: u32| {
        (((a >> shift & 255) * (100 - percent) + (b >> shift & 255) * percent + 50) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

// System typefaces are only read on request, once per process.
fn system_fonts() -> Option<&'static [ab_glyph::FontArc; 2]> {
    static FONTS: std::sync::OnceLock<Option<[ab_glyph::FontArc; 2]>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
            let load =
                |name| ab_glyph::FontArc::try_from_vec(std::fs::read(dir.join(name)).ok()?).ok();
            Some([load("segoeui.ttf")?, load("seguisb.ttf")?])
        })
        .as_ref()
}

pub struct Canvas {
    masks: masks::Masks,
    meters: [meters::Strip; 2 + crate::sound::routing::MAX_APPS],
    pub pixels: Pixmap,
    pub scale: f32,
    pub(crate) chat_type: bool,
    pub style: Appearance,
    pub backdrop: crate::studio::Backdrop,
}

// Keep wrapping and rasterisation in agreement for mixed-script messages.
fn glyphs<'a>(
    font: &'static FontArc,
    text: &'a str,
    size: f32,
    chat: bool,
) -> impl Iterator<Item = (ab_glyph::PxScaleFont<&'static FontArc>, ab_glyph::GlyphId)> + 'a {
    let scaled = move |face: &'static FontArc| {
        face.as_scaled(size * face.height_unscaled() / face.units_per_em().unwrap())
    };
    let primary = scaled(font);
    text.chars().filter_map(move |ch| {
        if chat && matches!(ch, '\u{fe0f}' | '\u{200d}') {
            return None;
        }
        let id = font.glyph_id(ch);
        if chat && id.0 == 0 {
            if let Some(face) = crate::audience::chat::fallback_font(ch) {
                return Some((scaled(face), face.glyph_id(ch)));
            }
        }
        Some((primary, id))
    })
}

impl Canvas {
    pub fn new(w: u32, h: u32, scale: f32) -> Self {
        Self {
            masks: Default::default(),
            meters: Default::default(),
            pixels: Pixmap::new(w, h).unwrap(),
            scale,
            style: Appearance::default(),
            backdrop: Default::default(),
            chat_type: false,
        }
    }
    pub fn bounds(&self) -> Rect {
        rect(
            0.,
            0.,
            self.pixels.width() as f32 / self.scale,
            self.pixels.height() as f32 / self.scale,
        )
    }
    pub fn bounds_px(&self, r: Rect) -> [u32; 4] {
        let w = self.pixels.width();
        let h = self.pixels.height();
        let px = |v: f32| (v * self.scale).round() as u32;
        [
            px(r.x).min(w),
            px(r.y).min(h),
            px(r.r()).min(w),
            px(r.b()).min(h),
        ]
    }
    /// Punch out only the editor stage. Its overlay pixels can be uploaded
    /// above the GPU preview with alpha intact, including selection handles.
    pub fn erase(&mut self, r: Rect) {
        self.erase_px(self.bounds_px(r));
    }

    pub fn erase_px(&mut self, [x, y, right, bottom]: [u32; 4]) {
        let right = right.min(self.pixels.width());
        if right <= x || bottom <= y {
            return;
        }
        let stride = self.pixels.width() as usize * 4;
        for row in self
            .pixels
            .data_mut()
            .chunks_exact_mut(stride)
            .take(bottom as usize)
            .skip(y as usize)
        {
            row[x as usize * 4..right as usize * 4].fill(0);
        }
    }
    pub fn ink(&self, c: Ink) -> Ink {
        let accent = ACCENTS[self.style.accent];
        match c {
            ACCENT => accent,
            SELECTED => mix(0x1c1e22, accent, 10),
            RAIL | CARD | BASE => mix(c, 0, self.style.darkness as u32),
            _ => c,
        }
    }
    pub fn opacity(&self, c: Ink) -> u8 {
        // Change only editor surfaces. Controls, type and GPU video never
        // inherit an HWND-wide alpha. Replace backgrounds to avoid stacking.
        if self.backdrop == crate::studio::Backdrop::Opaque || !matches!(c, BASE | RAIL | CARD) {
            return 255;
        }
        ((255 * (100 - self.style.transparency.min(100) as u32) + 50) / 100) as u8
    }
    pub fn clear(&mut self, c: Ink) {
        for strip in &mut self.meters {
            strip.background.clear();
        }
        let mut bg = colour(self.ink(c));
        bg.set_alpha(self.opacity(c) as f32 / 255.);
        self.pixels.fill(bg);
    }
    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }
    pub fn fill(&mut self, r: Rect, c: Ink) {
        self.tint(r, c, 255);
    }

    // Large panels and dialog dimmers often cover whole pixel rows. Keep
    // fractional edges, negative coordinates and hairlines on the original
    // rasterizer, which has its own rounding rules for those cases.
    fn aligned(&mut self, edges: [f32; 4], ink: Color, replace: bool) -> bool {
        let edges = edges.map(|v| v * self.scale);
        if edges[0] >= edges[2]
            || edges[1] >= edges[3]
            || !edges.iter().all(|v| *v >= 0. && v.fract() == 0.)
        {
            return false;
        }
        let [left, top, right, bottom] = edges.map(|v| v as usize);
        let width = self.pixels.width() as usize;
        let right = right.min(width);
        let bottom = bottom.min(self.pixels.height() as usize);
        if left >= right || top >= bottom {
            return true;
        }
        let src = ink.premultiply().to_color_u8();
        if replace || src.alpha() == 255 {
            for row in self.pixels.pixels_mut()[top * width..bottom * width].chunks_exact_mut(width)
            {
                row[left..right].fill(src);
            }
        } else {
            // Match tiny-skia's low-precision source-over rounding for
            // all four premultiplied components, including transparent video.
            let rgba = [src.red(), src.green(), src.blue(), src.alpha()];
            let inv = 255 - u16::from(src.alpha());
            // Work in groups of four pixels so the channel arithmetic
            // can be vectorized. The last row fragment uses the same rule.
            let blend = |channels: &mut [u8]| {
                for (i, dst) in channels.iter_mut().enumerate() {
                    *dst = rgba[i % 4] + ((u16::from(*dst) * inv + 255) >> 8) as u8;
                }
            };
            let stride = width * 4;
            for row in
                self.pixels.data_mut()[top * stride..bottom * stride].chunks_exact_mut(stride)
            {
                let (groups, tail) = row[left * 4..right * 4].as_chunks_mut::<16>();
                for pixels in groups {
                    blend(pixels);
                }
                blend(tail);
            }
        }
        true
    }

    pub fn tint(&mut self, r: Rect, c: Ink, a: u8) {
        if let Some(area) =
            tiny_skia::Rect::from_ltrb(r.x.round(), r.y.round(), r.r().round(), r.b().round())
        {
            let mut paint = Paint::default();
            let mut ink = colour(self.ink(c));
            ink.set_alpha(a as f32 / 255.);
            if self.aligned(
                [area.left(), area.top(), area.right(), area.bottom()],
                ink,
                false,
            ) {
                return;
            }
            paint.set_color(ink);
            paint.anti_alias = false;
            self.pixels.fill_rect(area, &paint, self.transform(), None);
        }
    }
    pub(crate) fn shape(&self, r: Rect, radius: f32) -> Option<tiny_skia::Path> {
        if r.w <= 0. || r.h <= 0. {
            return None;
        }
        let d = if self.style.rounded_controls {
            radius.min(r.w / 2.).min(r.h / 2.)
        } else {
            0.
        };
        let k = d * 0.35;
        let (x, y, w, h) = (r.x, r.y, r.r(), r.b());
        let mut p = PathBuilder::new();
        p.move_to(x + d, y);
        p.line_to(w - d, y);
        p.cubic_to(w - k, y, w, y + k, w, y + d);
        p.line_to(w, h - d);
        p.cubic_to(w, h - k, w - k, h, w - d, h);
        p.line_to(x + d, h);
        p.cubic_to(x + k, h, x, h - k, x, h - d);
        p.line_to(x, y + d);
        p.cubic_to(x, y + k, x + k, y, x + d, y);
        p.close();
        p.finish()
    }
    pub fn round(&mut self, r: Rect, c: Ink, radius: f32) {
        self.round_alpha(r, c, radius, 255, false);
    }
    pub fn round_alpha(&mut self, r: Rect, c: Ink, radius: f32, alpha: u8, replace: bool) {
        let mut ink = colour(self.ink(c));
        ink.set_alpha(alpha as f32 / 255.);
        if (radius == 0. || !self.style.rounded_controls)
            && self.aligned([r.x, r.y, r.r(), r.b()], ink, replace)
        {
            return;
        }
        let Some(p) = self.shape(r, radius) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(ink);
        if replace {
            paint.blend_mode = tiny_skia::BlendMode::Source;
        }
        self.pixels
            .fill_path(&p, &paint, FillRule::Winding, self.transform(), None);
    }
    pub fn border(&mut self, r: Rect, bg: Ink, stroke: Ink) {
        let radius = if matches!(bg, DIALOG | CARD | RAIL) {
            0.
        } else {
            5.
        };
        self.round_alpha(r, bg, radius, self.opacity(bg), bg == CARD);
        if stroke == BORDER
            && (radius == 0. || !self.style.rounded_controls)
            && panels::border(&mut self.pixels, [r.x, r.y, r.r(), r.b()], self.scale)
        {
            return;
        }
        let Some(p) = self.shape(r.inset(0.5), (radius - 0.5).max(0.)) else {
            return;
        };
        let mut paint = Paint::default();
        if stroke == BORDER {
            paint.set_color_rgba8(255, 255, 255, 20);
        } else {
            paint.set_color(colour(self.ink(stroke)));
        }
        let stroke = Stroke {
            width: 1.,
            ..Stroke::default()
        };
        self.pixels
            .stroke_path(&p, &paint, &stroke, self.transform(), None);
    }
    fn path(&mut self, p: PathBuilder, c: Ink, width: f32) {
        let Some(p) = p.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(colour(self.ink(c)));
        if width > 0. {
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixels
                .stroke_path(&p, &paint, &stroke, self.transform(), None);
        } else {
            self.pixels
                .fill_path(&p, &paint, FillRule::Winding, self.transform(), None);
        }
    }
    pub fn line(&mut self, points: &[(f32, f32)], width: f32, c: Ink) {
        let mut p = PathBuilder::new();
        p.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            p.line_to(x, y);
        }
        self.path(p, c, width);
    }
    pub fn dot(&mut self, x: f32, y: f32, radius: f32, c: Ink) {
        let mut p = PathBuilder::new();
        p.push_circle(x, y, radius);
        self.path(p, c, 0.);
    }
    pub fn image(&mut self, image: &Pixmap, r: Rect) {
        self.image_region(image, r, r);
    }
    pub fn image_region(&mut self, image: &Pixmap, full: Rect, visible: Rect) {
        self.oriented_image(
            image,
            full,
            visible,
            crate::transform::Orientation::IDENTITY,
        );
    }
    pub fn oriented_image(
        &mut self,
        image: &Pixmap,
        full: Rect,
        visible: Rect,
        orientation: crate::transform::Orientation,
    ) {
        use tiny_skia::{FilterQuality, Pattern, SpreadMode};
        let Some(area) = tiny_skia::Rect::from_xywh(visible.x, visible.y, visible.w, visible.h)
        else {
            return;
        };
        // Map the complete image once, sampling only the visible rectangle.
        let [a, b, c, d, x, y] =
            orientation.matrix(image.width() as f32, image.height() as f32, full);
        let transform = Transform::from_row(a, b, c, d, x, y);
        let paint = Paint {
            shader: Pattern::new(
                image.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.,
                transform,
            ),
            anti_alias: false,
            ..Default::default()
        };
        self.pixels.fill_rect(area, &paint, self.transform(), None);
    }
    fn font(&self, bold: bool) -> &'static FontArc {
        if self.style.font == 2 {
            if let Some(fonts) = system_fonts() {
                return &fonts[bold as usize];
            }
        }
        let weight = (bold || self.style.font == 1) as usize;
        if self.chat_type {
            static CHAT: std::sync::OnceLock<[FontArc; 2]> = std::sync::OnceLock::new();
            return &CHAT.get_or_init(|| {
                [
                    FontArc::try_from_slice(include_bytes!("../assets/Poppins-Regular.ttf"))
                        .unwrap(),
                    FontArc::try_from_slice(include_bytes!("../assets/Poppins-SemiBold.ttf"))
                        .unwrap(),
                ]
            })[weight];
        }
        // Tiny overlay and effect canvases often contain no text. Parse the
        // embedded faces once, on first use, and share them across threads.
        static FONTS: std::sync::LazyLock<[FontArc; 2]> = std::sync::LazyLock::new(|| {
            [
                FontArc::try_from_slice(include_bytes!("../assets/Inter450.ttf")).unwrap(),
                FontArc::try_from_slice(include_bytes!("../assets/Inter630.ttf")).unwrap(),
            ]
        });
        &FONTS[weight]
    }
    pub fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        glyphs(self.font(bold), text, size, self.chat_type)
            .map(|(f, id)| f.h_advance(id))
            .sum()
    }
    /// Baseline alignment around a common visual centre, independent of glyph descenders.
    pub fn text(&mut self, x: f32, y: f32, text: &str, size: f32, bold: bool, c: Ink) {
        let c = self.ink(c);
        self.text_in((x, y), text, size, bold, |_, _| c, self.bounds());
    }
    pub fn layer_text(&mut self, full: Rect, visible: Rect, text: &str, c: Ink) {
        let size = full.h * 0.75;
        let x = full.cx() - self.measure(text, size, true) / 2.;
        let c = self.ink(c);
        self.text_in((x, full.cy()), text, size, true, |_, _| c, visible);
    }
    fn text_in(
        &mut self,
        (x, y): (f32, f32),
        text: &str,
        size: f32,
        bold: bool,
        ink: impl Fn(f32, f32) -> Ink,
        clip: Rect,
    ) {
        let font = self.font(bold);
        let mut pos = point(
            (x * self.scale).round(),
            ((y + size * 0.36) * self.scale).round(),
        );
        let w = self.pixels.width() as i32;
        let [left, top, right, bottom] = self.bounds_px(clip).map(|p| p as i32);
        let dst = self.pixels.data_mut();
        let origin = (pos.x, y * self.scale);
        let em = size * self.scale;
        for (f, id) in glyphs(font, text, em, self.chat_type) {
            let glyph = id.with_scale_and_position(f.scale(), pos);
            pos.x += f.h_advance(id);
            let mut blend = |x: i32, y: i32, a: u32| {
                let index = ((y * w + x) * 4) as usize;
                let pixel = &mut dst[index..index + 4];
                let c = ink((x as f32 - origin.0) / em, (y as f32 - origin.1) / em);
                let rgb = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                if a == 255 {
                    pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                    return;
                }
                for k in 0..3 {
                    pixel[k] =
                        ((pixel[k] as u32 * (255 - a) + rgb[k] as u32 * a + 127) / 255) as u8;
                }
                pixel[3] = (a + (pixel[3] as u32 * (255 - a) + 127) / 255) as u8;
            };
            if let Some(mask) = self.masks.get(f.font, &glyph) {
                mask.paint(&glyph, [left, top, right, bottom], blend);
            } else if let Some(outline) = f.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                if (bounds.max.x as i32) <= left
                    || (bounds.max.y as i32) <= top
                    || bounds.min.x as i32 >= right
                    || bounds.min.y as i32 >= bottom
                {
                    continue;
                }
                outline.draw(|gx, gy, coverage| {
                    let x = gx as i32 + bounds.min.x as i32;
                    let y = gy as i32 + bounds.min.y as i32;
                    if x >= left && y >= top && x < right && y < bottom {
                        let a = (coverage * 255. + 0.5).clamp(0., 255.) as u32;
                        if a != 0 {
                            blend(x, y, a);
                        }
                    }
                });
            }
        }
    }
    pub fn fit_text(&mut self, r: Rect, t: &str, size: f32, bold: bool, c: Ink) {
        let c = self.ink(c);
        self.fit_painted_text(r, t, size, bold, |_, _| c);
    }
    pub(crate) fn fit_painted_text(
        &mut self,
        r: Rect,
        t: &str,
        size: f32,
        bold: bool,
        ink: impl Fn(f32, f32) -> Ink,
    ) {
        if self.measure(t, size, bold) <= r.w {
            self.text_in((r.x, r.cy()), t, size, bold, ink, self.bounds());
            return;
        }
        let mut clipped = String::new();
        let mut width = self.measure("…", size, bold);
        for ch in t.chars() {
            width += self.measure(ch.encode_utf8(&mut [0; 4]), size, bold);
            if width > r.w {
                break;
            }
            clipped.push(ch);
        }
        clipped.push('…');
        self.text_in((r.x, r.cy()), &clipped, size, bold, ink, self.bounds());
    }
    pub fn centre(&mut self, r: Rect, t: &str, size: f32, bold: bool, c: Ink) {
        let width = self.measure(t, size, bold);
        if width > r.w {
            self.fit_text(r, t, size, bold, c);
        } else {
            self.text(r.cx() - width / 2., r.cy(), t, size, bold, c);
        }
    }
    pub fn right(&mut self, x: f32, y: f32, t: &str, size: f32, bold: bool, c: Ink) {
        self.text(x - self.measure(t, size, bold), y, t, size, bold, c);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    PopOut,
    Dock,
    Cut,
    Fade,
    Move,
    Gamepad,
    Camera,
    Chat,
    Twitch,
    YouTube,
    Crown,
    Sword,
    Wrench,
    Star,
    Heart,
    Logo,
    Plus,
    Close,
    Display,
    Window,
    CaptureCard,
    Browser,
    Mobile,
    Layers,
    Photo,
    Text,
    Eye,
    Hidden,
    Lock,
    Unlock,
    Mic,
    Muted,
    Speaker,
    Silent,
    Record,
    Stream,
    Replay,
    Settings,
    More,
    Up,
    Down,
    Copy,
    Edit,
    Trash,
    Folder,
    Check,
    Back,
    Clock,
    Chart,
    Stop,
    Sliders,
    Save,
    Grid,
}
impl Canvas {
    pub fn icon(&mut self, icon: Icon, cx: f32, cy: f32, size: f32, c: Ink) {
        use Icon::*;
        let s = size / 24.;
        let x = cx - 12. * s;
        let y = cy - 12. * s;
        let mut p = PathBuilder::new();
        macro_rules! l {($x:expr,$y:expr $(,$u:expr,$v:expr)+) => {{
            p.move_to(x+s*$x as f32,y+s*$y as f32);
            $(p.line_to(x+s*$u as f32,y+s*$v as f32);)+
        }};}
        let mut stroke = 1.85 * s;
        match icon {
            PopOut => {
                l!(10, 4, 4, 4, 4, 20, 20, 20, 20, 14);
                l!(11, 13, 20, 4);
                l!(13, 4, 20, 4, 20, 11);
            }
            Dock => {
                l!(3, 4, 21, 4, 21, 20, 3, 20, 3, 4);
                l!(3, 14, 21, 14);
                l!(11, 14, 11, 20);
            }
            Cut => {
                l!(3, 7, 9, 7, 9, 17, 3, 17, 3, 7);
                l!(15, 7, 21, 7, 21, 17, 15, 17, 15, 7);
            }
            Fade => {
                p.push_circle(x + s * 9., cy, s * 6.);
                p.push_circle(x + s * 15., cy, s * 6.);
            }
            Move => {
                l!(3, 12, 21, 12);
                l!(7, 8, 3, 12, 7, 16);
                l!(17, 8, 21, 12, 17, 16);
            }
            Logo => {
                stroke = 2.65 * s;
                l!(8, 2, 4, 2, 2, 4, 2, 8);
                l!(16, 2, 20, 2, 22, 4, 22, 8);
                l!(8, 22, 4, 22, 2, 20, 2, 16);
                l!(16, 22, 20, 22, 22, 20, 22, 16);
                self.dot(cx, cy, s * 5.2, c);
            }
            Gamepad => {
                l!(5, 5, 19, 5, 21, 8, 23, 18, 20, 20, 15, 15, 9, 15, 4, 20, 1, 18, 3, 8, 5, 5);
                l!(5, 10, 10, 10);
                l!(7.5, 7.5, 7.5, 12.5);
                self.dot(x + s * 15., y + s * 11., s * 1.1, c);
                self.dot(x + s * 18., y + s * 9., s * 1.1, c);
            }
            Camera => {
                l!(2, 5, 15, 5, 15, 19, 2, 19, 2, 5);
                l!(15, 10, 22, 6, 22, 18, 15, 14);
            }
            Heart => {
                p.move_to(cx, y + 21. * s);
                p.cubic_to(
                    x + 10. * s,
                    y + 19. * s,
                    x + 2. * s,
                    y + 13. * s,
                    x + 2. * s,
                    y + 8. * s,
                );
                p.cubic_to(
                    x + 2. * s,
                    y + 2. * s,
                    x + 9. * s,
                    y + 1. * s,
                    cx,
                    y + 6. * s,
                );
                p.cubic_to(
                    x + 15. * s,
                    y + 1. * s,
                    x + 22. * s,
                    y + 2. * s,
                    x + 22. * s,
                    y + 8. * s,
                );
                p.cubic_to(
                    x + 22. * s,
                    y + 13. * s,
                    x + 14. * s,
                    y + 19. * s,
                    cx,
                    y + 21. * s,
                );
                p.close();
                self.path(p, c, 0.);
                return;
            }
            Chat => {
                l!(2, 3, 22, 3, 22, 17, 9, 17, 3, 22, 3, 17, 2, 17, 2, 3);
            }
            Twitch => {
                l!(5, 1, 23, 1, 23, 14, 17, 20, 12, 20, 8, 24, 8, 20, 2, 20, 2, 6);
                self.path(p, c, 0.);
                p = PathBuilder::new();
                l!(6, 4, 20, 4, 20, 13, 16, 17, 12, 17, 9, 20, 9, 17, 6, 17);
                self.path(
                    p,
                    if matches!(c, MUTED | WHITE) {
                        CARD
                    } else {
                        0xffffff
                    },
                    0.,
                );
                p = PathBuilder::new();
                l!(12, 7, 12, 12);
                l!(16, 7, 16, 12);
                stroke = 2.2 * s;
            }
            YouTube => {
                p.move_to(cx, y + 4. * s);
                for sign in [1., -1.] {
                    let (dx, dy) = (sign * 12. * s, sign * 8. * s);
                    p.cubic_to(cx + dx, cy - dy, cx + dx, cy - dy, cx + dx, cy);
                    p.cubic_to(cx + dx, cy + dy, cx + dx, cy + dy, cx, cy + dy);
                }
                self.path(p, c, 0.);
                p = PathBuilder::new();
                l!(10, 8, 17, 12, 10, 16);
                self.path(
                    p,
                    if matches!(c, MUTED | WHITE) {
                        CARD
                    } else {
                        0xffffff
                    },
                    0.,
                );
                return;
            }
            Crown => {
                l!(2, 6, 8, 11, 12, 4, 16, 11, 22, 6, 19, 19, 5, 19);
                stroke = 0.;
            }
            Sword => {
                l!(7, 13, 17, 3, 22, 2, 21, 7, 11, 17);
                self.path(p, c, 0.);
                p = PathBuilder::new();
                l!(4, 12, 12, 20);
                l!(8, 16, 3, 21);
                stroke = 2.8 * s;
            }
            Wrench => {
                l!(1.6, 4.7, 5.7, 8.8, 8.8, 5.7, 4.7, 1.6);
                p.cubic_to(
                    x + 10.3 * s,
                    y - s,
                    x + 16. * s,
                    y + 4.5 * s,
                    x + 13.5 * s,
                    y + 10. * s,
                );
                p.line_to(x + 22.3 * s, y + 18.8 * s);
                p.quad_to(x + 23. * s, y + 19.5 * s, x + 22.3 * s, y + 20.2 * s);
                p.line_to(x + 20.2 * s, y + 22.3 * s);
                p.quad_to(x + 19.5 * s, y + 23. * s, x + 18.8 * s, y + 22.3 * s);
                p.line_to(x + 10. * s, y + 13.5 * s);
                p.cubic_to(
                    x + 4.5 * s,
                    y + 16. * s,
                    x - s,
                    y + 10.3 * s,
                    x + 1.6 * s,
                    y + 4.7 * s,
                );
                stroke = 0.;
            }
            Star => {
                l!(12, 1, 15, 8, 23, 9, 17, 15, 19, 23, 12, 19, 5, 23, 7, 15, 1, 9, 9, 8);
                stroke = 0.;
            }
            Plus => {
                l!(5, 12, 19, 12);
                l!(12, 5, 12, 19);
            }
            Close => {
                l!(6, 6, 18, 18);
                l!(6, 18, 18, 6);
            }
            Display => {
                l!(4, 4, 20, 4, 22, 6, 22, 15, 20, 17, 4, 17, 2, 15, 2, 6, 4, 4);
                l!(8, 21, 16, 21);
                l!(12, 17, 12, 21);
            }
            Window => {
                l!(2, 4, 22, 4, 22, 20, 2, 20, 2, 4);
                l!(2, 9, 22, 9);
                l!(17, 6.5, 19, 6.5);
            }
            CaptureCard => {
                l!(2, 5, 22, 5, 22, 17, 2, 17, 2, 5);
                l!(6, 17, 6, 20, 15, 20, 15, 17);
                l!(6, 11, 12, 11);
                l!(9, 8, 12, 11, 9, 14);
                self.dot(x + s * 18., cy - s, s * 1.4, c);
            }
            Browser => {
                p.push_circle(cx, cy, 10. * s);
                p.push_oval(
                    tiny_skia::Rect::from_xywh(cx - 4.5 * s, cy - 10. * s, 9. * s, 20. * s)
                        .unwrap(),
                );
                l!(2, 12, 22, 12);
            }
            Mobile => {
                l!(6, 4, 8, 2, 16, 2, 18, 4, 18, 20, 16, 22, 8, 22, 6, 20, 6, 4);
                l!(11, 18, 13, 18);
            }
            Layers => {
                l!(2, 8, 12, 3, 22, 8, 12, 13, 2, 8);
                l!(2, 12, 12, 17, 22, 12);
                l!(2, 16, 12, 21, 22, 16);
            }
            Photo => {
                l!(3, 3, 21, 3, 21, 21, 3, 21, 3, 3);
                l!(3, 17, 8, 12, 13, 17, 17, 13, 21, 17);
                self.dot(x + s * 15., y + s * 8., s * 1.7, c);
            }
            Text => {
                l!(4, 7, 4, 4, 20, 4, 20, 7);
                l!(12, 4, 12, 20);
                l!(9, 20, 15, 20);
                stroke = 2.2 * s;
            }
            Eye | Hidden => {
                p.move_to(x + s * 1.5, cy);
                p.cubic_to(
                    x + s * 7.,
                    y + s * 2.,
                    x + s * 17.,
                    y + s * 2.,
                    x + s * 22.5,
                    cy,
                );
                p.cubic_to(
                    x + s * 17.,
                    y + s * 22.,
                    x + s * 7.,
                    y + s * 22.,
                    x + s * 1.5,
                    cy,
                );
                p.push_circle(cx, cy, s * 3.);
                if icon == Hidden {
                    l!(3, 2, 21, 22);
                }
            }
            Lock | Unlock => {
                l!(5, 11, 19, 11, 19, 21, 5, 21, 5, 11);
                p.move_to(x + 8. * s, cy - s);
                p.line_to(x + 8. * s, y + s * 7.);
                p.cubic_to(
                    x + 8. * s,
                    y + s * 1.5,
                    x + 16. * s,
                    y + s * 1.5,
                    x + 16. * s,
                    y + 7. * s,
                );
                if icon == Lock {
                    p.line_to(x + 16. * s, cy - s);
                }
            }
            Mic | Muted => {
                self.fill(rect(cx - 3.7 * s, y + 1.6 * s, 7.4 * s, 13. * s), c);
                self.fill(
                    rect(cx - 1.9 * s, y + 3.4 * s, 3.8 * s, 9.4 * s),
                    if icon == Mic { CARD } else { LIGHT },
                );
                p.move_to(cx - 7. * s, cy - s);
                p.cubic_to(
                    cx - 7. * s,
                    cy + 8. * s,
                    cx + 7. * s,
                    cy + 8. * s,
                    cx + 7. * s,
                    cy - s,
                );
                l!(12, 18, 12, 22);
                l!(9, 22, 15, 22);
                if icon == Muted {
                    l!(2, 3, 22, 21);
                }
            }
            Speaker | Silent => {
                l!(2, 9, 6, 9, 11, 5, 11, 19, 6, 15, 2, 15, 2, 9);
                if icon == Silent {
                    l!(16, 10, 21, 15);
                    l!(21, 10, 16, 15);
                } else {
                    for d in [4., 7.] {
                        p.move_to(x + (11. + d) * s, cy - d * s);
                        p.cubic_to(
                            x + (11. + 1.6 * d) * s,
                            cy - 0.64 * d * s,
                            x + (11. + 1.6 * d) * s,
                            cy + 0.64 * d * s,
                            x + (11. + d) * s,
                            cy + d * s,
                        );
                    }
                }
            }
            Record => {
                p.push_circle(cx, cy, 9.5 * s);
                self.dot(cx, cy, 4.7 * s, c);
            }
            Stream => {
                self.dot(cx, cy, 2.4 * s, c);
                for sign in [-1., 1.] {
                    for d in [5., 9.] {
                        p.move_to(cx + sign * s * d * 0.73, cy - d * s);
                        p.cubic_to(
                            cx + sign * s * d * 1.4,
                            cy - 0.5 * d * s,
                            cx + sign * s * d * 1.4,
                            cy + 0.5 * d * s,
                            cx + sign * s * d * 0.73,
                            cy + d * s,
                        );
                    }
                }
            }
            Replay => {
                l!(2, 4, 2, 10, 8, 10);
                p.move_to(x + 2. * s, y + 10. * s);
                p.cubic_to(
                    x + 5. * s,
                    y - 1. * s,
                    x + 21. * s,
                    y + 1. * s,
                    x + 21. * s,
                    cy,
                );
                p.cubic_to(
                    x + 21. * s,
                    y + 22. * s,
                    x + 8. * s,
                    y + 24. * s,
                    x + 4. * s,
                    y + 16. * s,
                );
                l!(12, 8, 12, 12, 15, 14);
            }
            Settings => {
                p.push_circle(cx, cy, s * 3.2);
                for i in 0..=32 {
                    let a = (i as f32 + 0.5) * std::f32::consts::TAU / 32.;
                    let d = if i % 4 == 0 || i % 4 == 3 {
                        10.5 * s
                    } else {
                        8.2 * s
                    };
                    let (px, py) = (cx + d * a.cos(), cy + d * a.sin());
                    if i == 0 {
                        p.move_to(px, py);
                    } else {
                        p.line_to(px, py);
                    }
                }
            }
            More => {
                for i in [-1., 0., 1.] {
                    self.dot(cx + i * s * 6., cy, 1.8 * s, c);
                }
            }
            Up => l!(6, 15, 12, 9, 18, 15),
            Down => l!(6, 9, 12, 15, 18, 9),
            Copy => {
                l!(8, 8, 21, 8, 21, 21, 8, 21, 8, 8);
                l!(4, 16, 3, 16, 3, 3, 16, 3, 16, 4);
            }
            Edit => {
                l!(3, 21, 4, 16, 17, 3, 21, 7, 8, 20, 3, 21);
                l!(14, 6, 18, 10);
            }
            Trash => {
                l!(3, 6, 21, 6);
                l!(6, 6, 7, 21, 17, 21, 18, 6);
                l!(9, 6, 9, 3, 15, 3, 15, 6);
                l!(10, 10, 10, 17);
                l!(14, 10, 14, 17);
            }
            Folder => l!(2, 6, 2, 4, 9, 4, 12, 7, 22, 7, 22, 20, 2, 20, 2, 6),
            Check => l!(4, 12, 10, 18, 20, 6),
            Back => l!(15, 5, 8, 12, 15, 19),
            Clock => {
                p.push_circle(cx, cy, 9.8 * s);
                l!(12, 6, 12, 12, 16, 14);
            }
            Chart => {
                l!(2, 13, 7, 13, 10, 4, 14, 20, 17, 11, 22, 11);
            }
            Stop => self.fill(rect(cx - 7. * s, cy - 7. * s, 14. * s, 14. * s), c),
            Sliders => {
                l!(3, 7, 7, 7);
                l!(13, 7, 21, 7);
                l!(3, 17, 11, 17);
                l!(17, 17, 21, 17);
                p.push_circle(cx - 2. * s, cy - 5. * s, 2.7 * s);
                p.push_circle(cx + 2. * s, cy + 5. * s, 2.7 * s);
            }
            Save => {
                l!(12, 2, 12, 15);
                l!(7, 10, 12, 15, 17, 10);
                l!(3, 15, 3, 21, 21, 21, 21, 15);
            }
            Grid => {
                for dx in [3., 14.] {
                    for dy in [3., 14.] {
                        p.push_rect(
                            tiny_skia::Rect::from_xywh(x + dx * s, y + dy * s, 7. * s, 7. * s)
                                .unwrap(),
                        );
                    }
                }
            }
        }
        self.path(p, c, stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_outlines_preserve_fractional_edges_and_transparent_pixels() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 20);
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 2.5, 3., 4.] {
            let mut canvas = Canvas::new(104, 96, scale);
            for (i, pixel) in canvas.pixels.pixels_mut().iter_mut().enumerate() {
                let a = (i * 89) as u8;
                *pixel = tiny_skia::PremultipliedColorU8::from_rgba(a, a / 2, 0, a).unwrap();
            }
            for i in 0..16 {
                let x = (i % 4) as f32;
                let y = (i / 4) as f32;
                let r = rect(x, y, 18. + y, 14. + x);
                let mut reference = canvas.pixels.clone();
                reference.stroke_path(
                    &canvas.shape(r.inset(0.5), 0.).unwrap(),
                    &paint,
                    &Stroke::default(),
                    canvas.transform(),
                    None,
                );
                assert!(panels::border(
                    &mut canvas.pixels,
                    [x, y, r.r(), r.b()],
                    scale
                ));
                assert!(reference.data() == canvas.pixels.data(), "{scale} {r:?}");
            }
        }
    }

    #[test]
    fn clipped_and_thin_borders_defer_to_the_rasterizer_before_writing() {
        let mut pixels = Pixmap::new(64, 64).unwrap();
        for (scale, edges) in [
            (1., [0.25, 0., 12., 16.]),
            (0.75, [0., 0., 12., 16.]),
            (1.1, [0., 0., 12., 16.]),
            (1.25, [-1., 5., 8., 12.]),
            (1.25, [2.5, 0., 12., 18.]),
            (1.5, [0., 3., 3., 14.]),
            (2., [0., 0., 8., 33.]),
        ] {
            assert!(!panels::border(&mut pixels, edges, scale));
        }
        assert!(pixels.data().iter().all(|&b| b == 0));
    }

    #[test]
    fn panel_blending_matches_the_rasterizer_for_every_alpha_pair() {
        let mut canvas = Canvas::new(256, 2, 1.);
        let mut ramp = canvas.pixels.clone();
        for x in 0..=255u8 {
            ramp.pixels_mut()[x as usize] =
                tiny_skia::PremultipliedColorU8::from_rgba(x, x / 2, 0, x).unwrap();
            ramp.pixels_mut()[256 + x as usize] =
                tiny_skia::PremultipliedColorU8::from_rgba(255 - x, x, 255, 255).unwrap();
        }
        let rect = tiny_skia::Rect::from_xywh(0., 0., 256., 2.).unwrap();
        for a in 0..=255 {
            canvas.pixels.clone_from(&ramp);
            canvas.tint(canvas.bounds(), 0x8123db, a);
            let mut reference = ramp.clone();
            let mut paint = Paint::default();
            paint.set_color_rgba8(0x81, 0x23, 0xdb, a);
            paint.anti_alias = false;
            reference.fill_rect(rect, &paint, Transform::identity(), None);
            assert!(canvas.pixels.data() == reference.data(), "alpha {a}");
        }
    }

    #[test]
    fn square_panels_preserve_clipping_and_source_replacement_at_different_scales() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let mut canvas = Canvas::new(73, 52, scale);
            canvas.clear(BASE);
            let mut reference = canvas.pixels.clone();
            for area in [
                rect(4., 8., 28., 24.),
                rect(3., 1., 1., 2.),
                rect(3., 5., 2., 1.),
                rect(5., 9., 3., 8.),
                rect(1., 8., 5., 4.),
                rect(3., 4., 6., 4.),
                rect(9., 5., 7., 8.),
                rect(70., 16., 8., 8.),
                rect(16., 12., 80., 40.),
                rect(-4., -8., 20., 16.),
                rect(2.5, 3.25, 14., 32.),
            ] {
                for (alpha, replace) in [(255, false), (165, false), (120, true), (0, true)] {
                    canvas.round_alpha(area, 0x030407, 0., alpha, replace);
                    let mut paint = Paint::default();
                    paint.set_color_rgba8(3, 4, 7, alpha);
                    if replace {
                        paint.blend_mode = tiny_skia::BlendMode::Source;
                    }
                    reference.fill_path(
                        &canvas.shape(area, 0.).unwrap(),
                        &paint,
                        FillRule::Winding,
                        canvas.transform(),
                        None,
                    );
                    assert!(
                        canvas.pixels.data() == reference.data(),
                        "{scale} {area:?} {alpha}"
                    );
                }
            }
        }
    }
}
