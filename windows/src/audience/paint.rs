//! Render the chat and alert textures independently. Video remains on the GPU.
use super::{chat::ChatRenderer, Design, Display, LineRef};
use crate::draw::{rect, Canvas, Icon};
use crate::studio::Feed;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

#[derive(Clone)]
pub struct Tile {
    pub bitmap: Pixmap,
    pub anchor: usize,
}

pub fn paint(display: &Display) -> Tile {
    let art = display
        .design
        .image
        .as_deref()
        .and_then(crate::editor::picture);
    paint_with(display, art.as_ref())
}
pub fn paint_with(display: &Display, art: Option<&Pixmap>) -> Tile {
    let mut tiles = Tiles::new(display, art);
    if tiles.chat.is_none() {
        if let Some(alert) = tiles.alerts.take() {
            return Arc::unwrap_or_clone(alert);
        }
    }
    let y = if tiles.alerts.is_some() { 80 } else { 0 };
    let height = y + tiles
        .chat
        .as_ref()
        .map_or(0, |p| p.bitmap.height().div_ceil(2));
    let mut c = Canvas::new(600, height.max(1), 1.);
    if let Some(alert) = tiles.alerts {
        c.image(&alert.bitmap, rect(0., 0., 600., 80.));
    }
    if let Some(chat) = tiles.chat {
        c.image(
            &chat.bitmap,
            rect(0., y as f32, 600., chat.bitmap.height() as f32 / 2.),
        );
    }
    Tile {
        bitmap: c.pixels,
        anchor: display.options.anchor,
    }
}

fn artwork(display: &Display, a: &LineRef, art: Option<&Pixmap>) -> Pixmap {
    let opts = display.options;
    if opts.style == 0 {
        return super::glass::card(a, &display.design, art);
    }
    let [accent, title_ink, message_ink, back, glow] = display.design.colours;
    let mut c = Canvas::new(600, 80, 1.);
    c.style.rounded_controls = true;
    let area = rect(0., 0., 600., 76.);
    let minimal = opts.style == 3;
    let classic = opts.style == 1;
    if !classic {
        c.tint(area, back, if minimal { 175 } else { 235 });
        if opts.style == 2 {
            for i in 0..5 {
                let inset = i as f32;
                let ink = if i < 2 { accent } else { glow };
                let a = if i < 2 { 255 } else { 100 / (i as u8 - 1) };
                for stripe in [
                    rect(inset, inset, 600. - 2. * inset, 1.),
                    rect(inset, 75. - inset, 600. - 2. * inset, 1.),
                    rect(inset, inset, 1., 76. - 2. * inset),
                    rect(599. - inset, inset, 1., 76. - 2. * inset),
                ] {
                    c.tint(stripe, ink, a);
                }
            }
        }
    }
    let x = if classic && art.is_none() { 8. } else { 76. };
    if let Some(img) = art {
        c.image(
            img,
            rect(9., 10., 56., 56.).fit(img.width() as f32 / img.height() as f32),
        );
    } else if !classic {
        c.icon(Icon::Heart, 38., 38., 30., accent);
    }
    let title = a.title(&display.design);
    let body = !minimal && !a.text.is_empty();
    let mut line = |text: &str, y: f32, size: f32, bold: bool, ink: u32| {
        let width = 584. - x;
        let left = if classic {
            x + (width - c.measure(text, size, bold)).max(0.) / 2.
        } else {
            x
        };
        if classic {
            c.fit_text(rect(left + 2., y + 2., width, 30.), text, size, bold, 0);
        }
        c.fit_text(rect(left, y, width, 30.), text, size, bold, ink);
    };
    line(&title, if body { 9. } else { 23. }, 22., true, title_ink);
    if body {
        line(&a.text, 39., 18., false, message_ink);
    }
    c.pixels
}

const ENTER: Duration = Duration::from_millis(420);
const EXIT: Duration = Duration::from_millis(320);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AlertMotion {
    #[default]
    Still,
    Enter(Duration),
    Hold(Instant),
    Exit(Duration),
}

