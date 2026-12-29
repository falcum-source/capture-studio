//! Decode short cues off the mixer thread. Only bounded 16-bit PCM reaches it.
use super::{Design, Sound};
use std::io::Read;

impl Design {
    pub fn samples(&self) -> Option<Vec<i16>> {
        let gain = self.volume.min(100) as f32 / 100.;
        match &self.sound {
            Sound::Off => None,
            Sound::Chime => Some(
                (0..24000)
                    .map(|i| {
                        let t = i as f32 / 48000.;
                        let wave = |hz: f32, t: f32| {
                            (hz * t * std::f32::consts::TAU).sin()
                                * (t * 80.).min(1.)
                                * (-10. * t).exp()
                        };
                        ((wave(659., t) + wave(988., (t - 0.1).max(0.))) * 9500. * gain) as i16
                    })
                    .collect(),
            ),
            Sound::Wav(path) => {
                let mut bytes = Vec::new();
                let file = std::fs::File::open(path).ok()?;
                if !file.metadata().ok()?.is_file() {
                    return None;
                }
                file.take(5 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                if bytes.len() > 5 * 1024 * 1024 {
                    return None;
                }
                decode(&bytes, gain)
            }
        }
    }
}

fn decode(data: &[u8], gain: f32) -> Option<Vec<i16>> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut format = None;
    while at + 8 <= data.len() {
        let len = u32::from_le_bytes(data.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let chunk = data.get(at + 8..at + 8 + len)?;
        match &data[at..at + 4] {
            b"fmt " => {
                let word = |i: usize| u16::from_le_bytes([chunk[i], chunk[i + 1]]) as usize;
                if chunk.len() < 16 || word(0) != 1 || !matches!(word(2), 1 | 2) || word(14) != 16 {
                    return None;
                }
                let rate = word(4) + word(6) * 65536;
                if !(8000..=192000).contains(&rate) {
                    return None;
                }
                format = Some((rate, word(2) * 2));
            }
            b"data" => {
                let (rate, stride) = format?;
                let frames = chunk.len() / stride;
                if frames == 0 {
                    return None;
                }
                let sample = |i: usize| {
                    let p = i.min(frames - 1) * stride;
                    let read = |p| i16::from_le_bytes([chunk[p], chunk[p + 1]]) as f32;
                    if stride == 4 {
                        (read(p) + read(p + 2)) * 0.5
                    } else {
                        read(p)
                    }
                };
                return Some(
                    (0..(frames * 48000 / rate).min(5 * 48000))
                        .map(|i| {
                            let n = i * rate / 48000;
                            let frac = (i * rate % 48000) as f32 / 48000.;
                            ((sample(n) * (1. - frac) + sample(n + 1) * frac) * gain) as i16
                        })
                        .collect(),
                );
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    None
}

#[derive(Default)]
pub struct Cue {
    mono: Vec<i16>,
    at: usize,
}
impl Cue {
    pub fn playing(&self) -> bool {
        self.at < self.mono.len()
    }

    pub fn start(&mut self, mono: Vec<i16>) {
        self.mono = mono;
        self.at = 0;
    }
    pub fn mix(&mut self, stereo: &mut [i16]) {
        for pair in stereo.as_chunks_mut::<2>().0 {
            let Some(v) = self.mono.get(self.at) else {
                break;
            };
            pair[0] = pair[0].saturating_add(*v);
            pair[1] = pair[1].saturating_add(*v);
            self.at += 1;
        }
    }
}
pub fn wav(samples: &[i16]) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    let size = (samples.len() * 2) as u32;
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(48000u32.to_le_bytes());
    out.extend(96000u32.to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(size.to_le_bytes());
    for x in samples {
        out.extend(x.to_le_bytes());
    }
    out
}
#[test]
fn bounded_cue_and_mix() {
    let long = wav(&vec![1000; 48000 * 6]);
    let samples = decode(&long, 0.5).unwrap();
    assert_eq!(samples.len(), 48000 * 5);
    assert_eq!(samples[0], 500);
    for n in 0..44 {
        assert!(decode(&long[..n], 1.).is_none());
    }
    let mut cue = Cue::default();
    assert!(!cue.playing());
    cue.start(vec![1000, -1000]);
    assert!(cue.playing());
    let mut mix = [32000, 0, -32000, 0, 9, 10];
    cue.mix(&mut mix);
    assert!(!cue.playing());
    assert_eq!(mix, [32767, 1000, -32768, -1000, 9, 10]);
}
