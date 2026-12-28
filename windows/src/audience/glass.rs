//! Glass is painted once per alert or chat message. The capture surface stays
//! on the GPU, so the frost is a tint with edge lighting, never a screen copy.
use super::{Design, Line};
use crate::draw::{mix, rect, Canvas, Icon, Rect};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Pixmap, Point, RadialGradient, Shader,
    SpreadMode, Stroke, Transform,
};

fn stop(at: f32, ink: u32, alpha: u8) -> GradientStop {
    GradientStop::new(
        at,
        Color::from_rgba8((ink >> 16) as u8, (ink >> 8) as u8, ink as u8, alpha),
    )
}

fn gradient(from: (f32, f32), to: (f32, f32), stops: Vec<GradientStop>) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(from.0, from.1),
        Point::from_xy(to.0, to.1),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap()
}

fn surface(c: &mut Canvas, r: Rect, radius: f32, fill: Shader, light: Option<Shader>) {
    let path = c.shape(r, radius).unwrap();
    let transform = Transform::from_scale(c.scale, c.scale);
    let mut paint = Paint {
        shader: fill,
        ..Default::default()
    };
    c.pixels
        .fill_path(&path, &paint, FillRule::Winding, transform, None);
    if let Some(light) = light {
        paint.shader = light;
        c.pixels.stroke_path(
            &path,
            &paint,
            &Stroke {
                width: 1.,
                ..Default::default()
            },
            transform,
            None,
        );
    }
}

fn reflection(r: Rect) -> Shader<'static> {
    // Strongest on the upper left and the opposite lip.
    gradient(
        (r.x, r.y),
        (r.r(), r.b() + r.w * 0.42),
        vec![
            stop(0., 0xffffff, 210),
            stop(0.25, 0xf1f6ff, 74),
            stop(0.52, 0xe4ecff, 28),
            stop(0.8, 0xffffff, 110),
            stop(1., 0xffffff, 48),
        ],
    )
}

fn badge(c: &mut Canvas, r: Rect, accent: u32) {
    let top = mix(accent, 0xffffff, 42);
    // Deepen the accent at the foot of the badge without greying it out.
    let channel = |shift: u32| (accent >> shift & 255u32).saturating_sub(112) << shift;
    let bottom = mix(channel(16) | channel(8) | channel(0), 0x006cb8, 24);
    c.round_alpha(rect(r.x, r.y + 2., r.w, r.h), 0x050819, 16., 65, false);
    surface(
        c,
        r,
        16.,
        gradient(
            (r.x, r.y),
            (r.x + 0.65 * r.w, r.b()),
            vec![
                stop(0., top, 246),
                stop(0.28, accent, 238),
                stop(0.82, mix(bottom, accent, 18), 240),
                stop(1., mix(bottom, accent, 58), 238),
            ],
        ),
        Some(reflection(r)),
    );
    let (x, y) = (r.cx(), r.cy());
    c.icon(Icon::Heart, x, y + 1., 32., mix(bottom, accent, 22));
    c.icon(Icon::Heart, x, y, 32., 0xffffff);
}

pub(super) fn panel(c: &mut Canvas, r: Rect, radius: f32, back: u32, glow: u32) {
    c.style.rounded_controls = true;
    for spread in 1..=4 {
        let d = spread as f32;
        c.round_alpha(
            rect(r.x, r.y + 1., r.w, r.h).inset(-d),
            0x040714,
            radius + d,
            25 / spread,
            false,
        );
    }
    surface(
        c,
        r,
        radius,
        gradient(
            (r.x, r.y),
            (r.x, r.b()),
            vec![
                stop(0., mix(back, 0xe2edff, 30), 202),
                stop(0.14, mix(back, 0xa3b7ea, 20), 209),
                stop(0.72, mix(back, 0x5a6689, 18), 215),
                stop(1., mix(back, 0xb7c9f9, 17), 214),
            ],
        ),
        None,
    );
    let centre = Point::from_xy(r.x + 37., r.y);
    let halo = RadialGradient::new(
        centre,
        centre,
        132.,
        vec![stop(0., glow, 67), stop(1., glow, 0)],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    surface(c, r, radius, halo, None);
    let shine = gradient(
        (r.r() - 112., r.y),
        (r.r(), r.b()),
        vec![
            stop(0., 0xd7e6ff, 0),
            stop(0.55, 0xd7e6ff, 3),
            stop(0.92, 0xd7e6ff, 34),
            stop(1., 0xd7e6ff, 11),
        ],
    );
    surface(c, r, radius, shine, Some(reflection(r)));
}

pub(super) fn card(line: &Line, design: &Design, art: Option<&Pixmap>) -> Pixmap {
    // Two pixels per layout unit for sharp type on large or portrait canvases.
    let mut c = Canvas::new(1200, 160, 2.);
    c.style.rounded_controls = true;
    let [accent, title_ink, message_ink, back, glow] = design.colours;
    let title = line.title(design);
    let width = c
        .measure(&title, 23., true)
        .max(c.measure(&line.text, 18., false));
    let w = (width.ceil() + 104.).clamp(224., 590.);
    let r = rect((600. - w) * 0.5, 3., w, 72.);
    let icon = rect(r.x + 12., r.y + 11., 50., 50.);
    panel(&mut c, r, 23., back, glow);
    if let Some(img) = art {
        c.image(img, icon.fit(img.width() as f32 / img.height() as f32));
    } else {
        badge(&mut c, icon, accent);
    }
    let text = |y| rect(r.x + 76., y, w - 98., 26.);
    let single = line.text.is_empty();
    c.fit_text(
        text(if single { 25. } else { 12. }),
        &title,
        23.,
        true,
        title_ink,
    );
    if !single {
        c.fit_text(text(40.), &line.text, 18., false, message_ink);
    }
    c.pixels
}

/// Also show the material while arranging the inactive source. This label
/// only exists in the editor and is independent of any real event.
pub(crate) fn placeholder() -> &'static Pixmap {
    static LABEL: std::sync::OnceLock<Pixmap> = std::sync::OnceLock::new();
    LABEL.get_or_init(|| {
        let mut line = Line::example();
        line.text.clear();
        let mut design = super::Settings::default().design(0);
        design.title = crate::studio::Feed::Alerts.label().into();
        card(&line, &design, None)
    })
}
