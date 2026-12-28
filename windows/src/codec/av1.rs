//! Low-overhead AV1 OBU framing, adapted from Destinova's wmf_frame_headers.h.
//! Each MFT sample is one temporal unit. The av1C record and the coded frames
//! both use size-delimited OBUs, even when a driver omits the final size.
use super::{Frame, MAX_CONFIG, MAX_SAMPLE};

pub(super) fn sequence(frame: &mut Frame, data: &[u8]) -> bool {
    if data.len() >= 4 && data[0] == 0x81 {
        frame.config.clear();
        frame.config.extend_from_slice(data);
        true
    } else {
        parse(frame, data).is_some() && !frame.config.is_empty()
    }
}

struct Obu<'a> {
    header: &'a [u8],
    data: &'a [u8],
}

impl<'a> Obu<'a> {
    fn read(input: &mut &'a [u8]) -> Option<Self> {
        let header = *input.first()?;
        if header & 0x81 != 0 {
            return None;
        }
        let bytes = 1 + usize::from(header & 4 != 0);
        let prefix = input.get(..bytes)?;
        *input = &input[bytes..];
        let size = if header & 2 != 0 {
            let mut size = 0u64;
            for shift in (0..56).step_by(7) {
                let (&b, rest) = input.split_first()?;
                *input = rest;
                size |= ((b & 127) as u64) << shift;
                if b < 128 {
                    break;
                }
                if shift == 49 {
                    return None;
                }
            }
            usize::try_from(size).ok()?
        } else {
            input.len()
        };
        let data = input.get(..size)?;
        *input = &input[size..];
        Some(Self {
            header: prefix,
            data,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.header[0] | 2);
        out.extend_from_slice(&self.header[1..]);
        let mut size = self.data.len();
        while size > 127 {
            out.push(size as u8 | 128);
            size >>= 7;
        }
        out.push(size as u8);
        out.extend_from_slice(self.data);
    }
}

pub(super) fn parse(frame: &mut Frame, mut input: &[u8]) -> Option<()> {
    frame.sample.clear();
    frame.key = false;
    let mut sequence = None;
    let mut picture = false;
    while !input.is_empty() {
        let obu = Obu::read(&mut input)?;
        match (obu.header[0] >> 3) & 15 {
            1 if !picture => {
                if obu.data.len() + 10 > MAX_CONFIG {
                    return None;
                }
                sequence = Some(obu);
                continue;
            }
            3 | 6 if !picture => {
                // show_existing_frame = 0 and frame_type = KEY_FRAME.
                frame.key = obu.data.first()? & 0xe0 == 0;
                picture = true;
            }
            2 | 7 | 8 | 15 => continue, // delimiters, redundant headers, tile lists and padding
            _ => {}
        }
        obu.write(&mut frame.sample);
    }
    // A truncated OBU must not poison the cached sequence header.
    if let Some(seq) = sequence {
        let header = configuration(seq.data)?;
        frame.config.clear();
        frame.config.extend_from_slice(&header);
        seq.write(&mut frame.config);
    }
    if !picture {
        frame.sample.clear();
    } else if frame.key {
        // Repeat the sequence in sync samples for receivers starting mid-GOP.
        // Leave the common inter-frame path with just the one copy above.
        let seq = frame.config.get(4..).unwrap_or_default();
        if !seq.is_empty() {
            frame.sample.splice(..0, seq.iter().copied());
        }
    }
    (frame.sample.len() <= MAX_SAMPLE).then_some(())
}

struct Bits<'a>(&'a [u8], usize);
impl Bits<'_> {
    fn read(&mut self, n: usize) -> Option<u8> {
        let mut value = 0;
        for _ in 0..n {
            value = (value << 1) | ((self.0.get(self.1 / 8)? >> (7 - self.1 % 8)) & 1);
            self.1 += 1;
        }
        Some(value)
    }
}

// AV1CodecConfigurationRecord (AV1-ISOBMFF §2.3). The Media Foundation
// input is NV12 and the encoder is configured for Main 4:2:0 8-bit. Use the
// actual operating point's level and tier, including streams with timing info.
fn configuration(data: &[u8]) -> Option<[u8; 4]> {
    let mut bits = Bits(data, 0);
    if bits.read(5)? != 0 {
        // profile 0, moving pictures, full sequence header
        return None;
    }
    if bits.read(1)? != 0 {
        bits.1 += 64;
        if bits.read(1)? != 0 {
            // num_ticks_per_picture_minus_1 (uvlc)
            let mut zeros = 0;
            while bits.read(1)? == 0 {
                zeros += 1;
                if zeros > 31 {
                    return None;
                }
            }
            bits.1 += zeros;
        }
        if bits.read(1)? != 0 {
            bits.1 += 47; // decoder_model_info
        }
    }
    bits.1 += 1 + 5 + 12; // initial display delay flag, op count, first op idc
    let level = bits.read(5)?;
    let tier = if level > 7 { bits.read(1)? } else { 0 };
    Some([0x81, level, (tier << 7) | 0x0c, 0])
}
