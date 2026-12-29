//! Offer a tested configuration without changing a user's draft. Network speed
//! and in-game frame rate cannot be inferred from local hardware.
use crate::{
    outputs::{Group, Outputs, Profile},
    studio::{Studio, TIKTOK},
};

#[derive(Default, Debug, Clone)]
pub struct Hardware {
    pub ram_mb: u64,
    pub cores: usize,
    pub gpu: String,
    pub vram_mb: usize,
    pub encoder: String,
}
impl Hardware {
    pub fn tier(&self) -> usize {
        if self.ram_mb <= 3072 || self.cores <= 4 || self.vram_mb < 1024 || self.encoder.is_empty()
        {
            0
        } else if self.ram_mb >= 7680 && self.vram_mb >= 3072 {
            2
        } else {
            1
        }
    }
}

#[derive(Clone, Debug)]
pub struct Recommendation {
    pub tier: usize,
    pub outputs: Outputs,
    pub sessions: usize,
    pub upload_kbps: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub hardware: Hardware,
    pub suggestion: Option<Recommendation>,
    pub reason: String,
    pub current_passed: bool,
}
impl Report {
    pub fn unavailable(reason: &str) -> Self {
        Self {
            reason: reason.into(),
            ..Default::default()
        }
    }
}

/// Keep all outputs on one GPU. Release a partial set before trying the next
/// adapter, and retain a specific setup error if later cards lack an encoder.
pub fn prepare_outputs<C, E, V>(
    cards: impl IntoIterator<Item = C>,
    mut open_encoders: impl FnMut(&C) -> Option<Vec<E>>,
    mut prepare: impl FnMut(&C, usize, E) -> Result<V, String>,
) -> Result<(C, Vec<V>), String> {
    let mut setup_error = None;
    for card in cards {
        let Some(encoders) = open_encoders(&card) else {
            continue;
        };
        let videos = encoders
            .into_iter()
            .enumerate()
            .map(|(i, enc)| prepare(&card, i, enc))
            .collect::<Result<Vec<_>, _>>();
        match videos {
            Ok(videos) => return Ok((card, videos)),
            Err(error) => setup_error = Some(error),
        }
    }
    Err(setup_error.unwrap_or_else(|| {
        "No compatible hardware encoder for these formats. Try H.264 or fewer outputs in PC check.".into()
    }))
}

