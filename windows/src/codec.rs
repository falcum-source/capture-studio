//! Media Foundation output to decoder configuration and coded frames.
//! Encoded video is packetised once before fanout, even for multiple sinks.
mod av1;
mod hevc;

use crate::{media::Avc, outputs::Group};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }

    pub fn labels(groups: &[Group]) -> String {
        [Self::H264, Self::Hevc, Self::Av1]
            .into_iter()
            .filter(|&codec| groups.iter().any(|g| g.codec == codec))
            .map(Self::label)
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

// Matches the configuration queue budget and the largest MFT access unit.
const MAX_CONFIG: usize = 8192;
const MAX_SAMPLE: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Frame {
    config: Vec<u8>,
    sample: Vec<u8>,
    key: bool,
}

enum Parser {
    H264(Avc),
    Hevc(hevc::Hevc),
    Av1(Frame),
}

pub struct Bitstream(Parser);

impl Bitstream {
    pub fn new(codec: Codec) -> Self {
        Self(match codec {
            Codec::H264 => Parser::H264(Avc::default()),
            Codec::Hevc => Parser::Hevc(Default::default()),
            Codec::Av1 => Parser::Av1(Default::default()),
        })
    }

    pub fn codec(&self) -> Codec {
        match self.0 {
            Parser::H264(_) => Codec::H264,
            Parser::Hevc(_) => Codec::Hevc,
            Parser::Av1(_) => Codec::Av1,
        }
    }

    pub fn sequence(&mut self, data: &[u8]) -> bool {
        if data.is_empty() || data.len() > MAX_CONFIG {
            return false;
        }
        match &mut self.0 {
            Parser::H264(avc) => avc.sequence(data),
            Parser::Hevc(h) => h.sequence(data),
            Parser::Av1(a) => av1::sequence(a, data),
        }
    }

    pub fn parse(&mut self, data: &[u8]) -> bool {
        if data.is_empty() || data.len() > MAX_SAMPLE {
            return false;
        }
        match &mut self.0 {
            Parser::H264(avc) => avc.parse(data),
            Parser::Hevc(h) => h.parse(data),
            Parser::Av1(a) => av1::parse(a, data).is_some(),
        }
    }

    pub fn config(&self) -> &[u8] {
        match &self.0 {
            Parser::H264(avc) => &avc.config,
            Parser::Hevc(h) => &h.frame.config,
            Parser::Av1(a) => &a.config,
        }
    }

    pub fn sample(&self) -> (&[u8], bool) {
        match &self.0 {
            Parser::H264(avc) => (&avc.sample, avc.key),
            Parser::Hevc(h) => (&h.frame.sample, h.frame.key),
            Parser::Av1(a) => (&a.sample, a.key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Real 128x72 black frames from libaom-av1 and libx265 (no B-frames).
    const AV1: &[u8] = &[
        0x12, 0x00, 0x0a, 0x0a, 0x00, 0x00, 0x00, 0x03, 0x37, 0xf8, 0xe6, 0xd7, 0xc8, 0x02, 0x32,
        0x10, 0x10, 0x00, 0x84, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0xeb, 0xc7, 0x11, 0x45,
        0x7e, 0x20,
    ];
    const HEVC: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x01, 0x60, 0x00, 0x00, 0x03,
        0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c, 0xba, 0x02, 0x40, 0x00, 0x00,
        0x00, 0x01, 0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03,
        0x00, 0x00, 0x03, 0x00, 0x3c, 0xa0, 0x10, 0x20, 0x51, 0xf2, 0xe5, 0xba, 0x4a, 0x4c, 0x2f,
        0x01, 0x68, 0x08, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x01, 0xe0, 0x40, 0x00,
        0x00, 0x00, 0x01, 0x44, 0x01, 0xc0, 0x73, 0xc1, 0x89, 0x00, 0x00, 0x01, 0x28, 0x01, 0xac,
        0x29, 0x64, 0x73, 0x80, 0x11, 0x4f, 0xfd, 0xdd, 0x69, 0x87, 0x46, 0x80, 0x0a, 0xfc, 0xa8,
        0xad, 0x1a, 0xbb, 0x16, 0xa1, 0xba,
    ];

    #[test]
    fn av1_rejoins_at_keyframes_and_validates_every_obu() {
        let mut b = Bitstream::new(Codec::Av1);
        assert!(b.parse(AV1));
        assert_eq!(&b.config()[..4], &[0x81, 0, 0x0c, 0]);
        assert_eq!(&b.config()[4..], &AV1[2..14]);
        assert_eq!(b.sample(), (&AV1[2..], true));
        let config = b.config().to_owned();
        assert!(!b.parse(&[0x0a, 4, 0, 0, 0, 0x64, 0x32, 1, 0, 0x12, 0x80]));
        assert!(!b.parse(&[0x32, 9, 0x10]));
        assert!(!b.parse(&[0x1c]));
        assert_eq!(b.config(), config);
        // Extension byte, omitted size, inter frame.
        assert!(b.parse(&[0x1c, 0, 0x20]));
        assert_eq!(b.sample(), ([0x1e, 0, 1, 0x20].as_slice(), false));
        assert!(b.parse(&AV1[14..]));
        assert_eq!(b.sample(), (&AV1[2..], true));
    }

    #[test]
    fn hevc_uses_sps_profile_and_complete_parameter_arrays() {
        let mut b = Bitstream::new(Codec::Hevc);
        assert!(b.parse(HEVC));
        let config = b.config().to_owned();
        assert_eq!(
            &config[..23],
            &[
                1, 1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 60, 0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0,
                0, 15, 3
            ]
        );
        let mut arrays = &config[23..];
        for (i, set) in [&HEVC[4..28], &HEVC[32..74], &HEVC[78..84]]
            .iter()
            .enumerate()
        {
            assert_eq!(&arrays[..5], &[0xa0 + i as u8, 0, 1, 0, set.len() as u8]);
            assert_eq!(&arrays[5..5 + set.len()], *set);
            arrays = &arrays[5 + set.len()..];
        }
        assert!(arrays.is_empty());
        let (key, is_key) = b.sample();
        assert!(is_key);
        assert_eq!(&key[..4], &[0, 0, 0, 24]);
        assert_eq!(&key[4..], &HEVC[87..]);
        let key = key.to_owned();
        assert!(b.parse(&[0, 0, 0, 3, 2, 1, 128]));
        assert_eq!(b.sample(), ([0, 0, 0, 3, 2, 1, 128].as_slice(), false));
        assert!(b.parse(&key));
        assert_eq!(b.sample(), (key.as_slice(), true));
        assert_eq!(b.config(), config);
        assert!(!b.parse(&[0, 0, 0, 3, 2, 1]));
        assert!(!b.parse(&[0, 0, 1, 0x42, 1, 0xff, 0, 0, 1, 0x44]));
        assert!(b.parse(&HEVC[74..]));
        assert_eq!(b.config(), config);
    }

    #[test]
    fn separate_mft_headers_and_decoder_records_agree_with_inline_headers() {
        for (codec, data, split) in [(Codec::Av1, AV1, 14), (Codec::Hevc, HEVC, 84)] {
            let mut in_band = Bitstream::new(codec);
            assert!(in_band.parse(data));
            for header in [&data[..split], in_band.config()] {
                let mut out_of_band = Bitstream::new(codec);
                assert!(out_of_band.sequence(header));
                assert!(out_of_band.parse(&data[split..]));
                assert_eq!(out_of_band.config(), in_band.config());
                assert_eq!(out_of_band.sample(), in_band.sample());
            }
        }
    }

    #[test]
    #[ignore = "requires FFmpeg with Enhanced FLV support"]
    fn ffmpeg_decodes_enhanced_video_tags() {
        use crate::{media::Kind, rtmp::video_header};
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let hevc_delta: &[u8] = &[
            0, 0, 0, 1, 2, 1, 0xd0, 9, 0x78, 0x81, 0x4b, 0x4b, 0x9e, 0x88, 0x2b, 0x20, 0x21, 0x60,
        ];
        let av1_delta: &[u8] = &[
            0x12, 0, 0x32, 0x12, 0x30, 3, 0x80, 0x80, 0, 0, 0x46, 0x8a, 0x20, 0, 0, 0x90, 0, 8, 0,
            0x9f, 0xfe, 0xd8,
        ];
        for (codec, sample, delta) in [
            (Codec::Hevc, HEVC, hevc_delta),
            (Codec::Av1, AV1, av1_delta),
        ] {
            let mut stream = Bitstream::new(codec);
            assert!(stream.parse(sample));
            let mut flv = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
            let mut append = |kind, data: &[u8], ms| {
                let size = (5 + data.len()) as u32;
                flv.push(9);
                flv.extend_from_slice(&size.to_be_bytes()[1..]);
                flv.extend_from_slice(&[0, 0, ms, 0, 0, 0, 0]);
                flv.extend_from_slice(&video_header(codec, kind));
                flv.extend_from_slice(data);
                flv.extend_from_slice(&(size + 11).to_be_bytes());
            };
            append(Kind::Config, stream.config(), 0);
            append(Kind::Key, stream.sample().0, 0);
            assert!(stream.parse(delta));
            assert!(!stream.sample().1);
            append(Kind::Video, stream.sample().0, 17);
            let mut decoder = Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-xerror",
                    "-f",
                    "flv",
                    "-i",
                    "pipe:0",
                    "-fps_mode",
                    "passthrough",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "yuv420p",
                    "pipe:1",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            decoder.stdin.take().unwrap().write_all(&flv).unwrap();
            let out = decoder.wait_with_output().unwrap();
            assert!(out.status.success());
            assert_eq!(out.stdout.len(), 2 * 128 * 72 * 3 / 2);
        }
    }
}