impl AlertMotion {
    pub(super) fn at(start: Instant, now: Instant, duration: Duration) -> Self {
        let age = now.saturating_duration_since(start);
        let remaining = duration.saturating_sub(age);
        if age < ENTER {
            Self::Enter(age)
        } else if remaining <= EXIT {
            Self::Exit(remaining)
        } else {
            // Fixed while reading, so equality suppresses unnecessary uploads.
            Self::Hold(start + duration - EXIT)
        }
    }

    fn pose(self) -> (f32, f32, f32) {
        let (elapsed, span, shrink, offset) = match self {
            Self::Enter(t) => (t, ENTER, 0.18, 7.),
            Self::Exit(t) => (t, EXIT, 0.12, -4.8),
            _ => return (1., 1., 0.),
        };
        let t = (elapsed.as_secs_f32() / span.as_secs_f32()).clamp(0., 1.);
        // Cubic ease-in-out. Scale, travel and opacity have zero velocity
        // at both ends, including the join with the reading interval.
        let visible = t * t * (3. - 2. * t);
        (
            visible,
            1. - shrink * (1. - visible),
            offset * (1. - visible),
        )
    }

    fn frame(self, card: &Pixmap) -> Pixmap {
        let (opacity, scale, dy) = self.pose();
        if opacity == 1. {
            return card.clone();
        }
        let (w, h) = (card.width(), card.height());
        let mut frame = Pixmap::new(w, h).unwrap();
        if opacity > 0. {
            let tx = (1. - scale) * w as f32 * 0.5;
            let ty = ((1. - scale) * 0.5 + dy / 80.) * h as f32;
            frame.draw_pixmap(
                0,
                0,
                card.as_ref(),
                &PixmapPaint {
                    opacity,
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_row(scale, 0., 0., scale, tx, ty),
                None,
            );
        }
        frame
    }
}

impl Display {
    /// Wake in time for the exit even on streams with chat turned off.
    pub fn next_frame(&self, now: Instant, idle: Duration) -> Duration {
        if self.motion.active(&self.chat_style, &self.messages) {
            return Duration::ZERO;
        }
        let idle = self
            .chat_style
            .exit_delay(&self.messages, now)
            .map_or(idle, |delay| idle.min(delay));
        match self.alert_motion {
            AlertMotion::Enter(_) | AlertMotion::Exit(_) => Duration::ZERO,
            AlertMotion::Hold(until) => idle.min(until.saturating_duration_since(now)),
            AlertMotion::Still => idle,
        }
    }
}

struct Card {
    line: LineRef,
    design: Design,
    style: usize,
    pixels: Pixmap,
}

/// Retain only the current alert. Chat, sound and the animation clock
/// can change independently of its text and artwork.
#[derive(Default)]
pub struct AlertRenderer(Option<Card>);

impl AlertRenderer {
    fn render(&mut self, display: &Display, art: Option<&Pixmap>) -> Option<Tile> {
        let Some(line) = &display.alert else {
            self.0 = None;
            return None;
        };
        let style = display.options.style;
        if self.0.as_ref().is_none_or(|card| {
            !Arc::ptr_eq(&card.line, line) || card.style != style || card.design != display.design
        }) {
            self.0 = Some(Card {
                line: line.clone(),
                design: display.design.clone(),
                style,
                pixels: artwork(display, line, art),
            });
        }
        Some(Tile {
            bitmap: display.alert_motion.frame(&self.0.as_ref().unwrap().pixels),
            anchor: display.options.anchor,
        })
    }
}

/// Independent textures can be positioned and hidden on each canvas.
#[derive(Clone, Default)]
pub struct Tiles {
    pub chat: Option<Arc<Tile>>,
    pub alerts: Option<Arc<Tile>>,
}
impl Tiles {
    pub fn new(display: &Display, art: Option<&Pixmap>) -> Self {
        Self::render(display, art, &mut ChatRenderer::default())
    }
    pub fn render(display: &Display, art: Option<&Pixmap>, renderer: &mut ChatRenderer) -> Self {
        Self::render_cached(display, art, renderer, &mut AlertRenderer::default())
    }
    pub fn render_cached(
        display: &Display,
        art: Option<&Pixmap>,
        renderer: &mut ChatRenderer,
        alerts: &mut AlertRenderer,
    ) -> Self {
        Self::update(display, art, renderer, alerts, None, false)
    }

