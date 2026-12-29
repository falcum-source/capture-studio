//! The editor has one audience feed, but each encoder may have different viewers.
use super::{
    chat::ChatRenderer, simulcast, AlertRenderer, Board, Display, Options, Settings, Tiles,
};
use crate::{
    outputs::{Group, SLOTS},
    studio::{Feed, Scene, Source, Studio},
};
use std::{sync::Arc, time::Instant};

#[derive(Clone, Copy, Debug)]
pub struct OverlayRouting {
    pub simulcast: bool,
    // Encoded packets are shared. A YouTube slot is independent only if
    // every destination receiving those exact frames is YouTube.
    youtube: [bool; SLOTS],
}

impl OverlayRouting {
    pub fn new(doc: &Studio, groups: &[Group]) -> Self {
        let mut youtube = [false; SLOTS];
        for group in groups {
            if group
                .slots
                .iter()
                .all(|&i| doc.outputs.streams[i].site == 2)
            {
                for &i in &group.slots {
                    youtube[i] = true;
                }
            }
        }
        Self {
            simulcast: simulcast(doc),
            youtube,
        }
    }

    pub fn youtube_chat(&self, groups: &[Group], scene: &Scene) -> bool {
        groups.iter().any(|group| {
            let side = usize::from(group.quality.width < group.quality.height);
            group.slots.iter().any(|&i| self.youtube[i])
                && scene.layers.iter().any(|layer| {
                    layer.source == Source::Audience(Feed::Chat)
                        && layer.shown(side)
                        && layer.effects.opacity != 0
                })
        })
    }

    pub fn display(
        &self,
        board: &mut Board,
        settings: &Settings,
        preview: bool,
        now: Instant,
    ) -> Option<Display> {
        // Keep the simulcast guard on alerts and audio. Independent YouTube
        // video needs chat even when the editor preview is closed.
        board.overlay_display(
            settings,
            self.simulcast,
            preview || self.youtube.contains(&true),
            now,
        )
    }

    pub fn publish(&self, tiles: Arc<Tiles>, options: Options) -> Option<StreamTiles> {
        self.publish_reusing(tiles, options, None)
    }

    fn publish_reusing(
        &self,
        tiles: Arc<Tiles>,
        options: Options,
        previous: Option<(&Tiles, &Tiles)>,
    ) -> Option<StreamTiles> {
        let mut allowed = [true; SLOTS];
        let tiles = if self.simulcast && !options.simulcast {
            if !options.chat || !self.youtube.contains(&true) || tiles.chat.is_none() {
                return None;
            }
            allowed = self.youtube;
            let mut chat = tiles;
            Arc::make_mut(&mut chat).alerts = None;
            chat.into_stream_reusing(options, false, previous)?
        } else {
            tiles.into_stream_reusing(options, self.simulcast, previous)?
        };
        Some(StreamTiles { tiles, allowed })
    }
}

/// Keep one frame per live feed. Only immutable tiles with matching source
/// data can be shared. Reevaluate the current permissions on every change.
#[derive(Default)]
pub struct OverlayRenderer {
    pub chat: ChatRenderer,
    alerts: AlertRenderer,
    last: Option<Display>,
    preview: Option<Arc<Tiles>>,
    public: Option<Arc<Tiles>>,
}

impl OverlayRenderer {
    pub fn last(&self) -> Option<&Display> {
        self.last.as_ref()
    }

    pub fn preview(&self) -> Option<Arc<Tiles>> {
        self.preview.clone()
    }

    pub fn update(
        &mut self,
        routing: &OverlayRouting,
        display: Option<Display>,
        art: Option<&tiny_skia::Pixmap>,
        visible: bool,
        images_changed: bool,
    ) -> Option<StreamTiles> {
        let last = self.last.take();
        let preview = self.preview.take();
        let public = self.public.take();
        self.last = display;
        let display = self.last.as_ref()?;
        // With the editor closed, reuse the existing BGRA directly. Never
        // show those pixels in the premultiplied RGBA preview on reopening.
        let source = if visible {
            preview.as_deref()
        } else {
            public.as_deref()
        };
        let tiles = Arc::new(Tiles::update(
            display,
            art,
            &mut self.chat,
            &mut self.alerts,
            last.as_ref().zip(source),
            images_changed,
        ));
        if visible {
            self.preview = Some(tiles.clone());
        }
        let next =
            routing.publish_reusing(tiles, display.options, source.zip(public.as_deref()))?;
        self.public = Some(next.tiles.clone());
        Some(next)
    }
}

/// Carry the permission decision with the pixels through the frame queue.
/// Returning None also clears a previously public tile when sharing is disabled.
pub struct StreamTiles {
    tiles: Arc<Tiles>,
    allowed: [bool; SLOTS],
}

