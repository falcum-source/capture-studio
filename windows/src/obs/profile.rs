use super::read_limit;
use crate::{
    outputs::{Profile, RECORDING, RESOLUTIONS},
    studio::Studio,
};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone)]
pub struct ObsProfile {
    pub name: String,
    pub canvas: (u32, u32),
    pub output: (u32, u32),
    pub fps: f32,
    pub kbps: Option<u32>,
}

impl ObsProfile {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = read_limit(path, 1024 * 1024)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "Expected an OBS basic.ini file.")?;
        let mut p = Self::parse(text)?;
        if p.kbps.is_none() {
            if let Some(dir) = path.parent() {
                p.kbps = read_limit(&dir.join("streamEncoder.json"), 256 * 1024)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                    .and_then(|d| d["bitrate"].as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|v| *v > 0);
            }
        }
        Ok(p)
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut map = BTreeMap::new();
        let mut section = "";
        for l in text.trim_start_matches('\u{feff}').lines().take(16384) {
            let l = l.trim();
            if l.starts_with('[') && l.ends_with(']') {
                section = &l[1..l.len() - 1];
                continue;
            }
            if !matches!(section, "General" | "Video" | "SimpleOutput" | "Output") {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                map.insert((section, k.trim()), v.trim());
            }
        }
        let get = |key| map.get(&("Video", key)).copied().unwrap_or("");
        let size = |key| {
            get(key)
                .parse::<u32>()
                .ok()
                .filter(|v| (16..=16384).contains(v))
        };
        let width = size("OutputCX")
            .or_else(|| size("BaseCX"))
            .ok_or("Select a profile’s basic.ini with video dimensions.")?;
        let height = size("OutputCY")
            .or_else(|| size("BaseCY"))
            .ok_or("Missing OBS output height.")?;
        let canvas = (
            size("BaseCX").unwrap_or(width),
            size("BaseCY").unwrap_or(height),
        );
        let fps = match get("FPSType") {
            "2" => {
                get("FPSNum").parse::<f32>().unwrap_or(30.)
                    / get("FPSDen").parse::<f32>().unwrap_or(1.)
            }
            "1" => get("FPSInt").parse::<f32>().unwrap_or(30.),
            _ => get("FPSCommon").parse::<f32>().unwrap_or(30.),
        };
        if !fps.is_finite() || fps <= 0. {
            return Err("Invalid frame rate in OBS profile.".into());
        }
        let kbps = if map
            .get(&("Output", "Mode"))
            .is_some_and(|s| s.eq_ignore_ascii_case("advanced"))
        {
            None
        } else {
            map.get(&("SimpleOutput", "VBitrate"))
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|v| *v > 0)
        };
        let name = map
            .get(&("General", "Name"))
            .copied()
            .unwrap_or("OBS profile")
            .chars()
            .take(80)
            .collect();
        Ok(Self {
            name,
            canvas,
            output: (width, height),
            kbps,
            fps,
        })
    }

    pub fn suggested(&self, doc: &Studio, slot: usize) -> Profile {
        let (w, h) = self.output;
        let short = w.min(h);
        let mut p = Profile {
            // In a tie, keep the previous preference for the larger size.
            lines: RESOLUTIONS
                .into_iter()
                .rev()
                .min_by_key(|n| n.abs_diff(short))
                .unwrap(),
            fps: if self.fps >= 45. { 60 } else { 30 },
            kbps: self.kbps.unwrap_or(doc.outputs.get(slot).kbps),
            vertical: h > w,
            automatic: false,
        };
        let site = if slot == RECORDING {
            0
        } else {
            doc.outputs.streams[slot].site
        };
        p.normalise(site, doc.tier);
        p
    }
}
#[test]
fn import_profile_into_one_output_only() {
    let p=ObsProfile::parse("\u{feff}[General]\r\nName=Vertical\r\n[Video]\nBaseCX=1080\nBaseCY=1920\nOutputCX=1440\nOutputCY=2560\nFPSType=2\nFPSNum=60000\nFPSDen=1001\n[SimpleOutput]\nVBitrate=16000").unwrap();
    let mut doc = Studio::default();
    doc.outputs.example();
    let before = doc.outputs.clone();
    assert_eq!(p.suggested(&doc, 1).kbps, 6000);
    assert_eq!(p.suggested(&doc, 1).lines, 1080);
    let custom = p.suggested(&doc, 0);
    assert!(custom.vertical && custom.fps == 60 && custom.kbps == 16000 && custom.lines == 1440);
    assert_eq!(before, doc.outputs);
    let motion = ObsProfile::parse("[Video]\nOutputCX=1664\nOutputCY=936\nFPSCommon=60").unwrap();
    assert_eq!(motion.suggested(&doc, 1).lines, 936);
    assert!(ObsProfile::parse("[Output]\nMode=Simple").is_err());
}
