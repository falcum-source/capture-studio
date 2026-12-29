//! One destination per page. Keep service and credentials together above
//! the encoder controls, with a consistent tab order at either window size.
use super::*;
use crate::{
    codec::Codec,
    outputs::{Profile, RESOLUTIONS},
};

impl View<'_> {
    pub(super) fn resolutions(&mut self, r: Rect, lines: u32, twitch: bool) {
        let labels = ["720p", "936p", "1080p", "1440p"];
        let count = if twitch { 3 } else { RESOLUTIONS.len() };
        self.segments(
            r,
            &labels[..count],
            RESOLUTIONS.iter().position(|&n| n == lines).unwrap_or(0),
            |i| Action::Resolution(RESOLUTIONS[i]),
        );
    }

    pub(super) fn output_profile(
        &mut self,
        ui: &Editor,
        doc: &Studio,
        slot: usize,
        r: Rect,
    ) -> bool {
        let d = &doc.outputs.streams[slot];
        let p = d.profile;
        let t = ((r.h - 394.) / 136.).clamp(0., 1.);
        let y = |small: f32, large: f32| r.y + small + (large - small) * t;
        let gap = 16. + 8. * t;
        let col = (r.w - gap) / 2.;
        let right = r.x + col + gap;
        let h = 36. + 6. * t;
        let head = y(19., 26.);
        self.button(
            rect(r.x, head - 18., 112., 36.),
            Some(Icon::Back),
            "Outputs",
            Action::Open(Page::Output),
            false,
        );
        if d.site == 0 {
            self.c
                .text(r.x + 130., head, "Add output", 17., true, WHITE);
            self.choose_service(rect(r.x, r.y + 54., r.w, r.h - 72.), p.vertical);
            return false;
        }
        self.c.text(
            r.x + 130.,
            head,
            &format!("Output {}", slot + 1),
            17.,
            true,
            WHITE,
        );
        self.c.right(r.r(), head, &p.label(), 13., false, ACCENT);
        self.segments(
            rect(r.x, y(44., 64.), r.w, h),
            &["Twitch", "YouTube", "Custom RTMP"],
            d.site - 1,
            |i| Action::Site(i + 1),
        );
        let key_x = if d.site == 3 { right } else { r.x };
        let key_y = y(95., 130.);
        let field_y = y(108., 146.);
        if d.site == 3 {
            self.c
                .text(r.x, key_y, "Server URL without key", 13., true, MUTED);
            self.field(rect(r.x, field_y, col, h), Field::Server);
        }
        self.c.text(key_x, key_y, "Stream key", 13., true, MUTED);
        if ui.doc.outputs.streams[slot].credential(slot) == d.credential(slot) {
            self.c
                .right(r.r(), key_y, "Leave blank to keep", 13., false, MUTED);
        }
        self.field(rect(key_x, field_y, r.r() - key_x, h), Field::Key);

        self.c.fill(rect(r.x, y(155., 209.), r.w, 1.), BORDER);
        let video_y = y(178., 240.);
        self.c
            .text(r.x, video_y, "Video settings", 16., true, WHITE);
        self.button(
            rect(r.r() - 130., video_y - 17., 130., 34.),
            None,
            "Use defaults",
            Action::Automatic,
            false,
        );
        let suggested = (d.site == 2).then(|| p.youtube_kbps(d.codec));
        if d.site == 1 {
            let motion = Profile::twitch_motion(doc.tier, p.vertical);
            let detail = Profile::twitch_detail(doc.tier, p.vertical);
            self.button(
                rect(r.r() - 396., video_y - 17., 120., 34.),
                None,
                "Sharp text",
                Action::TwitchDetail,
                p.quality(doc.tier) == detail.quality(doc.tier),
            );
            self.button(
                rect(r.r() - 268., video_y - 17., 130., 34.),
                None,
                "Fast motion",
                Action::TwitchMotion,
                p.quality(doc.tier) == motion.quality(doc.tier),
            );
        } else if let Some(rate) = suggested.filter(|&n| n != p.kbps) {
            self.button(
                rect(r.r() - 286., video_y - 17., 148., 34.),
                None,
                &format!("Use {} Mbps", rate / 1000),
                Action::SuggestedBitrate,
                false,
            );
        }
        let first = y(204., 278.);
        let second = y(266., 359.);
        let offset = 12. + 5. * t;
        self.c.text(r.x, first, "Canvas", 13., true, MUTED);
        self.segments(
            rect(r.x, first + offset, col, h),
            &["Wide 16:9", "Vertical 9:16"],
            p.vertical as usize,
            |i| Action::Orientation(i == 1),
        );
        self.c.text(right, first, "Video codec", 13., true, MUTED);
        if d.site == 2 {
            let codecs = [Codec::H264, Codec::Hevc, Codec::Av1];
            self.segments(
                rect(right, first + offset, col, h),
                &codecs.map(Codec::label),
                codecs.iter().position(|v| *v == d.codec).unwrap_or(0),
                |i| Action::Codec(codecs[i]),
            );
        } else {
            self.c
                .text(right, first + offset + h / 2., "H.264", 14., true, WHITE);
        }
        self.c.text(r.x, second, "Resolution", 13., true, MUTED);
        self.resolutions(rect(r.x, second + offset, col, h), p.lines, d.site == 1);
        self.c.text(right, second, "Frame rate", 13., true, MUTED);
        self.segments(
            rect(right, second + offset, col, h),
            &["30 fps", "60 fps"],
            (p.fps == 60) as usize,
            |i| Action::Fps(30 + 30 * i as u32),
        );

        let rate_label = y(330., 440.);
        let rate_y = rate_label + offset;
        self.c
            .text(r.x, rate_label, "Video bitrate (kbps)", 13., true, MUTED);
        let hint = if d.site == 1 {
            "Max 6,000"
        } else if suggested == Some(p.kbps) {
            "Suggested"
        } else {
            "500–50,000"
        };
        self.c.right(r.x + col, rate_label, hint, 13., false, MUTED);
        self.button(
            rect(r.x, rate_y, 42., h),
            None,
            "−",
            Action::Bitrate(-1000),
            false,
        );
        self.field(rect(r.x + 50., rate_y, col - 100., h), Field::Bitrate);
        self.button(
            rect(r.x + col - 42., rate_y, 42., h),
            None,
            "+",
            Action::Bitrate(1000),
            false,
        );
        let presets = [0, 10, 30, 60];
        self.c.text(
            right,
            rate_label,
            "Stream delay (seconds)",
            13.,
            true,
            MUTED,
        );
        self.c.right(r.r(), rate_label, "0–600", 13., false, MUTED);
        self.field(rect(right, rate_y, 72., h), Field::StreamDelay);
        self.segments(
            rect(right + 80., rate_y, col - 80., h),
            &["Off", "10", "30", "60"],
            presets
                .iter()
                .position(|&s| s == d.delay_seconds)
                .unwrap_or(presets.len()),
            |i| Action::StreamDelay(presets[i]),
        );
        true
    }
}
