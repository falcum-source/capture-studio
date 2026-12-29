mod lights;
use super::{
    ease, ChatStyle, Direction, Line, LineRef, MessageEffect, Motion, Paint, ENTRY_DURATION,
    PAINTS, SIZES,
};
use crate::draw::{rect, Canvas, Icon};
use ab_glyph::{point, Font, FontArc, FontRef, FontVec, ScaleFont, VariableFont};
use lights::Lights;
use std::time::Duration;
use std::{collections::HashMap, io::Read, path::Path, sync::OnceLock};
use tiny_skia::{BlendMode, FilterQuality, Pixmap, PixmapMut, PixmapPaint, Transform};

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

// The private chat and the overlay share one lazy set of fallback fonts.
pub(crate) fn fallback_font(ch: char) -> Option<&'static FontArc> {
    static EXTRA: OnceLock<Vec<FontArc>> = OnceLock::new();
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
    extra.iter().find(|f| f.glyph_id(ch).0 != 0)
}

impl<'a> Layout<'a> {
    fn glyph(&self, ch: char, ink: Ink, size: f32) -> (Item<'a>, f32) {
        let mut font = self.font;
        if font.glyph_id(ch).0 == 0 {
            font = self.fallback;
            if font.glyph_id(ch).0 == 0 {
                font = fallback_font(ch).unwrap_or(font);
            }
        }
        let id = font.glyph_id(ch);
        let scale = size * font.height_unscaled() / font.units_per_em().unwrap();
        let width = font.as_scaled(scale).h_advance(id);
        (Item::Glyph(font, id, scale, ink), width)
    }

