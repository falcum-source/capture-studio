mod lights;
use super::{ChatStyle, Line, LineRef, Motion, Paint, PAINTS, SIZES};
use crate::draw::{rect, Canvas, Icon};
use ab_glyph::{point, Font, FontArc, FontRef, FontVec, ScaleFont, VariableFont};
use lights::Lights;
use std::{collections::HashMap, io::Read, path::Path, sync::OnceLock};
use tiny_skia::Pixmap;

// Logical browser-source pixels, independent of canvas resolution.
pub const WIDTH: u32 = 1200;
pub const HEIGHT: u32 = 720;
const PAD: f32 = 10.;
const RIGHT: f32 = WIDTH as f32 - 30.;

pub fn font_file(path: &Path) -> Option<FontVec> {
    const LIMIT: u64 = 12 * 1024 * 1024;
    if !matches!(
        path.extension()?.to_str()?.to_ascii_lowercase().as_str(),
        "ttf" | "otf"
    ) || path.to_string_lossy().starts_with(r"\\")
    {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    let font = FontVec::try_from_vec(bytes).ok()?;
    (font.height_unscaled() > 0. && font.units_per_em()? > 0.).then_some(font)
}

fn system(name: &str) -> Option<FontArc> {
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    font_file(&dir.join(name)).map(Into::into)
}
fn typeface(s: &ChatStyle) -> FontArc {
    let weight = [400., 500., 600., 700., 800.][s.weight];
    match s.font {
        1 => {
            if let Some(f) = system(
                [
                    "segoeuil.ttf",
                    "segoeui.ttf",
                    "seguisb.ttf",
                    "segoeuib.ttf",
                    "seguibl.ttf",
                ][s.weight],
            ) {
                return f;
            }
        }
        2 => return inter(s.weight >= 2),
        3 => {
            if let Some(mut f) = s.custom_font.as_deref().and_then(font_file) {
                f.set_variation(b"wght", weight);
                return f.into();
            }
        }
        _ => {}
    }
    if s.weight == 4 {
        FontArc::try_from_slice(include_bytes!("../../../assets/BalooTammudu2-Bold.ttf")).unwrap()
    } else {
        let mut f =
            FontRef::try_from_slice(include_bytes!("../../../assets/BalooTammudu2.ttf")).unwrap();
        f.set_variation(b"wght", weight);
        f.into()
    }
}
fn inter(bold: bool) -> FontArc {
    static FONTS: OnceLock<[FontArc; 2]> = OnceLock::new();
    FONTS.get_or_init(|| {
        [
            FontArc::try_from_slice(include_bytes!("../../../assets/Inter450.ttf")).unwrap(),
            FontArc::try_from_slice(include_bytes!("../../../assets/Inter630.ttf")).unwrap(),
        ]
    })[bold as usize]
        .clone()
}

#[derive(Clone, Copy)]
enum Ink {
    Solid(u32),
    Animated(Paint),
}
enum Item<'a> {
    Glyph(&'a FontArc, ab_glyph::GlyphId, f32, Ink),
    Badge(u32, Option<Icon>),
    Emote(&'a Pixmap),
}
struct Row<'a> {
    items: Vec<(f32, Item<'a>)>,
    width: f32,
    height: f32,
}
impl<'a> Row<'a> {
    fn push(&mut self, item: Item<'a>, advance: f32) {
        self.items.push((self.width, item));
        self.width += advance;
    }
}

struct Layout<'a> {
    font: &'a FontArc,
    fallback: &'a FontArc,
    size: f32,
    line_height: f32,
    emote: f32,
    style: &'a ChatStyle,
    images: &'a HashMap<String, Pixmap>,
}

impl<'a> Layout<'a> {
    fn glyph(&self, ch: char, ink: Ink, size: f32) -> (Item<'a>, f32) {
        static EXTRA: OnceLock<Vec<FontArc>> = OnceLock::new();
        let mut font = self.font;
        if font.glyph_id(ch).0 == 0 {
            font = self.fallback;
            if font.glyph_id(ch).0 == 0 {
                let extra = EXTRA.get_or_init(|| {
                    [
                        "seguiemj.ttf",
                        "seguisym.ttf",
                        "segoeui.ttf",
                        "meiryo.ttf",
                        "malgun.ttf",
                    ]
                    .into_iter()
                    .filter_map(system)
                    .collect()
                });
                if let Some(f) = extra.iter().find(|f| f.glyph_id(ch).0 != 0) {
                    font = f;
                }
            }
        }
        let id = font.glyph_id(ch);
        let scale = size * font.height_unscaled() / font.units_per_em().unwrap();
        let width = font.as_scaled(scale).h_advance(id);
        (Item::Glyph(font, id, scale, ink), width)
    }

    fn rows(&self, l: &Line) -> Vec<Row<'a>> {
        let s = self.style;
        let fresh = || Row {
            items: Vec::new(),
            width: 0.,
            height: self.line_height,
        };
        let mut row = fresh();
        let mut rows = vec![];
        let twitch = l.source == 0;
        if s.indicator != 0 {
            let colour = if twitch { 0x9146ff } else { 0xff3345 };
            let icon = (s.indicator == 1).then_some(if twitch { Icon::Chat } else { Icon::Stream });
            row.push(
                Item::Badge(colour, icon),
                self.size * if icon.is_some() { 1. } else { 0.56 },
            );
        }
        let a = &l.author;
        if s.badges {
            for (show, colour, icon) in [
                (a.owner, 0xe6344c, Icon::Camera),
                (a.moderator, 0x04ab60, Icon::Check),
                (a.vip, 0xed419d, Icon::Logo),
                (a.prime, 0x6041b8, Icon::Gamepad),
                (
                    a.supporter,
                    if twitch { 0x8048d0 } else { 0x21aa71 },
                    Icon::Heart,
                ),
            ] {
                if show {
                    row.push(Item::Badge(colour, Some(icon)), self.size * 0.94);
                }
            }
        }
        let mut word = Vec::new();
        let mut place = |row: &mut Row<'a>, word: &mut Vec<(Item<'a>, f32)>, gap: f32| {
            let width = word.iter().map(|(_, w)| *w).sum::<f32>();
            if row.width + gap + width > RIGHT - PAD && !row.items.is_empty() {
                rows.push(std::mem::replace(row, fresh()));
            } else if !row.items.is_empty() {
                row.width += gap;
            }
            for (item, advance) in word.drain(..) {
                if row.width + advance > RIGHT - PAD && !row.items.is_empty() {
                    rows.push(std::mem::replace(row, fresh()));
                }
                if matches!(item, Item::Emote(_)) {
                    row.height = row.height.max(self.emote + 2.);
                }
                if let Item::Glyph(f, _, scale, _) = &item {
                    row.height = row
                        .height
                        .max(scale * f.units_per_em().unwrap() / f.height_unscaled());
                }
                row.push(item, advance);
            }
        };
        let mut gap = 0.;
        if s.names {
            let ink = if let Some(paint) = s.name_paint(l) {
                Ink::Animated(paint)
            } else {
                Ink::Solid(s.name_colour(l))
            };
            for ch in l.name.chars().chain(s.colon.then_some(':')) {
                word.push(self.glyph(ch, ink, self.size));
            }
            place(&mut row, &mut word, 0.);
            gap = self.size * 0.4;
        }
        let message = Ink::Solid(s.colours[0]);
        for token in l.text.split_whitespace() {
            if let Some(img) = l
                .emotes
                .iter()
                .find(|(code, _)| code == token)
                .filter(|_| s.emotes)
                .and_then(|(_, id)| self.images.get(id))
            {
                word.push((
                    Item::Emote(img),
                    (self.emote * img.width() as f32 / img.height() as f32).min(self.emote * 3.),
                ));
            } else {
                for ch in token
                    .chars()
                    .filter(|ch| !matches!(ch, '\u{fe0f}' | '\u{200d}'))
                {
                    let emoji = matches!(ch,'\u{1f300}'..='\u{1faff}'|'\u{2600}'..='\u{27ff}');
                    word.push(self.glyph(
                        ch,
                        message,
                        if emoji && s.emotes {
                            self.emote * 0.92
                        } else {
                            self.size
                        },
                    ));
                }
            }
            place(&mut row, &mut word, gap);
            gap = self.size * 0.22;
        }
        rows.push(row);
        rows
    }

    fn compose(&self, lines: &[LineRef]) -> Layer {
        let mut height = PAD * 2.;
        let mut rows = Vec::new();
        let mut first_height = 0.;
        for (i, line) in lines.iter().enumerate() {
            let mut group = self.rows(line);
            let h = group.iter().map(|r| r.height).sum::<f32>();
            if height + h > HEIGHT as f32 && i != 0 {
                break;
            }
            if i == 0 {
                while group.len() > 1
                    && height + group.iter().map(|r| r.height).sum::<f32>() > HEIGHT as f32
                {
                    group.pop();
                }
                first_height = group.iter().map(|r| r.height).sum::<f32>();
            }
            height += if i == 0 { first_height } else { h };
            if !self.style.reverse {
                group.reverse();
            }
            rows.extend(group);
        }
        if !self.style.reverse {
            rows.reverse();
        }
        let h = (height.ceil() as u32).min(HEIGHT);
        let mut c = Canvas::new(WIDTH, h, 1.);
        let mut animated = Vec::new();
        let mut lights = Vec::new();
        let mut top = PAD;
        for row in rows {
            let left = if self.style.centre {
                (WIDTH as f32 - row.width) / 2.
            } else {
                PAD
            };
            let y = top + row.height * 0.5;
            let mut start = None;
            let begin = animated.len();
            for (offset, item) in row.items {
                let x = left + offset;
                match item {
                    Item::Badge(colour, Some(icon)) => {
                        let d = self.size * 0.83;
                        c.round(rect(x, y - d / 2., d, d), colour, d * 0.12);
                        c.icon(icon, x + d / 2., y, d * 0.82, 0xffffff);
                    }
                    Item::Badge(colour, None) => {
                        c.dot(x + self.size * 0.2, y, self.size * 0.155, colour)
                    }
                    Item::Emote(image) => {
                        let w = (self.emote * image.width() as f32 / image.height() as f32)
                            .min(self.emote * 3.);
                        c.image(image, rect(x, y - self.emote / 2., w, self.emote));
                    }
                    Item::Glyph(font, id, scale, ink) => {
                        let size = scale * font.units_per_em().unwrap() / font.height_unscaled();
                        let glyph =
                            id.with_scale_and_position(scale, point(x, (y + size * 0.31).round()));
                        let Some(shape) = font.outline_glyph(glyph) else {
                            continue;
                        };
                        let bounds = shape.px_bounds();
                        let colour = match ink {
                            Ink::Solid(rgb) => rgb,
                            Ink::Animated(_) => {
                                start.get_or_insert(x);
                                self.style.colours[2]
                            }
                        };
                        let data = c.pixels.data_mut();
                        shape.draw(|dx, dy, coverage| {
                            let px = dx as i32 + bounds.min.x as i32;
                            let py = dy as i32 + bounds.min.y as i32;
                            if px < 0 || py < 0 || px >= WIDTH as i32 || py >= h as i32 {
                                return;
                            }
                            let alpha = (coverage * 255.).round() as u8;
                            if alpha == 0 {
                                return;
                            }
                            let i = (py as u32 * WIDTH + px as u32) * 4;
                            let dst = &mut data[i as usize..][..4];
                            let src = colour.to_be_bytes();
                            for k in 0..3 {
                                dst[k] = ((u32::from(dst[k]) * (255 - alpha as u32)
                                    + u32::from(src[k + 1]) * alpha as u32
                                    + 127)
                                    / 255) as u8;
                            }
                            dst[3] =
                                alpha + ((u32::from(dst[3]) * (255 - alpha as u32)) / 255) as u8;
                            if let Ink::Animated(paint) = ink {
                                animated.push(AnimatedPixel {
                                    index: i,
                                    alpha: dst[3],
                                    x: (px as f32 - start.unwrap()) / (4. * self.size),
                                    y: (py as f32 - y) / self.size + 0.5,
                                    paint,
                                });
                            }
                        });
                    }
                }
            }
            let half = (row.height * 0.5).min(self.size * 0.6);
            let band = (y - half).round() as usize..((y + half).round() as usize).min(h as usize);
            let minimum_x = start
                .filter(|&x| x > left)
                .map_or(0, |x| (x - 0.06 * self.size) as usize);
            if let Some(light) = Lights::new(
                &animated[begin..],
                WIDTH as usize,
                band,
                self.size,
                minimum_x,
            ) {
                lights.push(light);
            }
            top += row.height;
        }
        effects(&mut c.pixels, self.style);
        Layer {
            pixels: c.pixels,
            animated,
            lights,
            first_height: first_height.round() as u32,
        }
    }
}

