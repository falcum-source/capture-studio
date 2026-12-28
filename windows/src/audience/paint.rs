//! Render the chat and alert textures independently. Video remains on the GPU.
use super::{chat::ChatRenderer, Display};
use crate::draw::{rect, Canvas, Icon};
use tiny_skia::Pixmap;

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
    let opts = display.options;
    let [accent, title_ink, message_ink, back, glow] = display.design.colours;
    let chat = (!display.messages.is_empty()).then(|| {
        ChatRenderer::default().paint(&display.chat_style, &display.messages, display.motion)
    });
    let height = if display.alert.is_some() { 80 } else { 0 }
        + chat.as_ref().map_or(0, |p| p.height().div_ceil(2));
    let mut c = Canvas::new(600, height.max(1), 1.);
    // Stream artwork keeps its original geometry regardless of editor style.
    c.style.rounded_controls = true;
    let mut y = 0.;
    if let Some(a) = &display.alert {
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
        y = 80.;
    }
    if let Some(bitmap) = chat {
        c.image(&bitmap, rect(0., y, 600., bitmap.height() as f32 / 2.));
    }
    Tile {
        bitmap: c.pixels,
        anchor: opts.anchor,
    }
}

/// Independent textures can be positioned and hidden on each canvas.
#[derive(Clone, Default)]
pub struct Tiles {
    pub chat: Option<Tile>,
    pub alerts: Option<Tile>,
}
impl Tiles {
    pub fn new(display: &Display, art: Option<&Pixmap>) -> Self {
        Self::render(display, art, &mut ChatRenderer::default())
    }
    pub fn render(display: &Display, art: Option<&Pixmap>, renderer: &mut ChatRenderer) -> Self {
        let chat = (!display.messages.is_empty()).then(|| Tile {
            bitmap: renderer.paint_with_tail(
                &display.chat_style,
                &display.messages,
                &display.trailing,
                display.motion,
            ),
            anchor: display.options.anchor,
        });
        let alerts = display.alert.as_ref().map(|_| {
            let mut alert = display.clone();
            alert.messages = Default::default();
            paint_with(&alert, art)
        });
        Self { chat, alerts }
    }
    pub fn get(&self, feed: crate::studio::Feed) -> Option<&Tile> {
        match feed {
            crate::studio::Feed::Chat => self.chat.as_ref(),
            crate::studio::Feed::Alerts => self.alerts.as_ref(),
        }
    }
}

pub fn to_bgra(bitmap: &mut Pixmap) {
    for p in bitmap.data_mut().as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
        p.swap(0, 2);
    }
}

impl Tile {
    pub(crate) fn content_frame(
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