impl StreamTiles {
    pub fn for_group(&self, group: &Group) -> Option<Arc<Tiles>> {
        (!group.slots.is_empty() && group.slots.iter().all(|&i| self.allowed[i]))
            .then(|| self.tiles.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::{paint::AlertMotion, Line};
    use std::time::Duration;

    fn both() -> Display {
        let mut settings = Settings::default();
        settings.overlay.chat = true;
        settings.overlay.alerts = true;
        let mut frame = settings.preview(2);
        frame.messages.push(Arc::new(Line::example()));
        frame
    }

    fn assert_same(frame: &Tiles, reference: &Tiles) {
        for feed in [Feed::Chat, Feed::Alerts] {
            let actual = frame.get(feed).unwrap();
            let expected = reference.get(feed).unwrap();
            assert_eq!(actual.anchor, expected.anchor);
            assert_eq!(actual.bitmap.width(), expected.bitmap.width());
            assert_eq!(actual.bitmap.height(), expected.bitmap.height());
            assert!(actual.bitmap.data() == expected.bitmap.data());
        }
    }

    #[test]
    fn only_moving_feeds_are_repainted_even_when_consumers_skip_an_update() {
        let routing = OverlayRouting {
            simulcast: false,
            youtube: [false; SLOTS],
        };
        let mut renderer = OverlayRenderer::default();
        let mut display = both();
        let start = renderer
            .update(&routing, Some(display.clone()), None, true, false)
            .unwrap();
        let first = renderer.preview().unwrap();
        display.alert_motion = AlertMotion::Enter(Duration::from_millis(210));
        let middle = renderer
            .update(&routing, Some(display.clone()), None, true, false)
            .unwrap();
        let preview = renderer.preview().unwrap();
        let changes = |a: &Tiles, b: &Tiles| Tiles::changes(Some(a), Some(b));
        assert_eq!(changes(&first, &preview), [false, true]);
        assert_eq!(changes(&start.tiles, &middle.tiles), [false, true]);
        assert_eq!(changes(&preview, &middle.tiles), [true; 2]);
        let emote = renderer
            .update(&routing, Some(display.clone()), None, true, true)
            .unwrap();
        assert_eq!(changes(&middle.tiles, &emote.tiles), [true, false]);
        assert_eq!(changes(&start.tiles, &emote.tiles), [true; 2]);

        let reference = Arc::new(Tiles::new(&display, None));
        let public = routing.publish(reference.clone(), display.options).unwrap();
        for visible in [false, false, true, true] {
            let next = renderer
                .update(&routing, Some(display.clone()), None, visible, false)
                .unwrap();
            assert_same(&next.tiles, &public.tiles);
            assert_eq!(renderer.preview().is_some(), visible);
            if let Some(preview) = renderer.preview() {
                assert_same(&preview, &reference);
            }
        }
        display.messages.clear();
        let moderated = renderer
            .update(&routing, Some(display), None, true, false)
            .unwrap();
        assert!(moderated.tiles.chat.is_none());
        assert!(renderer.preview().unwrap().chat.is_none());
        assert!(moderated.tiles.alerts.is_some());
        assert!(renderer.update(&routing, None, None, true, false).is_none());
        assert!(renderer.preview().is_none());
    }

    #[test]
    fn retained_tiles_cannot_override_new_simulcast_or_feed_permissions() {
        let mut routing = OverlayRouting {
            simulcast: false,
            youtube: [false; SLOTS],
        };
        let mut renderer = OverlayRenderer::default();
        let mut display = both();
        let send = |renderer: &mut OverlayRenderer, route: &OverlayRouting, display: &Display| {
            renderer.update(route, Some(display.clone()), None, true, false)
        };
        let first = send(&mut renderer, &routing, &display).unwrap();
        routing.simulcast = true;
        assert!(send(&mut renderer, &routing, &display).is_none());
        assert!(renderer.preview().unwrap().alerts.is_some());
        routing.youtube[1] = true;
        let protected = send(&mut renderer, &routing, &display).unwrap();
        assert_eq!(protected.allowed, routing.youtube);
        assert!(protected.tiles.chat.is_some());
        assert!(protected.tiles.alerts.is_none());
        display.options.simulcast = true;
        let allowed = send(&mut renderer, &routing, &display).unwrap();
        assert_same(&allowed.tiles, &first.tiles);
        display.options.chat = false;
        let alerts = send(&mut renderer, &routing, &display).unwrap();
        assert!(alerts.tiles.chat.is_none());
        assert!(alerts.tiles.alerts.is_some());
        display.options.alerts = false;
        assert!(send(&mut renderer, &routing, &display).is_none());
    }
}