// Blurred, offset alpha only. Stroke is a separate, explicitly enabled option.
fn effects(image: &mut Pixmap, s: &ChatStyle) {
    if s.shadow == 0 && s.stroke == 0 {
        return;
    }
    let w = WIDTH as usize;
    let h = image.height() as usize;
    let alpha: Vec<_> = image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect();
    let mut shadow = alpha.clone();
    if s.shadow > 0 {
        let mut tmp = vec![0; alpha.len()];
        for _ in 0..2 {
            blur(&shadow, &mut tmp, w, h, s.shadow);
            blur(&tmp, &mut shadow, h, w, s.shadow);
        }
    }
    for (i, p) in image
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let x = i % w;
        let y = i / w;
        let mut a = if s.shadow > 0 && x >= 2 && y >= 2 {
            shadow[i - 2 * w - 2]
        } else {
            0
        };
        if s.stroke > 0 {
            let r = s.stroke;
            for dy in y.saturating_sub(r)..=(y + r).min(h - 1) {
                for dx in x.saturating_sub(r)..=(x + r).min(w - 1) {
                    a = a.max(alpha[dy * w + dx]);
                }
            }
        }
        p[3] += ((a as u32 * (255 - p[3] as u32)) / 255) as u8;
    }
}

// Box blur and transpose in one pass so both axes use a sliding sum.
fn blur(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    for (y, row) in src.chunks_exact(w).enumerate() {
        let mut sum = row[..r].iter().map(|&a| a as u32).sum::<u32>();
        for x in 0..w {
            if x + r < w {
                sum += row[x + r] as u32;
            }
            if x > r {
                sum -= row[x - r - 1] as u32;
            }
            dst[x * h + y] = (sum / (2 * r + 1) as u32) as u8;
        }
    }
}

