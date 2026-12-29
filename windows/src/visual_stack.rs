//! Layer ordering for DirectComposition preview and D3D11 video output.
//! Keep both paths testable without a window or a screen capture.
use capture_studio::{editor::Artwork, studio::MAX_LAYERS};

/// One reader may supply several layers, but not every output uses them.
/// A pending change remains on the encoder until it submits a fresh frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct ChangedLayers(u32);

const _: () = assert!(MAX_LAYERS <= u32::BITS as usize);

impl ChangedLayers {
    pub fn mark(&mut self, layers: &[usize]) {
        for &i in layers {
            self.0 |= 1 << i;
        }
    }

    pub fn affects(self, artwork: &[Artwork]) -> bool {
        self.0 != 0
            && artwork
                .iter()
                .any(|layer| matches!(layer, Artwork::Video(i, ..) if self.0 & (1 << i) != 0))
    }
}

/// One full desktop or window can use the detail filter. Keep transforms
/// and small insets on the regular compositor. Never sample outside a crop.
pub(crate) fn detail_size(
    input: [i32; 2],
    source: [i32; 4],
    dest: [i32; 4],
    canvas: [u32; 2],
) -> Option<[u32; 2]> {
    let [width, height] = input;
    let [left, top, right, bottom] = dest;
    let (w, h) = (right - left, bottom - top);
    if source != [0, 0, width, height]
        || w < 2
        || h < 2
        || w >= width
        || h >= height
        || width > 4 * w
        || height > 4 * h
        || 2 * ((w * h) as u32) < canvas[0] * canvas[1]
    {
        return None;
    }
    Some([w as u32, h as u32])
}