    pub(super) fn update(
        display: &Display,
        art: Option<&Pixmap>,
        renderer: &mut ChatRenderer,
        alerts: &mut AlertRenderer,
        previous: Option<(&Display, &Tiles)>,
        images_changed: bool,
    ) -> Self {
        // An alert entrance shouldn't repaint a stationary chat stack.
        // Include the authorised trailing lines, motion and downloaded emotes.
        let previous = previous.filter(|(d, _)| d.options == display.options);
        let chat = previous
            .filter(|(d, _)| {
                !images_changed
                    && d.motion == display.motion
                    && d.chat_style == display.chat_style
                    && d.messages == display.messages
                    && d.trailing == display.trailing
            })
            .and_then(|(_, tiles)| tiles.chat.clone())
            .or_else(|| {
                (!display.messages.is_empty()).then(|| {
                    Arc::new(Tile {
                        bitmap: renderer.paint_with_tail(
                            &display.chat_style,
                            &display.messages,
                            &display.trailing,
                            display.motion,
                        ),
                        anchor: display.options.anchor,
                    })
                })
            });
        let alerts = previous
            .filter(|(d, _)| {
                d.alert == display.alert
                    && d.alert_motion == display.alert_motion
                    && d.design == display.design
            })
            .and_then(|(_, tiles)| tiles.alerts.clone())
            .or_else(|| alerts.render(display, art).map(Arc::new));
        Self { chat, alerts }
    }

    /// Compare the actual frames each consumer saw. The producer's single
    /// pending frame can be replaced while the encoder or editor is busy.
    pub fn changes(before: Option<&Self>, after: Option<&Self>) -> [bool; 2] {
        [Feed::Chat, Feed::Alerts].map(|feed| {
            let pixel_id = |tiles: &Self| tiles.shared(feed).map(Arc::as_ptr);
            before.and_then(pixel_id) != after.and_then(pixel_id)
        })
    }

    /// Keep the preview in premultiplied RGBA. Convert only permitted public
    /// pixels to the encoder's straight-alpha BGRA, copying only if shared.
    pub fn into_stream(
        self: Arc<Self>,
        options: super::Options,
        simulcast: bool,
    ) -> Option<Arc<Self>> {
        self.into_stream_reusing(options, simulcast, None)
    }

    pub(super) fn into_stream_reusing(
        mut self: Arc<Self>,
        options: super::Options,
        simulcast: bool,
        previous: Option<(&Self, &Self)>,
    ) -> Option<Arc<Self>> {
        if !options.permitted(simulcast) {
            return None;
        }
        let tiles = Arc::make_mut(&mut self);
        if !options.chat {
            tiles.chat = None;
        }
        if !options.alerts {
            tiles.alerts = None;
        }
        for (feed, slot) in [
            (Feed::Chat, &mut tiles.chat),
            (Feed::Alerts, &mut tiles.alerts),
        ] {
            let Some(tile) = slot else { continue };
            if let Some((source, converted)) = previous {
                if let (Some(old), Some(public)) = (source.shared(feed), converted.shared(feed)) {
                    if Arc::ptr_eq(tile, old) {
                        *tile = public.clone();
                        continue;
                    }
                }
            }
            to_bgra(&mut Arc::make_mut(tile).bitmap);
        }
        Some(self)
    }

    fn shared(&self, feed: Feed) -> Option<&Arc<Tile>> {
        match feed {
            Feed::Chat => self.chat.as_ref(),
            Feed::Alerts => self.alerts.as_ref(),
        }
    }