// Keep the expensive font rasterization and shadow out of the animation loop.
struct AnimatedPixel {
    index: u32,
    alpha: u8,
    paint: Paint,
    x: f32,
    y: f32,
}

fn recolour(data: &mut [u8], pixels: &[AnimatedPixel], style: &ChatStyle, phase: u8) {
    let time = f32::from(phase) / 100.;
    for p in pixels {
        let rgb = p.paint.colour(style, p.x, p.y, time).to_be_bytes();
        for k in 0..3 {
            data[p.index as usize + k] = ((rgb[k + 1] as u32 * p.alpha as u32 + 127) / 255) as u8;
        }
    }
}

// One transparent sheet of animated labels. Sample the same patterns as the
// overlay even when a filter leaves no subscribers in the designer preview.
pub(super) struct Gallery {
    sheet: Pixmap,
    animated: Vec<AnimatedPixel>,
    lights: Vec<Lights>,
}

impl Gallery {
    pub(super) fn new() -> Self {
        const STEP: usize = 72;
        const STRIDE: usize = 1680;
        const EM: f32 = 36.;
        let mut c = Canvas::new(STRIDE as u32, 576, 2.);
        let mut animated = Vec::new();
        let mut lights = Vec::new();
        for (i, &(paint, label)) in PAINTS.iter().enumerate() {
            let left = (i % 4) * 420;
            let top = (i / 4) * STEP;
            let begin = animated.len();
            c.centre(
                rect(left as f32 * 0.5 + 24., top as f32 * 0.5, 172., 32.),
                label,
                EM * 0.5,
                true,
                0xffffff,
            );
            let rows = top..top + 64;
            for y in rows.clone() {
                for x in left..left + 420 {
                    let index = 4 * (y * STRIDE + x);
                    let alpha = c.pixels.data()[index + 3];
                    if alpha != 0 {
                        animated.push(AnimatedPixel {
                            index: index as u32,
                            alpha,
                            paint,
                            x: (x - left) as f32 / (EM * 4.),
                            y: ((y - top) as f32 - 32.) / EM + 0.5,
                        });
                    }
                }
            }
            if let Some(light) = Lights::new(&animated[begin..], STRIDE, rows, EM, left) {
                lights.push(light);
            }
        }
        Self {
            sheet: c.pixels,
            animated,
            lights,
        }
    }

