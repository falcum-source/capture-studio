use super::{local, read_limit, FileRef, Link, MAX_COLLECTION};
use crate::{
    editor::picture,
    studio::{Layer, Placement, Scene, Source, MAX_OVERLAYS, MAX_SCENES},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Debug, Clone)]
pub struct Collection {
    pub name: String,
    pub file: FileRef,
    pub canvas: (u32, u32),
    pub active: usize,
    pub scenes: Vec<Scene>,
    pub skipped: usize,
    pub approximated: usize,
    pub extra: usize,
    pub types: Vec<String>,
    pub filters: usize,
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}
fn f(v: &Value, key: &str, default: f32) -> f32 {
    v[key]
        .as_f64()
        .filter(|x| x.abs() < 1e6)
        .map_or(default, |x| x as f32)
}
fn flag(v: &Value, key: &str, default: bool) -> bool {
    v[key].as_bool().unwrap_or(default)
}
fn id(v: &Value) -> &str {
    let id = text(v, "id");
    if id.is_empty() {
        text(v, "versioned_id")
    } else {
        id
    }
}
fn caption(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(72)
        .collect::<String>()
        .trim()
        .to_owned()
}

struct Index<'a> {
    root: &'a Path,
    names: HashMap<&'a str, &'a Value>,
    uuids: HashMap<&'a str, &'a Value>,
    visited: usize,
    skipped: usize,
    approximated: usize,
    pictures: HashMap<String, Option<(f32, f32)>>,
    image_bytes: usize,
}
#[derive(Clone, Copy)]
struct Space {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
    width: f32,
    height: f32,
    visible: bool,
    locked: bool,
}
fn anchor(align: u64, low: u64, high: u64) -> f32 {
    if align & low != 0 {
        0.
    } else if align & high != 0 {
        1.
    } else {
        0.5
    }
}
impl<'a> Index<'a> {
    fn size(&mut self, path: &Path) -> Option<(f32, f32)> {
        if !local(path) || !path.extension()?.eq_ignore_ascii_case("png") {
            return None;
        }
        let key = path.to_string_lossy().to_string();
        let size = self.pictures.entry(key).or_insert_with(|| {
            let img = picture(path)?;
            Some((img.width() as f32, img.height() as f32))
        });
        let (w, h) = (*size)?;
        self.image_bytes += (w * h * 4.) as usize;
        (self.image_bytes <= 32 * 1024 * 1024).then_some((w, h))
    }
    fn flatten(&mut self, source: &Value, space: Space, depth: u8, layers: &mut Vec<Layer>) {
        if depth >= 8 || self.visited >= 8192 {
            self.skipped += 1;
            return;
        }
        // OBS saves the bottom item first. Studio uses front-to-back order.
        for item in list(&source["settings"], "items").iter().rev() {
            if flag(item, "group_item_backup", false) {
                continue;
            }
            if layers.len() >= MAX_OVERLAYS || self.visited >= 8192 {
                self.skipped += 1;
                break;
            }
            self.visited += 1;
            let name = text(item, "name");
            let Some(&v) = self
                .uuids
                .get(text(item, "source_uuid"))
                .or_else(|| self.names.get(name))
            else {
                self.skipped += 1;
                continue;
            };
            let kind = id(v);
            let settings = &v["settings"];
            let (mut width, mut height, layer) = if kind == "image_source" {
                let file = text(settings, "file");
                if !local(Path::new(file)) {
                    self.skipped += 1;
                    continue;
                }
                let file = self.root.join(file);
                let Some((w, h)) = self.size(&file) else {
                    self.skipped += 1;
                    continue;
                };
                (w, h, Some(Source::Picture(file)))
            } else if kind.starts_with("text_gdiplus") || kind.starts_with("text_ft2_source") {
                if flag(settings, "read_from_file", false) || flag(settings, "from_file", false) {
                    self.skipped += 1;
                    continue;
                }
                let title = text(settings, "text")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(256)
                    .collect::<String>();
                if title.is_empty() {
                    self.skipped += 1;
                    continue;
                }
                let size = f(&settings["font"], "size", 36.).clamp(4., 512.);
                let length = title.chars().count() as f32;
                let (w, h) = if flag(settings, "extents", false) {
                    (
                        f(settings, "extents_cx", length * size * 0.56),
                        f(settings, "extents_cy", size * 1.25),
                    )
                } else {
                    (length * size * 0.56 + size * 0.5, size * 1.25)
                };
                self.approximated += 1;
                (w, h, Some(Source::Text(title)))
            } else if kind == "group" || kind == "scene" {
                (
                    f(settings, "cx", space.width).max(1.),
                    f(settings, "cy", space.height).max(1.),
                    None,
                )
            } else {
                self.skipped += 1;
                continue;
            };
            let source_size = (width.max(1.), height.max(1.));
            // Current OBS writes both absolute and relative transforms.
            // Relative positions use [-1,1] in units of canvas height.
            let px = f(
                &item["pos"],
                "x",
                (f(&item["pos_rel"], "x", -space.width / space.height) * space.height
                    + space.width)
                    / 2.,
            );
            let py = f(
                &item["pos"],
                "y",
                (f(&item["pos_rel"], "y", -1.) + 1.) * space.height / 2.,
            );
            let a = item["align"].as_u64().unwrap_or(5);
            let scale_x = f(&item["scale"], "x", f(&item["scale_rel"], "x", 1.));
            let scale_y = f(&item["scale"], "y", f(&item["scale_rel"], "y", 1.));
            let bounds = item["bounds_type"].as_u64().unwrap_or(0);
            let bw = f(&item["bounds"], "x", 0.);
            let bh = f(&item["bounds"], "y", 0.);
            let complex = scale_x < 0.
                || scale_y < 0.
                || f(item, "rot", 0.) != 0.
                || ["crop_left", "crop_top", "crop_right", "crop_bottom"]
                    .iter()
                    .any(|k| f(item, k, 0.) != 0.)
                || !list(v, "filters").is_empty();
            if complex {
                self.approximated += 1;
            }
            width *= scale_x.abs();
            height *= scale_y.abs();
            if bounds > 0 && bw > 0. && bh > 0. {
                let sx = bw / width.max(1.);
                let sy = bh / height.max(1.);
                let scale = match bounds {
                    3 => sx.max(sy),
                    4 => sx,
                    5 => sy,
                    6 => sx.min(sy).min(1.),
                    _ => sx.min(sy),
                };
                width *= scale;
                height *= scale;
                self.approximated += 1;
            }
            if width <= 0. || height <= 0. {
                self.skipped += 1;
                continue;
            }
            let dx = space.x + (px - anchor(a, 1, 2) * width) * space.sx;
            let dy = space.y + (py - anchor(a, 4, 8) * height) * space.sy;
            let visible = space.visible && flag(item, "visible", true);
            let locked = space.locked || flag(item, "locked", false);
            if let Some(source) = layer {
                let w = (width * space.sx).clamp(0.04, 1.);
                let pos = Placement {
                    x: dx.clamp(0., 1. - w),
                    y: dy.clamp(0., 0.96),
                    width: w,
                    ..Placement::FIT
                };
                layers.push(Layer {
                    effects: Default::default(),
                    layout: Default::default(),
                    group: None,
                    source,
                    positions: [pos, pos],
                    visible,
                    locked,
                });
            } else {
                let sub = Space {
                    x: dx,
                    y: dy,
                    sx: space.sx * width / source_size.0,
                    sy: space.sy * height / source_size.1,
                    width: source_size.0,
                    height: source_size.1,
                    visible,
                    locked,
                };
                self.flatten(v, sub, depth + 1, layers);
            }
        }
    }
}

