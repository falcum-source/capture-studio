//! Build the two visual trees once. The existing preview clock updates only
//! transforms, clips and the destination group's opacity during the switch.
use super::*;
use capture_studio::{
    draw::rect,
    editor::Page,
    transition::{Switch, Timeline},
};

pub(super) struct Animation {
    time: Timeline,
    tree: Option<Tree>,
}

struct Tree {
    stages: [Rect; 2],
    fade: IDCompositionEffectGroup,
    visuals: Vec<Visual>,
}

struct Visual {
    scene: usize,
    plane: usize,
    side: usize,
    aspect: f32,
    width: f32,
    height: f32,
    image: IDCompositionVisual,
    clip: IDCompositionRectangleClip,
}

impl Animation {
    pub(super) fn new(switch: Switch, previous: Option<&Self>) -> Self {
        Self {
            time: Timeline::new(switch, previous.map(|p| &p.time)),
            tree: None,
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.tree = None;
    }

    pub(super) fn tick(&mut self, now: Instant, ready: bool) -> Result<bool> {
        let Some(tree) = &self.tree else {
            return Ok(true);
        };
        let t = self.time.sample(now, ready);
        unsafe {
            tree.fade.SetOpacity2(t)?;
            for visual in &tree.visuals {
                let plane = &self.time.switch.scenes[visual.scene].planes[visual.plane];
                let stage = tree.stages[visual.side];
                let frame = plane.frame(visual.side, stage, visual.aspect, t);
                let visible = frame.clip(stage);
                visual.image.SetTransform2(&image_matrix(
                    plane.orientation(visual.side),
                    visual.width,
                    visual.height,
                    frame.full,
                ))?;
                visual.clip.SetLeft2(visible.x)?;
                visual.clip.SetTop2(visible.y)?;
                visual.clip.SetRight2(visible.r())?;
                visual.clip.SetBottom2(visible.b())?;
            }
        }
        Ok(t < 1.)
    }
}

impl Preview {
    pub fn select(&mut self, mut switch: Option<Switch>) {
        if let Some(switch) = &mut switch {
            for plane in switch.scenes.iter_mut().flat_map(|s| &mut s.planes) {
                if let Some((image, _)) = &mut plane.art {
                    for pixel in image.data_mut().as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                    }
                }
            }
        }
        // Two hotkeys can arrive before the first WM_PAINT reconciles inputs.
        self.pending = if self.pending.is_some() { None } else { switch };
        if self.pending.is_none() {
            self.end_animation();
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn end_animation(&mut self) {
        if self.animation.take().is_some() {
            Track::finish(&mut self.tracks);
            if let Some(feed) = &self.feed {
                // Outgoing-only readers are appended after all destination readers.
                feed.frames.lock().unwrap().truncate(self.tracks.len());
            }
            self.layout = None;
        }
    }

    pub(super) unsafe fn sprite(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<IDCompositionSurface> {
        let surface = self.device.CreateSurface(
            width,
            height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        Self::write_sprite(&self.context, &surface, width, height, pixels)?;
        Ok(surface)
    }

    pub(super) unsafe fn write_sprite(
        context: &ID3D11DeviceContext,
        surface: &IDCompositionSurface,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        update(surface, None, |to, sub, x, y| {
            let dst = D3D11_BOX {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
                front: 0,
                back: 1,
            };
            context.UpdateSubresource(to, sub, Some(&dst), pixels.as_ptr().cast(), width * 4, 0);
        })
    }

    pub(super) fn animation_layout(&mut self, ui: &Editor, c: &Canvas) -> Result<bool> {
        let Some(animation) = &self.animation else {
            return Ok(false);
        };
        if ui.page != Page::Studio
            || ui.selection() != 0
            || ui.simulation.is_some()
            || ui.doc.active != animation.time.switch.scenes[1].scene
        {
            return Ok(false);
        }
        let stages = ui
            .stages
            .map(|r| rect(r.x * c.scale, r.y * c.scale, r.w * c.scale, r.h * c.scale));
        if animation
            .tree
            .as_ref()
            .is_some_and(|tree| tree.stages == stages)
        {
            return Ok(true);
        }
        unsafe {
            self.root.RemoveAllVisuals()?;
            self.overlays = [None, None];
            self.feeds.clear();
            for t in &mut self.tracks {
                t.value.cursors.clear();
            }
            let black = self.sprite(1, 1, &[0, 0, 0, 255])?;
            let fade = self.device.CreateEffectGroup()?;
            let mut visuals = Vec::new();
            for (scene, snapshot) in animation.time.switch.scenes.iter().enumerate() {
                let group = self.device.CreateVisual()?;
                if scene == 1 {
                    // Apply opacity to the flattened group, including black bars.
                    if let Ok(v) = group.cast::<IDCompositionVisual2>() {
                        v.SetOpacityMode(DCOMPOSITION_OPACITY_MODE_LAYER)?;
                    }
                    group.SetEffect(&fade)?;
                }
                self.root.AddVisual(&group, false, None)?;
                for stage in stages.iter().filter(|s| s.w > 0. && s.h > 0.) {
                    let base = self.device.CreateVisual()?;
                    base.SetContent(&black)?;
                    base.SetBitmapInterpolationMode(
                        DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    )?;
                    base.SetTransform2(&image_matrix(Orientation::IDENTITY, 1., 1., *stage))?;
                    group.AddVisual(&base, false, None)?;
                }
                for (side, stage) in stages.iter().enumerate() {
                    if stage.w <= 0. || stage.h <= 0. {
                        continue;
                    }
                    for &plane in snapshot.order[side].iter().rev() {
                        let layer = &snapshot.planes[plane];
                        let mut pointer = None;
                        let (surface, width, height, aspect) =
                            if let Some((image, aspect)) = &layer.art {
                                let (w, h) = (image.width(), image.height());
                                (
                                    self.sprite(w, h, image.data())?,
                                    w as f32,
                                    h as f32,
                                    *aspect,
                                )
                            } else {
                                let Some(track) = self
                                    .tracks
                                    .iter_mut()
                                    .find(|t| t.contains(scene, layer.index))
                                else {
                                    continue;
                                };
                                let picture = &mut track.value;
                                let Some((surface, size)) = &picture.frame else {
                                    continue;
                                };
                                let output = picture.scaler.as_ref().map_or(*size, |s| s.size);
                                if ui.doc.cursor {
                                    pointer = Some(&mut picture.cursors);
                                }
                                (
                                    surface.clone(),
                                    output.Width as f32,
                                    output.Height as f32,
                                    size.Width as f32 / size.Height as f32,
                                )
                            };
                        let clipped = self.device.CreateVisual()?;
                        let clip = self.device.CreateRectangleClip()?;
                        clipped.SetClip(&clip)?;
                        let image = self.device.CreateVisual()?;
                        image.SetContent(&surface)?;
                        if let Some(cursors) = &mut pointer {
                            let visual = self.device.CreateVisual()?;
                            image.AddVisual(&visual, false, None)?;
                            cursors.push(PointerVisual {
                                visual,
                                dest: rect(0., 0., width, height),
                                orientation: Orientation::IDENTITY,
                            });
                        }
                        if layer.art.is_none() {
                            apply_effects(
                                &self.device,
                                &image,
                                &clipped,
                                layer.effects,
                                (width, height),
                            )?;
                        }
                        clipped.AddVisual(&image, false, None)?;
                        group.AddVisual(&clipped, false, None)?;
                        visuals.push(Visual {
                            scene,
                            plane,
                            side,
                            aspect,
                            width,
                            height,
                            image,
                            clip,
                        });
                    }
                }
            }
            for track in &mut self.tracks {
                track.value.position_pointer(true)?;
            }
            let ready = self.ready();
            let animation = self.animation.as_mut().unwrap();
            animation.tree = Some(Tree {
                stages,
                fade,
                visuals,
            });
            let running = animation.tick(Instant::now(), ready)?;
            self.device.Commit()?;
            Ok(running)
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.tracks
            .iter()
            .filter(|t| !t.layers.is_empty())
            .all(|t| t.value.frame.is_some() || matches!(t.value.status, VideoStatus::Failed(_)))
    }
}
