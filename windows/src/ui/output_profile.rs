//! One destination per page. Keep service and credentials together above
//! the encoder controls, with a consistent tab order at either window size.
use super::{multistream::SERVICES, *};
use crate::{
    codec::Codec,
    outputs::{limited_profile, Profile, RESOLUTIONS},
};

impl View<'_> {
    fn tiktok_help(&mut self, r: Rect) {
        self.button(
            rect(r.x, r.y, 112., 36.),
            Some(Icon::Back),
            "Back",
            Action::TikTokHelp,
            false,
        );
        self.c.text(
            r.x + 130.,
            r.y + 18.,
            "No TikTok stream key?",
            17.,
            true,
            WHITE,
        );
        let gap = 12.;
        let h = (r.h - 108. - 2. * gap) / 3.;
        for (i, (heading, first, second)) in [
            (
                "Check LIVE Center first",
                "Sign in on TikTok’s website and look for streaming software.",
                "Direct streaming needs both a server URL and a stream key.",
            ),
            (
                "Only see LIVE Studio?",
                "TikTok grants access separately for each app. A partner app may",
                "offer sign-in for your account. That access stays in that app.",
            ),
            (
                "Using Restream or another relay?",
                "Link TikTok there first. Use the relay’s server URL and key.",
                "Custom RTMP clears both fields and keeps your video settings.",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let row = rect(r.x, r.y + 50. + i as f32 * (h + gap), r.w, h);
            self.c.round(row, CARD, 10.);
            for (offset, line) in [heading, first, second].into_iter().enumerate() {
                let title = offset == 0;
                self.c.fit_text(
                    rect(
                        row.x + 14.,
                        row.cy() - 34. + 22. * offset as f32,
                        row.w - 28.,
                        24.,
                    ),
                    line,
                    if title { 15. } else { 13.5 },
                    title,
                    if title { WHITE } else { MUTED },
                );
            }
        }
        self.button(
            rect(r.x, r.b() - 40., 164., 40.),
            None,
            "Open LIVE Center",
            Action::OpenTikTokLiveCenter,
            true,
        );
        self.button(
            rect(r.r() - 180., r.b() - 40., 180., 40.),
            None,
            "Use Custom RTMP",
            Action::Site(3),
            false,
        );
    }

    pub(super) fn resolutions(&mut self, r: Rect, lines: u32, limited: bool) {
        let labels = ["720p", "936p", "1080p", "1440p"];
        let count = if limited { 3 } else { RESOLUTIONS.len() };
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
        if ui.tiktok_help && d.site == TIKTOK && ui.live.is_none() {
            self.tiktok_help(r);
            return false;
        }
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
        if d.site == TIKTOK && ui.live.is_none() {
            self.button(
                rect(r.x + 124., head - 18., 158., 36.),
                None,
                "Open LIVE Center",
                Action::OpenTikTokLiveCenter,
                false,
            );
            self.button(
                rect(r.x, r.b(), 160., 42.),
                None,
                "No TikTok key?",
                Action::TikTokHelp,
                false,
            );
        } else {
            self.c.text(
                r.x + 130.,
                head,
                &format!("Output {}", slot + 1),
                17.,
                true,
                WHITE,
            );
        }
        self.c.right(r.r(), head, &p.label(), 13., false, ACCENT);
        self.segments(
            rect(r.x, y(44., 64.), r.w, h),
            &SERVICES.map(|(_, name, _)| name),
            SERVICES
                .iter()
                .position(|&(site, _, _)| site == d.site)
                .unwrap_or(SERVICES.len()),
            |i| Action::Site(SERVICES[i].0),
        );
        let key_x = if d.needs_server() { right } else { r.x };
        let key_y = y(95., 130.);
        let field_y = y(108., 146.);
        if d.needs_server() {
            self.c
                .text(r.x, key_y, "Server URL without key", 13., true, MUTED);
            self.field(rect(r.x, field_y, col, h), Field::Server);
        }
        self.c.text(key_x, key_y, "Stream key", 13., true, MUTED);
        let saved = &ui.doc.outputs.streams[slot];
        if saved.credential(slot) == d.credential(slot) && saved.address() == d.address() {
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
        self.resolutions(
            rect(r.x, second + offset, col, h),
            p.lines,
            limited_profile(d.site),
        );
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
        let hint = if limited_profile(d.site) {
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
