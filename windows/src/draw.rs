//! CPU rasterisation is only for the settings window and editing a static overlay.
//! Capture textures never enter this module. No render loop or GPU context.
use ab_glyph::{point, Font, FontRef, ScaleFont};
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
pub const MUTED: Ink = 0xa7acbc;
pub const DIM: Ink = 0x747b8e;
pub const BLUE: Ink = 0x92adff;
pub const BLUE_BG: Ink = 0x2d3853;
pub const BASE: Ink = 0x101115;
pub const CARD: Ink = 0x1b1d23;
pub const BORDER: Ink = 0x30333c;
pub const LIGHT: Ink = 0x272a32;
pub const RED: Ink = 0xff858b;
pub const MINT: Ink = 0x64d9ac;

pub struct Canvas {
    pub pixels: Pixmap,
    pub scale: f32,
    fonts: [FontRef<'static>; 2],
}
impl Canvas {
    pub fn new(w: u32, h: u32, scale: f32) -> Self {
        Self {
            pixels: Pixmap::new(w, h).unwrap(),
            scale,
            fonts: [
                FontRef::try_from_slice(include_bytes!("../assets/Inter450.ttf")).unwrap(),
                FontRef::try_from_slice(include_bytes!("../assets/Inter630.ttf")).unwrap(),
            ],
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
        let [x, y, right, bottom] = self.bounds_px(r);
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
    pub fn clear(&mut self, c: Ink) {
        self.pixels.fill(colour(c));
    }
    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }
    pub fn fill(&mut self, r: Rect, c: Ink) {
        self.tint(r, c, 255);
    }
    pub fn tint(&mut self, r: Rect, c: Ink, a: u8) {
        if let Some(area) =
            tiny_skia::Rect::from_ltrb(r.x.round(), r.y.round(), r.r().round(), r.b().round())
        {
            let mut paint = Paint::default();
            let mut ink = colour(c);
            ink.set_alpha(a as f32 / 255.);
            paint.set_color(ink);
            paint.anti_alias = false;
            self.pixels.fill_rect(area, &paint, self.transform(), None);
        }
    }
    pub fn border(&mut self, r: Rect, bg: Ink, stroke: Ink) {
        self.fill(r, stroke);
        self.fill(r.inset(1.), bg);
    }
    fn path(&mut self, p: PathBuilder, c: Ink, width: f32) {
        let Some(p) = p.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(colour(c));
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
        let transform =
            Transform::from_scale(r.w / image.width() as f32, r.h / image.height() as f32)
                .post_translate(r.x, r.y)
                .post_scale(self.scale, self.scale);
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..Default::default()
        };
        self.pixels
            .draw_pixmap(0, 0, image.as_ref(), &paint, transform, None);
    }
    pub fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        let font = &self.fonts[bold as usize];
        let f = font.as_scaled(size * font.height_unscaled() / font.units_per_em().unwrap());
        text.chars().map(|ch| f.h_advance(f.glyph_id(ch))).sum()
    }
    /// Baseline alignment around a common visual centre, independent of glyph descenders.
    pub fn text(&mut self, x: f32, y: f32, text: &str, size: f32, bold: bool, c: Ink) {
        let font = &self.fonts[bold as usize];
        let f = font
            .as_scaled(size * self.scale * font.height_unscaled() / font.units_per_em().unwrap());
        let mut pos = point(
            (x * self.scale).round(),
            ((y + size * 0.36) * self.scale).round(),
        );
        let w = self.pixels.width() as i32;
        let h = self.pixels.height() as i32;
        let dst = self.pixels.data_mut();
        let rgb = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        for ch in text.chars() {
            let id = f.glyph_id(ch);
            let glyph = id.with_scale_and_position(f.scale(), pos);
            pos.x += f.h_advance(id);
            if let Some(outline) = f.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    let x = gx as i32 + bounds.min.x as i32;
                    let y = gy as i32 + bounds.min.y as i32;
                    if x < 0 || y < 0 || x >= w || y >= h {
                        return;
                    }
                    let i = ((y * w + x) * 4) as usize;
                    let a = (coverage * 255. + 0.5).clamp(0., 255.) as u32;
                    for k in 0..3 {
                        dst[i + k] =
                            ((dst[i + k] as u32 * (255 - a) + rgb[k] as u32 * a + 127) / 255) as u8;
                    }
                    dst[i + 3] = (a + dst[i + 3] as u32 * (255 - a) / 255) as u8;
                });
            }
        }
    }
    pub fn fit_text(&mut self, r: Rect, t: &str, size: f32, bold: bool, c: Ink) {
        if self.measure(t, size, bold) <= r.w {
            self.text(r.x, r.cy(), t, size, bold, c);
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
        self.text(r.x, r.cy(), &clipped, size, bold, c);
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
    Gamepad,
    Camera,
    Chat,
    Heart,
    Logo,
    Plus,
    Close,
    Display,
    Window,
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
