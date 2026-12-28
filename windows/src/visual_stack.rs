//! Order a video/foreground pair with DirectComposition's AddVisual semantics.
//! Keep the insertion calls testable without a window or a screen capture.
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

#[cfg(test)]
mod tests {
    use super::*;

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