pub fn parse_collection(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_COLLECTION as usize {
        return Err("Choose an OBS collection under 16 MB.".into());
    }
    let data: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|_| "Expected an OBS scene collection JSON file.")?;
    let count = list(&data, "sources").len() + list(&data, "groups").len();
    if count == 0 || count > 2048 {
        return Err("Choose an OBS collection with 1 to 2048 sources.".into());
    }
    Ok(data)
}
impl Collection {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = read_limit(path, MAX_COLLECTION)?;
        Self::parse(path, &bytes)
    }
    pub fn parse(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        let data = parse_collection(bytes)?;
        let name = caption(text(&data, "name"));
        let res = &data["resolution"];
        let width = f(res, "x", 1920.).clamp(16., 16384.);
        let height = f(res, "y", 1080.).clamp(16., 16384.);
        let mut index = Index {
            root: path.parent().unwrap_or_else(|| Path::new("")),
            names: HashMap::new(),
            uuids: HashMap::new(),
            visited: 0,
            skipped: 0,
            approximated: 0,
            pictures: Default::default(),
            image_bytes: 0,
        };
        let sources = list(&data, "sources");
        let mut types = HashSet::new();
        let mut filters = 0;
        for v in sources.iter().chain(list(&data, "groups")) {
            let name = text(v, "name");
            let uuid = text(v, "uuid");
            if name.is_empty() || name.len() > 1024 || name.contains('\0') {
                continue;
            }
            index.names.insert(name, v);
            if !uuid.is_empty() {
                index.uuids.insert(uuid, v);
            }
            if !matches!(id(v), "scene" | "group" | "") {
                types.insert(id(v));
            }
            for filter in list(v, "filters") {
                filters += 1;
                types.insert(id(filter));
            }
        }
        let mut seen = HashSet::new();
        let mut active = 0;
        let mut current = text(&data, "current_program_scene");
        if current.is_empty() {
            current = text(&data, "current_scene");
        }
        let file = FileRef::from_bytes(path, bytes);
        let mut scenes = Vec::new();
        let mut extra = 0;
        let space = Space {
            x: 0.,
            y: 0.,
            sx: 1. / width,
            sy: 1. / height,
            width,
            height,
            visible: true,
            locked: false,
        };
        for value in list(&data, "scene_order").iter().chain(sources) {
            let label = text(value, "name");
            let Some(&v) = index.names.get(label) else {
                continue;
            };
            if id(v) != "scene" || !seen.insert(label) {
                continue;
            }
            if scenes.len() >= MAX_SCENES {
                extra += 1;
                continue;
            }
            let cleaned = caption(label);
            if cleaned.is_empty() {
                continue;
            }
            if current == label {
                active = scenes.len();
            }
            let mut scene = Scene::new(cleaned);
            scene.icon = if label.to_lowercase().contains("camera") {
                2
            } else if label.to_lowercase().contains("game") {
                1
            } else {
                0
            };
            index.image_bytes = 0;
            index.flatten(v, space, 0, &mut scene.layers);
            // Retain the exact source name as a reversible link, but no
            // private URLs, opaque filters, service data or module settings.
            scene.obs = Some(Link::Collection {
                file: file.clone(),
                scene: label.to_owned(),
                width: width as u32,
                height: height as u32,
            });
            scenes.push(scene);
        }
        if scenes.is_empty() {
            return Err("No scenes found in this collection.".into());
        }
        let mut types: Vec<_> = types.into_iter().map(caption).collect();
        types.sort();
        Ok(Self {
            name,
            file,
            canvas: (width as u32, height as u32),
            active,
            scenes,
            skipped: index.skipped,
            approximated: index.approximated,
            extra,
            types,
            filters,
        })
    }
    pub fn import(mut self, linked: bool) -> Vec<Scene> {
        for scene in &mut self.scenes {
            if linked {
                scene.layers.clear();
            } else {
                scene.obs = None;
            }
        }
        self.scenes
    }
}