    fn rows(&self, l: &Line, width_limit: f32) -> Vec<Row<'a>> {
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
            let colour = match l.source {
                0 => 0x9146ff,
                crate::audience::TIKTOK_CHAT => 0x25f4ee,
                _ => 0xff3345,
            };
            let icon = (s.indicator == 1).then_some(if twitch { Icon::Chat } else { Icon::Stream });
            row.push(
                Item::Badge(colour, icon),
                self.size * if icon.is_some() { 1. } else { 0.56 },
            );
        }
        let a = &l.author;
        if s.badges {
            let (mod_colour, mod_icon) = if twitch {
                (0x00ad5f, Icon::Sword)
            } else {
                (0x5e84f1, Icon::Wrench)
            };
            for (show, colour, icon) in [
                (a.owner, 0xe6344c, Icon::Camera),
                (a.moderator, mod_colour, mod_icon),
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
            if row.width + gap + width > width_limit && !row.items.is_empty() {
                rows.push(std::mem::replace(row, fresh()));
            } else if !row.items.is_empty() {
                row.width += gap;
            }
            for (item, advance) in word.drain(..) {
                if row.width + advance > width_limit && !row.items.is_empty() {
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

    fn compose(&self, line: &Line, space: f32, newest: bool) -> Option<Layer> {
        let s = self.style;
        let (inset, padding, gap) = if s.glass {
            (
                (self.size * 0.55).max(10.),
                (self.size * 0.2).max(4.),
                (self.size * 0.14).max(5.),
            )
        } else {
            (0., 0., 0.)
        };
        let mut rows = self.rows(line, RIGHT - PAD - 2. * inset);
        let mut height = rows.iter().map(|r| r.height).sum::<f32>() + 2. * (padding + gap);
        let required = height;
        if !newest && height > space {
            return None;
        }
        while rows.len() > 1 && height > space {
            height -= rows.pop().unwrap().height;
        }
        let h = (height + PAD * 2.).ceil() as u32;
        let mut c = Canvas::new(WIDTH, h, 1.);
        let mut animated = Vec::new();
        let mut lights = Vec::new();
        let width = rows.iter().map(|r| r.width).fold(0., f32::max) + 2. * inset;
        let left = if s.centre {
            (WIDTH as f32 - width) / 2.
        } else {
            PAD
        };
        let mut top = PAD + padding + gap;
        c.style.rounded_controls = s.glass;
        for row in rows {
            let left = if self.style.centre {
                (WIDTH as f32 - row.width) / 2.
            } else {
                PAD + inset
            };
            let y = top + row.height * 0.5;
            let mut start = None;
            let begin = animated.len();
            for (offset, item) in row.items {
                let x = left + offset;
                match item {
                    Item::Badge(colour, Some(icon)) => {
                        let d = self.size * 0.83;
                        let area = rect(x, y - d / 2., d, d);
                        match icon {
                            Icon::Wrench => c.icon(icon, area.cx(), y, d, colour),
                            Icon::Sword => {
                                c.fill(area, colour);
                                c.icon(icon, area.cx(), y, d * 0.9, 0xffffff);
                            }
                            _ => {
                                c.round(area, colour, d * if s.glass { 0.28 } else { 0.12 });
                                c.icon(icon, area.cx(), y, d * 0.82, 0xffffff);
                            }
                        }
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
                            // Round coverage the same way as the colour channels
                            // so overlapping glyphs remain valid premultiplied pixels.
                            dst[3] = alpha
                                + ((u32::from(dst[3]) * (255 - alpha as u32) + 127) / 255) as u8;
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
        // Keep glass out of the text stroke, shadow and animated name masks.
        // Static rows only need a single cached, composited bitmap.
        let mut glass = None;
        if s.glass && s.glass_opacity > 0 {
            let mut card = Canvas::new(WIDTH, h, 1.);
            let area = rect(left, PAD + gap, width, height - 2. * gap);
            crate::audience::glass::panel(
                &mut card,
                area,
                (self.size * 0.62).max(9.),
                s.colours[4],
                s.name_colour(line),
            );
            if animated.is_empty() {
                under(c.pixels.data_mut(), &card.pixels, s.glass_opacity);
            } else {
                glass = Some(card.pixels);
            }
        }
        Some(Layer {
            pixels: c.pixels,
            glass,
            centre: left + width * 0.5,
            animated,
            lights,
            height,
            required,
            offset: 0,
            slide: Slide::default(),
        })
    }
}

fn under(data: &mut [u8], card: &Pixmap, opacity: u8) {
    PixmapMut::from_bytes(data, WIDTH, card.height())
        .unwrap()
        .draw_pixmap(
            0,
            0,
            card.as_ref(),
            &PixmapPaint {
                opacity: f32::from(opacity) * 0.01,
                blend_mode: BlendMode::DestinationOver,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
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

fn recolour(data: &mut [u8], pixels: &[AnimatedPixel], style: &ChatStyle, time: f32) {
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

    pub(super) fn draw(&mut self, style: &ChatStyle, time: f32) -> &Pixmap {
        let data = self.sheet.data_mut();
        data.fill(0);
        for p in &self.animated {
            data[p.index as usize + 3] = p.alpha;
        }
        recolour(data, &self.animated, style, time);
        for light in &self.lights {
            light.draw(data, style, time);
        }
        &self.sheet
    }
}

// Each insertion contributes its own eased displacement. If another message
// arrives mid-slide, the earlier motion keeps its position and velocity.
#[derive(Default)]
struct Slide {
    // All coordinates are relative to the bottom of the reserved chat area,
    // even when wrapping changes the height of the texture.
    target: Option<i32>,
    moves: Vec<(Duration, i32)>,
    entered: Option<Duration>,
    stagger: bool,
    leaving: Option<Duration>,
}

impl Slide {
    fn place(&mut self, y: i32, from: i32, start: Option<Duration>) {
        let old = self.target.replace(y);
        if let Some(start) = start {
            self.moves
                .retain(|&(t, _)| start.saturating_sub(t) < ENTRY_DURATION);
            if old.is_none() {
                self.entered = Some(start);
            }
            let delta = old.unwrap_or(from) - y;
            if delta != 0 {
                self.moves.push((start, delta));
            }
        } else {
            self.moves.clear();
            self.entered = None;
        }
    }

    fn sample(&self, now: Duration, style: &ChatStyle) -> (f32, f32, f32) {
        // Make room before a fade, pop or side entrance so the new text
        // doesn't cover the previous line. Each curve still starts and ends
        // at rest, and each arrival keeps its own clock during a burst.
        let auto = follows_stack(style.entrance, style.from);
        let progress = |start| {
            let age = now.saturating_sub(start);
            ease(if auto { age } else { age * 4 / 3 })
        };
        let y = self
            .moves
            .iter()
            .fold(self.target.unwrap() as f32, |y, &(t, delta)| {
                y + delta as f32 * (1. - progress(t))
            });
        let entering = self.entered.map_or(0., |start| {
            let age = now.saturating_sub(start);
            1. - ease(if self.stagger {
                age.saturating_sub(ENTRY_DURATION / 3) * 3 / 2
            } else {
                age
            })
        });
        let leaving = self.leaving.map_or(0., |start| {
            let age = now.saturating_sub(start);
            ease(if follows_stack(style.exit, style.to) {
                age
            } else {
                age * 3 / 2
            })
        });
        (y, entering, leaving)
    }
}

// The stack owns the automatic slide + fade displacement, including the
// unfinished portion of any earlier scroll. Other effects move just this row.
fn follows_stack(effect: MessageEffect, direction: Direction) -> bool {
    effect == MessageEffect::SlideFade && direction == Direction::Auto
}

struct Pose {
    x: f32,
    y: f32,
    scale: f32,
    opacity: f32,
}

impl Pose {
    fn apply(&mut self, effect: MessageEffect, direction: Direction, hidden: f32, layer: &Layer) {
        if hidden == 0. || effect == MessageEffect::Off {
            return;
        }
        if effect != MessageEffect::Slide {
            self.opacity *= 1. - hidden;
        }
        if effect == MessageEffect::Pop {
            self.scale *= 1. - 0.18 * hidden;
        }
        if !effect.slides() {
            return;
        }
        let (left, right, vertical) = if effect == MessageEffect::Slide {
            (
                2. * layer.centre + PAD,
                WIDTH as f32,
                layer.pixels.height() as f32,
            )
        } else {
            (120., 120., layer.height.min(100.) * 0.65)
        };
        match direction {
            Direction::Left => self.x -= left * hidden,
            Direction::Right => self.x += right * hidden,
            Direction::Top => self.y -= vertical * hidden,
            Direction::Bottom => self.y += vertical * hidden,
            Direction::Auto => {} // Already moving with the stack.
        }
    }
}

struct Layer {
    pixels: Pixmap,
    glass: Option<Pixmap>,
    centre: f32,
    animated: Vec<AnimatedPixel>,
    lights: Vec<Lights>,
    height: f32,
    required: f32,
    offset: usize,
    slide: Slide,
}

impl Layer {
    fn colour(&self, data: &mut [u8], style: &ChatStyle, time: f32) {
        recolour(data, &self.animated, style, time);
        for light in &self.lights {
            light.draw(data, style, time);
        }
        if let Some(card) = &self.glass {
            under(data, card, style.glass_opacity);
        }
    }

    fn draw(&self, bitmap: &mut Pixmap, style: &ChatStyle, motion: Motion, line: &Line) {
        let (top, entering, scrolling) = motion.entry.map_or_else(
            || (self.slide.target.unwrap() as f32, 0., 0.),
            |(now, _)| self.slide.sample(now, style),
        );
        let top = bitmap.height() as f32 + top;
        let mut pose = Pose {
            x: 0.,
            y: top,
            scale: 1.,
            opacity: 1.,
        };
        let direction = |selected, upwards| match selected {
            Direction::Auto if upwards => Direction::Top,
            Direction::Auto => Direction::Bottom,
            other => other,
        };
        let from = if follows_stack(style.entrance, style.from) {
            Direction::Auto
        } else {
            direction(style.from, style.reverse)
        };
        let expiring = motion.leaving(style, line);
        let to = if self.slide.leaving.is_some()
            && expiring == 0.
            && follows_stack(style.exit, style.to)
        {
            Direction::Auto
        } else {
            direction(style.to, !style.reverse)
        };
        pose.apply(style.entrance, from, entering, self);
        pose.apply(style.exit, to, scrolling.max(expiring), self);
        let Pose {
            x,
            y,
            scale,
            opacity,
        } = pose;
        if opacity <= 0. || y >= bitmap.height() as f32 || y + self.pixels.height() as f32 <= 0. {
            return;
        }
        let mut coloured;
        let source = if self.animated.is_empty() {
            &self.pixels
        } else {
            coloured = self.pixels.clone();
            self.colour(coloured.data_mut(), style, motion.fraction());
            &coloured
        };
        if scale != 1. {
            let tx = x + self.centre * (1. - scale);
            let ty = y + source.height() as f32 * 0.5 * (1. - scale);
            bitmap.draw_pixmap(
                0,
                0,
                source.as_ref(),
                &PixmapPaint {
                    opacity,
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_row(scale, 0., 0., scale, tx, ty),
                None,
            );
            return;
        }
        // A translation-only tiny-skia transform uses nearest-neighbour
        // sampling. Interpolate the two adjacent premultiplied rows directly
        // so even the slow ends of the curve move by fractions of a pixel.
        const STRIDE: usize = WIDTH as usize * 4;
        let base = y.floor() as i32;
        let dx = x.floor() as i32;
        let horizontal = ((x - x.floor()) * 256.).round() as u16;
        // A vertical slide enters through the edge of its own row. Never
        // draw the message over a neighbour when it comes from the far side.
        let clip = y != top;
        let fraction = ((y - y.floor()) * 256.).round() as u16;
        let gain = (opacity * 256.).round() as u16;
        let zero = [0u8; STRIDE];
        let mut mixed = [0u8; STRIDE];
        let mut above = &zero;
        let rows = source.data().as_chunks::<STRIDE>().0;
        let output = bitmap.data_mut().as_chunks_mut::<STRIDE>().0;
        let skip = (dx.unsigned_abs().min(WIDTH) * 4) as usize;
        for (i, row) in rows.iter().chain([&zero]).enumerate() {
            let dest_y = base + i as i32;
            if clip
                && !(top.floor()..(top + source.height() as f32).ceil()).contains(&(dest_y as f32))
            {
                above = row;
                continue;
            }
            if let Some(dst) = output.get_mut(dest_y as usize) {
                for j in 0..STRIDE {
                    let a = u16::from(above[j]);
                    let b = u16::from(row[j]);
                    let value = (a * fraction + b * (256 - fraction) + 128) >> 8;
                    mixed[j] = ((value * gain + 128) >> 8) as u8;
                }
                if horizontal != 0 {
                    for j in (0..STRIDE).rev() {
                        let prev = if j >= 4 { mixed[j - 4] } else { 0 };
                        mixed[j] = ((u16::from(prev) * horizontal
                            + u16::from(mixed[j]) * (256 - horizontal)
                            + 128)
                            >> 8) as u8;
                    }
                }
                if dx < 0 {
                    over(dst, &mixed[skip..]);
                } else {
                    over(&mut dst[skip..], &mixed);
                }
            }
            above = row;
        }
    }
}

fn over(dst: &mut [u8], src: &[u8]) {
    for (to, from) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        if from[3] == 0 {
            continue;
        }
        if to[3] == 0 {
            *to = *from;
            continue;
        }
        let stay = 255 - u16::from(from[3]);
        for k in 0..4 {
            to[k] = from[k] + ((u16::from(to[k]) * stay + 127) / 255) as u8;
        }
    }
}

// Keep the rasterized text and masks of each visible message across arrivals,
// removals and expiry. Nothing from a different style or emote set is reused.
struct Page {
    style: ChatStyle,
    lines: Vec<LineRef>,
    layers: Vec<(LineRef, Layer)>,
    exiting: Vec<(LineRef, Layer)>,
    slide_height: u32,
    background: Slide,
    pixels: Pixmap,
}

impl Page {
    fn build(
        layout: &Layout<'_>,
        lines: &[LineRef],
        previous: Option<Self>,
        refresh_emotes: bool,
        motion: Motion,
    ) -> Self {
        let start = motion.entry.map(|(_, start)| start);
        let mut old = Vec::new();
        let mut exiting = Vec::new();
        let mut previous_height = 0;
        let mut slide_height = 0;
        let mut background = Slide::default();
        if let Some(page) = previous {
            old = page.layers;
            if start.is_some() {
                previous_height = page.pixels.height();
                slide_height = page.slide_height;
                background = page.background;
                exiting = page.exiting;
            }
        }
        let mut layers = Vec::new();
        let mut total = 0.;
        let limit = HEIGHT as f32 - 2. * PAD;
        for (i, line) in lines.iter().enumerate() {
            let space = limit - total;
            let layer = if let Some(slot) = old.iter().position(|(key, _)| key == line) {
                if refresh_emotes && !line.emotes.is_empty() {
                    let Some(mut updated) = layout.compose(line, space, i == 0) else {
                        break;
                    };
                    updated.slide = old.swap_remove(slot).1.slide;
                    updated
                } else {
                    if i != 0 && old[slot].1.required > space {
                        break;
                    }
                    old.swap_remove(slot).1
                }
            } else if let Some(layer) = layout.compose(line, space, i == 0) {
                layer
            } else {
                break;
            };
            total += layer.height;
            layers.push((line.clone(), layer));
        }
        let height = ((total + 2. * PAD).ceil() as u32).min(HEIGHT);
        // Move the entire newly arrived block in from the edge. For a
        // standalone sample without a previous page only the newest row moves.
        let count = if previous_height == 0 {
            1
        } else {
            layers
                .iter()
                .take_while(|(_, l)| l.slide.target.is_none())
                .count()
        };
        // A second arrival starts behind the moving stack. Inherit any
        // outstanding displacement so the two rows cannot pass through each other.
        let auto_entry = follows_stack(layout.style.entrance, layout.style.from);
        if let Some(start) = start.filter(|_| auto_entry) {
            if let Some((_, first)) = layers.get(count) {
                let pending: Vec<_> = first
                    .slide
                    .moves
                    .iter()
                    .copied()
                    .filter(|&(t, _)| start.saturating_sub(t) < ENTRY_DURATION)
                    .collect();
                for (_, layer) in layers.iter_mut().take(count) {
                    layer.slide.moves.clone_from(&pending);
                }
            }
        }
        let travel = layers
            .iter()
            .take(count)
            .map(|(_, l)| l.height)
            .sum::<f32>()
            .round() as i32;
        // With no stack to push, start partway inside the empty tile so the
        // first glyphs are visible as soon as the fade begins.
        let inset = if previous_height == 0 {
            travel / 2
        } else {
            travel
        };
        let shift = if !auto_entry {
            0
        } else if layout.style.reverse {
            -inset
        } else {
            inset
        };
        background.place(
            -(height as i32),
            0,
            start.filter(|_| layout.style.entrance != MessageEffect::Off),
        );
        let mut pixels = Pixmap::new(WIDTH, height).unwrap();
        let mut top = 0.;
        for i in 0..layers.len() {
            let index = if layout.style.reverse {
                i
            } else {
                layers.len() - 1 - i
            };
            let layer = &mut layers[index].1;
            // Keep the fractional line height for layout, snapping just the
            // final placement so identical lines never need re-rasterization.
            let y = (top as u32).min(height - layer.pixels.height());
            layer.offset = (y * WIDTH * 4) as usize;
            let target = y as i32 - height as i32;
            if index < count {
                layer.slide.stagger = !auto_entry && previous_height > 0;
            }
            let moving = layout.style.entrance != MessageEffect::Off
                && (index < count || layer.slide.target.is_some());
            layer
                .slide
                .place(target, target + shift, start.filter(|_| moving));
            let src = layer.pixels.data();
            let dst = &mut pixels.data_mut()[layer.offset..][..src.len()];
            // Only the padding can contain pixels from the preceding message.
            let overlap = if i == 0 {
                0
            } else {
                ((2 * PAD as usize + 1) * WIDTH as usize * 4).min(src.len())
            };
            over(&mut dst[..overlap], &src[..overlap]);
            dst[overlap..].copy_from_slice(&src[overlap..]);
            top += layer.height;
        }
        if let Some(start) = start.filter(|_| layout.style.exit != MessageEffect::Off) {
            // Only keep rows from the last visible page, never a backlog.
            let distance = if !follows_stack(layout.style.exit, layout.style.to) {
                0
            } else if layout.style.reverse {
                travel + previous_height as i32 - height as i32
            } else {
                -travel
            };
            old.extend(exiting);
            old.truncate(super::MAX_MESSAGES);
            for (_, layer) in &mut old {
                let y = layer.slide.target.unwrap() + distance;
                layer.slide.place(y, y, Some(start));
                layer.slide.leaving.get_or_insert(start);
            }
            exiting = old;
        }
        Self {
            style: layout.style.clone(),
            lines: lines.to_vec(),
            layers,
            exiting,
            slide_height: slide_height.max(height),
            background,
            pixels,
        }
    }

    fn frame(&mut self, motion: Motion, trailing: &[LineRef]) -> Pixmap {
        let style = &self.style;
        let time = motion.fraction();
        let bitmap = if let Some((now, _)) = motion.entry {
            // Never retain removed, expired, blocked or moderated messages.
            self.exiting.retain(|(line, l)| {
                l.slide
                    .leaving
                    .is_some_and(|t| now.saturating_sub(t) < ENTRY_DURATION)
                    && self
                        .lines
                        .iter()
                        .chain(trailing)
                        .any(|other| std::sync::Arc::ptr_eq(line, other))
            });
            let mut bitmap = Pixmap::new(WIDTH, self.slide_height).unwrap();
            for (line, layer) in self.exiting.iter().chain(&self.layers) {
                layer.draw(&mut bitmap, style, motion, line);
            }
            bitmap
        } else if motion.expiry.is_some() {
            let mut bitmap = Pixmap::new(WIDTH, self.pixels.height()).unwrap();
            for (line, layer) in &self.layers {
                layer.draw(&mut bitmap, style, motion, line);
            }
            bitmap
        } else {
            self.exiting.clear();
            self.slide_height = self.pixels.height();
            let mut bitmap = self.pixels.clone();
            for (_, layer) in &self.layers {
                let local = &mut bitmap.data_mut()[layer.offset..][..layer.pixels.data().len()];
                layer.colour(local, style, time);
            }
            bitmap
        };
        if !style.glass && style.opacity > 0 {
            let mut c = Canvas::new(WIDTH, bitmap.height(), 1.);
            let mut area = c.bounds();
            let remaining = self
                .lines
                .first()
                .map_or(1., |line| 1. - motion.leaving(style, line));
            let alpha = ((style.opacity as u32 * 255 / 100) as f32 * remaining).round() as u8;
            if let Some((now, _)) = motion.entry {
                let top = (area.h + self.background.sample(now, style).0).clamp(0., area.h);
                area.y = top.ceil();
                area.h -= area.y;
                // Fractional coverage of the edge keeps the background in
                // step with the text even at the ends of the slide.
                c.tint(
                    rect(0., top.floor(), area.w, 1.),
                    style.colours[4],
                    (alpha as f32 * (area.y - top)).round() as u8,
                );
            }
            c.tint(area, style.colours[4], alpha);
            c.image(&bitmap, c.bounds());
            return c.pixels;
        }
        bitmap
    }
}

#[derive(Default)]
pub struct ChatRenderer {
    cache: Option<Page>,
    refresh_emotes: bool,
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
        // A downloaded emote can change wrapping partway through a slide.
        // Rebuild its row without losing the other rows' keyframes.
        self.refresh_emotes = true;
    }
    pub fn paint(&mut self, s: &ChatStyle, lines: &[LineRef], motion: Motion) -> Pixmap {
        self.paint_with_tail(s, lines, &[], motion)
    }
    /// The tail authorizes a cached row to finish scrolling out. It can
    /// never introduce a new row or bring back a removed message.
    pub fn paint_with_tail(
        &mut self,
        s: &ChatStyle,
        lines: &[LineRef],
        trailing: &[LineRef],
        motion: Motion,
    ) -> Pixmap {
        if self.refresh_emotes
            || self
                .cache
                .as_ref()
                .is_none_or(|page| &page.style != s || page.lines != lines)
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
            let old = self.cache.take().filter(|page| &page.style == s);
            self.cache = Some(Page::build(
                &layout,
                lines,
                old,
                self.refresh_emotes,
                motion,
            ));
            self.refresh_emotes = false;
        }
        self.cache.as_mut().unwrap().frame(motion, trailing)
    }
}