    pub(super) fn draw(&mut self, style: &ChatStyle, phase: u8) -> &Pixmap {
        let data = self.sheet.data_mut();
        data.fill(0);
        for p in &self.animated {
            data[p.index as usize + 3] = p.alpha;
        }
        recolour(data, &self.animated, style, phase);
        for light in &self.lights {
            light.draw(data, style, f32::from(phase) / 100.);
        }
        &self.sheet
    }
}

struct Layer {
    pixels: Pixmap,
    animated: Vec<AnimatedPixel>,
    lights: Vec<Lights>,
    first_height: u32,
}

impl Layer {
    fn frame(&self, style: &ChatStyle, motion: Motion) -> Pixmap {
        let mut bitmap = self.pixels.clone();
        let data = bitmap.data_mut();
        recolour(data, &self.animated, style, motion.phase);
        for light in &self.lights {
            light.draw(data, style, f32::from(motion.phase) / 100.);
        }
        if motion.entry < 4 {
            let stride = WIDTH as usize * 4;
            let h = self.first_height as usize;
            let start = if style.reverse {
                PAD as usize
            } else {
                data.len() / stride - h - PAD as usize
            };
            let shown = h * (6 + motion.entry as usize) / 10;
            // Scale and fade the newest message over 200 ms. Move older
            // rows by the remaining distance so there is no jump on arrival.
            let hidden = h - shown;
            let row = start * stride;
            let end = (start + h) * stride;
            let new_line = data[row..end].to_vec();
            if style.reverse {
                data.copy_within(end.., end - hidden * stride);
                let bottom = data.len() - hidden * stride;
                data[bottom..].fill(0);
            } else {
                data.copy_within(..row, hidden * stride);
                data[..hidden * stride].fill(0);
            }
            let offset = if style.reverse { start } else { start + hidden };
            for y in 0..shown {
                let from = y * h / shown * stride;
                let to = (offset + y) * stride;
                for (b, src) in data[to..to + stride].iter_mut().zip(&new_line[from..]) {
                    *b = (*src as u16 * (motion.entry + 1) as u16 / 5) as u8;
                }
            }
        }
        if style.opacity > 0 {
            let mut c = Canvas::new(WIDTH, bitmap.height(), 1.);
            c.tint(
                c.bounds(),
                style.colours[4],
                (style.opacity as u32 * 255 / 100) as u8,
            );
            c.image(&bitmap, c.bounds());
            return c.pixels;
        }
        bitmap
    }
}