    pub fn get(&self, feed: Feed) -> Option<&Tile> {
        self.shared(feed).map(Arc::as_ref)
    }
}

pub fn to_bgra(bitmap: &mut Pixmap) {
    // Transparent margins dominate a sparse scene. Skip whole runs and
    // unpremultiply translucent text/glass without three divisions per pixel.
    let (blocks, tail) = bitmap.data_mut().as_chunks_mut::<64>();
    for block in blocks {
        if *block == [0; 64] {
            continue;
        }
        let pixels = block.as_chunks_mut::<4>().0;
        if pixels.iter().all(|p| p[3] == 255) {
            for pixel in pixels {
                pixel.swap(0, 2);
            }
        } else {
            straight_bgra(block);
        }
    }
    straight_bgra(tail);
}

fn straight_bgra(bytes: &mut [u8]) {
    static STRAIGHT: [[u8; 256]; 256] = {
        let mut table = [[0; 256]; 256];
        let mut a = 0;
        while a < 256 {
            let mut c = 0;
            while c < 256 {
                table[a][c] = if a == 0 {
                    c as u8
                } else if c >= a {
                    255
                } else {
                    ((c * 255 + a / 2) / a) as u8
                };
                c += 1;
            }
            a += 1;
        }
        table
    };
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        let row = &STRAIGHT[a as usize];
        *pixel = [row[b as usize], row[g as usize], row[r as usize], a];
    }
}

#[test]
fn upload_matches_straight_alpha_for_every_channel_and_alpha() {
    let mut tile = Pixmap::new(273, 1).unwrap();
    for alpha in 0..=255u8 {
        for (c, pixel) in tile.data_mut()[64..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *pixel = [c as u8, 128, 255 - c as u8, alpha];
        }
        to_bgra(&mut tile);
        assert_eq!(&tile.data()[..64], &[0; 64]);
        let channel = |c: u8| {
            let a = u32::from(alpha);
            (u32::from(c) * 255 + a / 2)
                .checked_div(a)
                .map_or(c, |v| v.min(255) as u8)
        };
        for (c, pixel) in tile.data()[64..].as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(
                *pixel,
                [
                    channel(255 - c as u8),
                    channel(128),
                    channel(c as u8),
                    alpha
                ]
            );
        }
    }
}

impl Tile {
    pub fn content_frame(
        &self,
        mut frame: crate::transform::Frame,
        feed: crate::studio::Feed,
        orientation: crate::transform::Orientation,
    ) -> crate::transform::Frame {
        // Short conversations occupy only the bottom of the reserved
        // area. Intersect the actual tile with the crop before mapping pixels.
        let (w, h) = (self.bitmap.width(), self.bitmap.height());
        let fraction = feed.aspect() * h as f32 / w as f32;
        frame.full = orientation.region(
            rect(0., 0., 1., 1.),
            frame.full,
            rect(0., 1. - fraction, 1., fraction),
        );
        frame.visible = frame.clip(frame.full);
        frame
    }

