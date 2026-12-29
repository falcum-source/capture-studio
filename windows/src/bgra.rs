//! Convert premultiplied RGBA artwork to the BGRA layout used by Windows.
//! Keep the existing alpha and the premultiplied colour values.

#[inline(always)]
fn reorder(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        // Reverse RGBA to ABGR, then rotate A back to the end. LLVM can
        // shuffle consecutive pixels together, even on unaligned rows.
        *pixel = u32::from_be_bytes(*pixel).rotate_right(8).to_le_bytes();
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
fn shuffle(bytes: &mut [u8]) {
    reorder(bytes);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn wide(bytes: &mut [u8]) {
    reorder(bytes);
}

pub fn swap_red_blue(bytes: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if bytes.len() >= 128 {
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the CPU and OS support the target feature.
            return unsafe { wide(bytes) };
        }
        if std::is_x86_feature_detected!("ssse3") {
            // SAFETY: the CPU supports the target feature.
            return unsafe { shuffle(bytes) };
        }
    }
    reorder(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify(convert: impl Fn(&mut [u8])) {
        let src: Vec<_> = (0..4096u32).map(|i| (i * 73 + i / 17) as u8).collect();
        let mut reference = src.clone();
        let mut result = src.clone();
        for offset in [0, 1, 4, 13, 31] {
            for len in (0..=260).chain([511, 1024, 4004]) {
                let area = offset..offset + len;
                for pixel in reference[area.clone()].as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                convert(&mut result[area.clone()]);
                assert_eq!(result, reference, "offset {offset}, length {len}");
                convert(&mut result[area]);
                assert_eq!(result, src);
                reference.copy_from_slice(&src);
            }
        }
    }

    #[test]
    fn conversion_preserves_green_alpha_and_every_byte_outside_the_region() {
        verify(swap_red_blue);
        verify(reorder);
        #[cfg(target_arch = "x86_64")]
        {
            if std::is_x86_feature_detected!("ssse3") {
                verify(|bytes| unsafe { shuffle(bytes) });
            }
            if std::is_x86_feature_detected!("avx2") {
                verify(|bytes| unsafe { wide(bytes) });
            }
        }
    }
}
