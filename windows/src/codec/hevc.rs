//! Convert a Main 8-bit 4:2:0 HEVC hardware stream to hvc1 (ISO/IEC 14496-15).
use super::{Frame, MAX_CONFIG, MAX_SAMPLE};
use crate::media::visit_nals;

#[derive(Default)]
pub(super) struct Hevc {
    pub(super) frame: Frame,
    // Preserve parameter sets across MFT samples and keyframes.
    sets: [Vec<u8>; 3],
}

impl Hevc {
    pub(super) fn sequence(&mut self, data: &[u8]) -> bool {
        if data.len() > 23 && data[0] == 1 && data[21] & 3 == 3 {
            // Some drivers return hvcC directly with 4-byte NAL lengths.
            self.frame.config.clear();
            self.frame.config.extend_from_slice(data);
            true
        } else {
            self.parse(data) && !self.frame.config.is_empty()
        }
    }

    pub(super) fn parse(&mut self, data: &[u8]) -> bool {
        let f = &mut self.frame;
        f.sample.clear();
        f.key = false;
        let mut picture = false;
        let mut pending = [None; 3];
        let valid = visit_nals(data, |unit| {
            if unit.is_empty() {
                return true;
            }
            if unit.len() < 2 || unit[0] & 0x80 != 0 || unit[1] & 7 == 0 {
                return false;
            }
            let kind = (unit[0] >> 1) & 63;
            match kind {
                32..=34 => {
                    if unit.len() > MAX_CONFIG || unit.len() == 2 {
                        return false;
                    }
                    pending[(kind - 32) as usize] = Some(unit);
                }
                35 | 38 => {} // Access unit delimiter and filler data.
                _ => {
                    picture |= kind <= 31;
                    f.key |= (16..=21).contains(&kind); // BLA, IDR or CRA.
                    if f.sample.len() + 4 + unit.len() > MAX_SAMPLE {
                        return false;
                    }
                    f.sample
                        .extend_from_slice(&(unit.len() as u32).to_be_bytes());
                    f.sample.extend_from_slice(unit);
                }
            }
            true
        });
        if !picture {
            f.sample.clear();
        }
        if !valid {
            return false;
        }
        // Commit across the complete sample so a bad trailing NAL cannot
        // change the headers used for the next recovery keyframe.
        if pending.iter().any(Option::is_some) {
            let sets = std::array::from_fn(|i| pending[i].unwrap_or(&self.sets[i]));
            if sets.iter().all(|set| !set.is_empty()) && !configuration(sets, &mut f.config) {
                return false;
            }
            for (dest, update) in self.sets.iter_mut().zip(pending) {
                if let Some(unit) = update {
                    dest.clear();
                    dest.extend_from_slice(unit);
                }
            }
        }
        true
    }
}

fn configuration(sets: [&[u8]; 3], config: &mut Vec<u8>) -> bool {
    if 23 + 3 * 5 + sets.iter().map(|set| set.len()).sum::<usize>() > MAX_CONFIG {
        return false;
    }
    // Read the SPS's temporal nesting byte and general profile_tier_level
    // without emulation prevention bytes. Keep the NALs themselves escaped.
    let mut prefix = [0; 13];
    let mut raw = sets[1][2..].iter().copied();
    let mut zeros = 0;
    for byte in &mut prefix {
        let Some(mut value) = raw.next() else {
            return false;
        };
        if zeros == 2 && value == 3 {
            let Some(next) = raw.next() else { return false };
            value = next;
            zeros = 0;
        }
        zeros = if value == 0 { zeros + 1 } else { 0 };
        *byte = value;
    }
    let layers = ((prefix[0] >> 1) & 7) + 1;
    if layers > 7 {
        return false;
    }
    let temporal = (layers << 3) | ((prefix[0] & 1) << 2) | 3;
    config.clear();
    config.push(1);
    config.extend_from_slice(&prefix[1..]);
    // No spatial segmentation/parallelism constraints, NV12 (4:2:0, 8 bit),
    // unspecified average frame rate, four-byte lengths, three complete arrays.
    config.extend_from_slice(&[0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0, 0, temporal, 3]);
    for (kind, set) in (32..=34).zip(sets) {
        config.extend_from_slice(&[0x80 | kind, 0, 1]);
        config.extend_from_slice(&(set.len() as u16).to_be_bytes());
        config.extend_from_slice(set);
    }
    true
}