    pub fn regions(
        &self,
        feed: crate::studio::Feed,
        position: crate::studio::Placement,
        width: u32,
        height: u32,
    ) -> Option<([i32; 4], [i32; 4])> {
        let stage = rect(0., 0., width as f32, height as f32);
        let frame = self.content_frame(
            position.frame(stage, feed.aspect(), false),
            feed,
            position.orientation,
        );
        let (w, h) = (self.bitmap.width(), self.bitmap.height());
        (frame.visible.h > 0. && frame.visible.w > 0.)
            .then(|| frame.oriented_rects(stage, w as i32, h as i32, position.orientation))
    }
    pub fn rect(&self, width: u32, height: u32) -> [i32; 4] {
        let w = if width > height {
            (width as f32 * 0.41) as i32
        } else {
            (width as f32 * 0.9) as i32
        } & !1;
        let h = (w * self.bitmap.height() as i32 / self.bitmap.width() as i32).max(2) & !1;
        let pad = (width as i32 / 40) & !1;
        let x = match self.anchor % 3 {
            0 => pad,
            2 => width as i32 - pad - w,
            _ => (width as i32 - w) / 2,
        } & !1;
        let margin = height as i32 / 24;
        let y = match self.anchor / 3 {
            0 => margin,
            1 => (height as i32 - h) / 2,
            _ => height as i32 - h - margin,
        } & !1;
        [x, y, x + w, y + h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::{Board, Event, Line, Settings};

    #[test]
    fn scale_travel_and_fade_ease_at_both_ends() {
        for (span, phase) in [
            (ENTER, AlertMotion::Enter as fn(Duration) -> AlertMotion),
            (EXIT, AlertMotion::Exit),
        ] {
            let at = |i| phase(span * i / 4).pose();
            let (a, s, y) = at(0);
            assert_eq!(a, 0.);
            assert_eq!(at(4), (1., 1., 0.));
            for (i, progress) in [(1, 0.15625), (2, 0.5), (3, 0.84375)] {
                let (opacity, size, offset) = at(i);
                assert!((opacity - progress).abs() < 0.0001);
                assert!((size - (s + (1. - s) * progress)).abs() < 0.0001);
                assert!((offset - y * (1. - progress)).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn alert_only_stream_wakes_for_exit_and_animates_the_next_event() {
        let mut board = Board::default();
        let mut settings = Settings::default();
        settings.overlay.alerts = true;
        settings.rules[9].seconds = Some(2);
        board.apply(Event::Message(Line::example()));
        let mut second = Line::example();
        second.id = "second".into();
        board.apply(Event::Message(second));
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut sample = |t| {
            board
                .configured_display(&settings, false, start + ms(t))
                .unwrap()
        };
        let idle = ms(1000);
        let mut alerts = AlertRenderer::default();
        let mut alpha = |d: &Display| {
            let tile = alerts.render(d, None).unwrap();
            tile.bitmap
                .pixels()
                .iter()
                .map(|p| p.alpha())
                .max()
                .unwrap()
        };
        assert_eq!(alpha(&sample(0)), 0);
        assert!((126..=129).contains(&alpha(&sample(210))));
        let hold = sample(420);
        assert_eq!(alpha(&hold), 255);
        assert_eq!(hold, sample(1500));
        assert_eq!(hold.next_frame(start + ms(1500), idle), ms(180));
        assert!(sample(1680).next_frame(start + ms(1680), idle).is_zero());
        assert!((126..=129).contains(&alpha(&sample(1840))));
        assert_eq!(alpha(&sample(1999)), 0);
        let next = sample(2000);
        assert_eq!(next.alert.as_ref().unwrap().id, "second");
        assert_eq!(alpha(&next), 0);
        assert_eq!(alpha(&sample(2500)), 255);
        assert!(board
            .configured_display(&settings, false, start + ms(4000))
            .is_none());
    }

    #[test]
    fn glass_hugs_content_with_clear_corners_and_preserves_custom_art() {
        let mut display = Settings::default().preview(2);
        let tile = paint(&display);
        let ink = |x, y| tile.bitmap.pixel(x, y).unwrap().alpha();
        assert_eq!(ink(10, 80), 0);
        assert_eq!(ink(1190, 80), 0);
        assert!((180..255).contains(&ink(600, 80)));
        let mut art = Pixmap::new(32, 24).unwrap();
        art.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        let custom = paint_with(&display, Some(&art));
        assert!(custom
            .bitmap
            .pixels()
            .iter()
            .any(|p| p.blue() == 255 && p.red() == 0));
        let line = Arc::make_mut(display.alert.as_mut().unwrap());
        line.text.clear();
        line.name = "Long name ".repeat(20);
        let wide = paint(&display);
        assert!(wide.bitmap.pixel(40, 80).unwrap().alpha() > 0);
        for x in [0, 1199] {
            assert!((0..160).all(|y| wide.bitmap.pixel(x, y).unwrap().alpha() == 0));
        }
    }
}
