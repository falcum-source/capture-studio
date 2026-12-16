// The Windows WebRTC plugin is a separate DLL. Build just these two
// allocation-free kernels as an object, with no Rust runtime dependency.
#![no_std]

/// # Safety
/// Caller supplies separate arrays of n stereo samples, with exclusive
/// access to the accumulator. These are sample counts, not frame counts.
#[no_mangle]
pub unsafe extern "C" fn loopback_add(mix: *mut i32, input: *const i16, n: usize) {
    let dst = core::slice::from_raw_parts_mut(mix, n);
    let src = core::slice::from_raw_parts(input, n);
    for (out, sample) in dst.iter_mut().zip(src) {
        *out = out.wrapping_add(*sample as i32);
    }
}

/// # Safety
/// The n accumulated samples and n writable output samples must be disjoint.
#[no_mangle]
pub unsafe extern "C" fn loopback_finish(mix: *const i32, output: *mut i16, n: usize) {
    let src = core::slice::from_raw_parts(mix, n);
    let dst = core::slice::from_raw_parts_mut(output, n);
    for (out, sample) in dst.iter_mut().zip(src) {
        *out = (*sample).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
}