pub(crate) fn attach<V, E>(
    base: &V,
    foreground: Option<&V>,
    mut add: impl FnMut(&V, bool, Option<&V>) -> Result<(), E>,
) -> Result<(), E> {
    add(base, true, None)?;
    if let Some(top) = foreground {
        // A null reference with TRUE would put the foreground behind video.
        // Anchor it to the actual image or clipped canvas instead.
        add(top, true, Some(base))?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Composition {
    SinglePass,
    Composited,
    WithoutOverlays,
}

/// Drop optional pointer sprites before spending another pass on chat.
/// A rejected pass must never cause us to drop a regular image or mask.
pub(crate) fn compose(
    limit: usize,
    cursors: &[bool],
    live: &[bool],
    extra_passes: impl FnOnce() -> bool,
) -> Composition {
    if cursors.len() <= limit
        || !live.contains(&true)
        || cursors.iter().filter(|&&c| !c).count() <= limit
    {
        Composition::SinglePass
    } else if limit >= 2 && extra_passes() {
        Composition::Composited
    } else {
        Composition::WithoutOverlays
    }
}

pub(crate) struct Pass {
    pub index: usize,
    pub layers: usize,
    pub last: bool,
}

/// The first pass has the full input budget. Subsequent passes reserve
/// slot zero for the previous opaque picture, keeping source order intact.
pub(crate) fn passes(mut remaining: usize, limit: usize) -> impl Iterator<Item = Pass> {
    assert!(limit >= 2);
    (0..).map_while(move |index| {
        if remaining == 0 {
            return None;
        }
        let layers = remaining.min(limit - usize::from(index != 0));
        remaining -= layers;
        Some(Pass {
            index,
            layers,
            last: remaining == 0,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_dominant_uncropped_downscale_needs_a_detail_pass() {
        let output = [1664, 936];
        let dest = [0, 0, 1664, 936];
        let size = [2560, 1440];
        let src = [0, 0, 2560, 1440];
        assert_eq!(detail_size(size, src, dest, output), Some(output));
        assert_eq!(detail_size(size, [0, 0, 2559, 1440], dest, output), None);
        assert_eq!(detail_size(size, src, [20, 20, 420, 260], output), None);
        assert_eq!(detail_size([1664, 936], dest, dest, output), None);
        assert_eq!(
            detail_size([1280, 720], [0, 0, 1280, 720], dest, output),
            None
        );
        assert_eq!(detail_size(size, src, [0, 0, 4, 2], [4, 2]), None);
    }

    #[test]
    fn fitted_game_windows_follow_the_encoded_canvas_without_sampling_a_crop() {
        use capture_studio::{draw::rect, studio::Placement};
        let output = [1664, 936];
        let canvas = rect(0., 0., 1664., 936.);
        let filter = |w: i32, h: i32, placement: Placement| {
            let frame = placement.video_frame(canvas, w as f32 / h as f32);
            let (src, dst) = frame.video_rects(canvas, w, h);
            detail_size([w, h], src, dst, output)
        };
        assert_eq!(filter(1920, 1080, Placement::FIT), Some(output));
        assert_eq!(filter(2560, 1440, Placement::FIT), Some(output));
        // Odd-sized RGB inputs can still produce an even NV12 destination.
        assert_eq!(filter(1919, 1079, Placement::FIT), Some(output));
        assert_eq!(filter(3440, 1440, Placement::FIT), Some([1664, 696]));
        assert_eq!(filter(1080, 1920, Placement::FIT), None);
        assert_eq!(filter(1280, 720, Placement::FIT), None);
        let mut cropped = Placement::FIT;
        cropped.width = 1.;
        cropped.crop.left = 0.125;
        assert_eq!(filter(1920, 1080, cropped), None);
    }

    #[test]
    fn a_reader_only_invalidates_canvases_that_use_its_layers() {
        use capture_studio::studio::Placement;
        let video = |i| Artwork::Video(i, Placement::FIT, Default::default());
        let wide = [video(0), video(3)];
        let tall = [video(MAX_LAYERS - 1)];
        let mut changes = ChangedLayers::default();
        assert!(!changes.affects(&wide));
        changes.mark(&[1, 3]);
        assert!(changes.affects(&wide));
        assert!(!changes.affects(&tall));
        changes.mark(&[0, MAX_LAYERS - 1]);
        assert!(changes.affects(&wide) && changes.affects(&tall));
        assert!(!changes.affects(&[]));
    }

    #[test]
    fn game_camera_and_chat_fit_a_two_input_processor_in_order() {
        let mut layers = ["game", "camera", "chat"].into_iter();
        let mut picture = Vec::new();
        for pass in passes(3, 2) {
            picture.extend(layers.by_ref().take(pass.layers));
            if pass.last {
                assert_eq!(picture, ["game", "camera", "chat"]);
            } else {
                assert_eq!(picture, ["game", "camera"]);
            }
        }
        for limit in 2..=8 {
            for count in 1..=16 {
                let mut total = 0;
                for pass in passes(count, limit) {
                    assert!(pass.layers > 0);
                    assert!(pass.layers + usize::from(pass.index > 0) <= limit);
                    total += pass.layers;
                    assert_eq!(pass.last, total == count);
                }
                assert_eq!(total, count);
            }
        }
    }

    #[test]
    fn only_a_real_layer_overflow_uses_the_extra_pass_and_failure_preserves_capture() {
        use Composition::*;
        let chat = [false, false, true];
        let no_cursor = [false; 3];
        assert_eq!(compose(3, &no_cursor, &chat, || panic!()), SinglePass);
        assert_eq!(
            compose(2, &[false, true, false], &chat, || panic!()),
            SinglePass
        );
        assert_eq!(compose(2, &no_cursor, &chat, || true), Composited);
        assert_eq!(compose(2, &no_cursor, &chat, || false), WithoutOverlays);
        assert_eq!(compose(1, &no_cursor, &chat, || panic!()), WithoutOverlays);
        assert_eq!(compose(2, &no_cursor, &[false; 3], || panic!()), SinglePass);
    }

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    enum Layer {
        Wide,
        WidePanel,
        Tall,
        TallPanel,
        Picture,
        Cursor,
    }

    // IDCompositionVisual::AddVisual with TRUE and no reference inserts at
    // the bottom. With a sibling, TRUE inserts immediately above that sibling.
    // https://learn.microsoft.com/windows/win32/api/dcomp/nf-dcomp-idcompositionvisual-addvisual
    fn insert(
        layers: &mut Vec<Layer>,
        child: &Layer,
        above: bool,
        reference: Option<&Layer>,
    ) -> Result<(), ()> {
        let index = match reference {
            Some(r) => layers.iter().position(|v| v == r).ok_or(())? + usize::from(above),
            None if above => 0,
            None => layers.len(),
        };
        layers.insert(index, *child);
        Ok(())
    }

    #[test]
    fn menus_and_settings_are_in_front_of_each_live_canvas() {
        use Layer::*;
        let mut root = Vec::new();
        for (video, panel) in [(Wide, WidePanel), (Tall, TallPanel)] {
            attach(&video, Some(&panel), |v, above, r| {
                insert(&mut root, v, above, r)
            })
            .unwrap();
        }
        assert_eq!(root, [Tall, TallPanel, Wide, WidePanel]);
        root.clear();
        attach(&Wide, None, |v, above, r| insert(&mut root, v, above, r)).unwrap();
        assert_eq!(root, [Wide]);
        let mut cursor_group = Vec::new();
        attach(&Picture, Some(&Cursor), |v, above, r| {
            insert(&mut cursor_group, v, above, r)
        })
        .unwrap();
        assert_eq!(cursor_group, [Picture, Cursor]);
    }
}
