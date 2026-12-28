#[test]
fn shell_icon_has_transparent_artwork_at_taskbar_and_explorer_sizes() {
    let file = std::fs::File::open("assets/capture-studio.ico").unwrap();
    let icons = ico::IconDir::read(file).unwrap();
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let entry = icons
            .entries()
            .iter()
            .find(|e| e.width() == size && e.height() == size)
            .unwrap_or_else(|| panic!("missing {size}px icon"));
        let image = entry.decode().unwrap();
        let center = ((size / 2) * size + size / 2) as usize * 4;
        assert_eq!(image.rgba_data()[3], 0);
        assert_eq!(image.rgba_data()[center + 3], 255);
    }
}

#[cfg(windows)]
#[test]
fn shell_can_extract_both_icon_sizes_from_the_executable() {
    use windows::{
        core::HSTRING,
        Win32::UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    };

    let exe = HSTRING::from(env!("CARGO_BIN_EXE_capture-studio"));
    let (mut large, mut small) = (HICON::default(), HICON::default());
    unsafe {
        ExtractIconExW(&exe, 0, Some(&mut large), Some(&mut small), 1);
        for icon in [large, small] {
            assert!(!icon.is_invalid());
            DestroyIcon(icon).unwrap();
        }
    }
}
