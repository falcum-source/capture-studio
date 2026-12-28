//! The editor has one audience feed, but each encoder may have different viewers.
use super::{simulcast, Board, Display, Options, Settings, Tiles};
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
        let mut allowed = [true; SLOTS];
        let tiles = if self.simulcast && !options.simulcast {
            if !options.chat || !self.youtube.contains(&true) || tiles.chat.is_none() {
                return None;
            }
            allowed = self.youtube;
            let mut chat = tiles;
            Arc::make_mut(&mut chat).alerts = None;
            chat.into_stream(options, false)?
        } else {
            tiles.into_stream(options, self.simulcast)?
        };
        Some(StreamTiles { tiles, allowed })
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