/// Keep each service and orientation. If the driver rejects multiple sessions,
/// retry one profile per orientation before reducing the tier. Never deactivate
/// a destination or silently turn portrait into landscape.
pub fn check(
    hardware: Hardware,
    doc: &Studio,
    mut supports: impl FnMut(&[Group]) -> bool,
) -> Report {
    let mut report = Report {
        hardware,
        ..Default::default()
    };
    if report.hardware.encoder.is_empty() {
        report.reason =
            "Windows found no hardware video encoder. Check the graphics driver.".into();
        return report;
    }
    let current = doc.groups();
    if current.len() == 1 || (report.hardware.tier() != 0 && doc.tier != 0) {
        report.current_passed = supports(&current);
    }
    let mut previous: Option<Vec<Group>> = None;
    for tier in (0..=report.hardware.tier()).rev() {
        for shared in [false, true] {
            let mut candidate = doc.clone();
            candidate.tier = tier;
            let out = &mut candidate.outputs;
            let record_vertical = out.local().vertical;
            let record_codec = out.local_codec();
            // If one encoder per canvas is necessary, prefer the lower
            // workload of TikTok's 720p30 profile for matching H.264 outputs.
            let mut shared_site = [None; 2];
            for (_, d) in out.active() {
                let choice = &mut shared_site[d.profile.vertical as usize];
                if d.site == TIKTOK || (d.site == 1 && choice.is_none()) {
                    *choice = Some(d.site);
                }
            }
            for d in &mut out.streams {
                if !d.enabled() {
                    continue;
                }
                let vertical = d.profile.vertical;
                let site = if shared && d.video_codec() == crate::codec::Codec::H264 {
                    shared_site[vertical as usize].unwrap_or(d.site)
                } else {
                    d.site
                };
                d.profile = Profile {
                    vertical,
                    automatic: site == d.site,
                    ..Profile::suggest(site, tier)
                };
            }
            if shared && (doc.full || doc.replay != 0) {
                let matching = out
                    .active()
                    .find(|(_, d)| {
                        d.profile.vertical == record_vertical && d.video_codec() == record_codec
                    })
                    .map(|(i, _)| i);
                out.follow = matching;
            }
            if out.followed().is_none() {
                out.record = Profile {
                    vertical: record_vertical,
                    ..Profile::suggest(0, tier)
                };
            }
            candidate.normalise();
            let groups = candidate.groups();
            if tier == 0 && groups.len() > 1 {
                continue;
            }
            if previous.as_ref() == Some(&groups) {
                continue;
            }
            let passed = if groups == current && (current.len() == 1 || doc.tier != 0) {
                report.current_passed
            } else {
                supports(&groups)
            };
            if passed {
                report.suggestion = Some(Recommendation {
                    tier,
                    sessions: groups.len(),
                    upload_kbps: candidate.upload_kbps(),
                    outputs: candidate.outputs,
                });
                return report;
            }
            previous = Some(groups);
        }
    }
    report.reason = if doc.groups().len() > 1 {
        "No compatible combination found. Try one layout and matching profiles."
    } else {
        "The driver rejected these settings. Update it or close other encoders."
    }
    .into();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_the_full_set_when_a_second_output_fails_gpu_setup() {
        use std::rc::Rc;
        let slot = Rc::new(());
        let mut attempts = Vec::new();
        let (card, videos) = prepare_outputs(
            [0, 1, 2],
            |card| {
                assert_eq!(Rc::strong_count(&slot), 1);
                attempts.push(*card);
                Some(vec!["wide", "vertical"])
            },
            |card, i, format| {
                if *card == 0 && i == 1 {
                    return Err("Scene setup failed".into());
                }
                Ok((*card, format, slot.clone()))
            },
        )
        .unwrap();
        assert_eq!(attempts, [0, 1]);
        assert_eq!(card, 1);
        assert_eq!(videos, [(1, "wide", slot.clone()), (1, "vertical", slot)]);
    }

    #[test]
    fn setup_error_survives_a_later_missing_encoder() {
        let error = prepare_outputs(
            [0, 1],
            |card| (*card == 0).then(|| vec![()]),
            |_, _, _| Err::<(), _>("Scene setup failed".into()),
        )
        .unwrap_err();
        assert_eq!(error, "Scene setup failed");
    }

    fn hardware() -> Hardware {
        Hardware {
            ram_mb: 16000,
            cores: 8,
            vram_mb: 4096,
            gpu: "Card".into(),
            encoder: "Hardware H264".into(),
        }
    }
    #[test]
    fn recommends_without_modifying_selections_or_routes() {
        let mut doc = Studio::default();
        doc.tier = 2;
        doc.outputs.example();
        doc.normalise();
        let before = doc.outputs.clone();
        let report = check(hardware(), &doc, |g| g.len() <= 2);
        let p = report.suggestion.unwrap();
        assert_eq!(doc.outputs, before);
        assert!(!report.current_passed);
        assert_eq!(p.sessions, 2);
        assert_eq!(p.tier, 2);
        assert_eq!(p.outputs.streams[0].profile.kbps, 6000);
        assert_eq!(p.outputs.streams[2].profile.kbps, 12000);
        assert!(p.outputs.streams[2].profile.vertical);
        assert_eq!(p.upload_kbps, 24480);
    }
    #[test]
    fn fallback_checks_caps_and_unavailable_is_honest() {
        let doc = Studio::default();
        let report = check(hardware(), &doc, |g| g[0].quality.height <= 1080);
        assert_eq!(report.suggestion.unwrap().tier, 1);
        assert!(check(hardware(), &doc, |_| false).suggestion.is_none());
        assert!(check(Hardware::default(), &doc, |_| panic!())
            .suggestion
            .is_none());
        let mut pc = hardware();
        pc.cores = 4;
        assert_eq!(check(pc, &doc, |_| true).suggestion.unwrap().tier, 0);
    }
    #[test]
    fn does_not_propose_two_encoders_on_potato() {
        let mut doc = Studio::default();
        doc.outputs.example();
        let mut pc = hardware();
        pc.vram_mb = 128;
        assert!(check(pc.clone(), &doc, |_| panic!()).suggestion.is_none());
        doc.outputs.wide_only();
        assert_eq!(
            check(pc, &doc, |g| g.len() == 1)
                .suggestion
                .unwrap()
                .sessions,
            1
        );
    }
}