#[derive(Default)]
pub struct ChatRenderer {
    cache: Option<(ChatStyle, Vec<LineRef>, Layer)>,
    pub(crate) images: HashMap<String, Pixmap>,
}
impl ChatRenderer {
    // Offline emote for the designer and simulation, never used for real chat.
    pub(in crate::audience) fn samples() -> Self {
        let mut face = Canvas::new(64, 64, 1.);
        face.dot(32., 32., 29., 0xffbd3f);
        face.dot(32., 30., 27., 0xffdc55);
        for x in [22., 42.] {
            face.dot(x, 26., 4., 0x482325);
        }
        face.line(
            &[(19., 37.), (24., 43.), (32., 46.), (40., 43.), (45., 37.)],
            4.,
            0x482325,
        );
        let mut renderer = Self::default();
        renderer.images.insert("sample".into(), face.pixels);
        renderer
    }
    pub fn invalidate(&mut self) {
        self.cache = None;
    }
    pub fn paint(&mut self, s: &ChatStyle, lines: &[LineRef], motion: Motion) -> Pixmap {
        if self
            .cache
            .as_ref()
            .is_none_or(|(style, old, _)| style != s || old != lines)
        {
            let size = (SIZES[s.size] as f32 * s.scale as f32 / 100.).max(5.);
            let font = typeface(s);
            let fallback = inter(s.weight >= 2);
            let layout = Layout {
                font: &font,
                fallback: &fallback,
                size,
                style: s,
                line_height: size * [1.2, 1.3, 1.4, 1.5, 1.6, 1.7][s.spacing],
                emote: size * 1.25 * s.emote_scale as f32 / 100.,
                images: &self.images,
            };
            self.cache = Some((s.clone(), lines.to_vec(), layout.compose(lines)));
        }
        self.cache.as_ref().unwrap().2.frame(s, motion)
    }
}
