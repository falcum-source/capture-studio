//! Regenerate the Windows shell icon with `cargo run --example app_icon`.
use capture_studio::draw::{Canvas, Icon, ACCENT};
use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
use std::{fs::File, io};

fn main() -> io::Result<()> {
    let mut icons = IconDir::new(ResourceType::Icon);
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let mut canvas = Canvas::new(size, size, size as f32 / 64.);
        canvas.icon(Icon::Logo, 32., 32., 62., ACCENT);
        let png = canvas.pixels.encode_png().unwrap();
        let image = IconImage::read_png(&png[..])?;
        icons.add_entry(IconDirEntry::encode(&image)?);
    }
    icons.write(File::create("assets/capture-studio.ico")?)
}
