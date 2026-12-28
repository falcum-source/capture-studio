use super::*;
use capture_studio::audience::{controls::Control, network::Shared};
use capture_studio::panels::{Position, FEEDS};
use std::sync::{
    mpsc::{self, Receiver},
    Arc,
};

pub(super) const COMPLETE: u32 = WM_APP + 41;

struct Composer {
    h: HWND,
    panel: Panel,
    simulated: bool,
    board: Shared,
}

type Response = std::result::Result<(), &'static str>;

#[derive(Default)]
pub(super) struct Feeds {
    composer: Option<Composer>,
    pending: Option<(Panel, Receiver<Response>)>,
}

impl Window {
    pub(super) unsafe fn show_feed(&mut self, panel: Panel) {
        if self.ui.doc.panels.position(panel) == Position::Hidden {
            self.ui.doc.panels.apply(PanelCommand::Dock(panel));
            self.persist();
        }
        self.ui.open(Page::Studio);
        self.sync_panels();
        if let Some(window) = &self.panels[panel as usize] {
            let _ = SetForegroundWindow(window.h);
        }
    }

    pub(super) unsafe fn control_feed(&mut self, panel: Panel, control: Control) {
        match control {
            Control::Styled => events::show(if panel == Panel::Events {
                Feed::Alerts
            } else {
                Feed::Chat
            }),
            Control::Compose => self.compose(panel),
            Control::Confirm => self.submit_chat(panel, None),
            _ => {}
        }
    }

    unsafe fn compose(&mut self, panel: Panel) {
        let floating = self.panels[panel as usize].as_ref().map(|f| f.h);
        let window = floating.map(|_| panel);
        let Some(slot) = self
            .ui
            .area_in(window, Action::FeedControl(panel, Control::Compose))
        else {
            return;
        };
        let scale = self.panel_scale(window);
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            ((slot.x + 3.) * scale) as i32,
            ((slot.y + 5.) * scale) as i32,
            ((slot.w - 6.) * scale) as i32,
            ((slot.h - 6.) * scale) as i32,
            floating.unwrap_or(self.h),
            None,
            None,
            None,
        ) else {
            return;
        };
        // Keep the native field and selection opaque over clear and frosted chat.
        let _ = surface::install_edit(h);
        SendMessageW(h, WM_SETFONT, WPARAM(self.font.0 as _), LPARAM(1));
        SendMessageW(h, EM_SETLIMITTEXT, WPARAM(1024), LPARAM(0));
        self.feeds.composer = Some(Composer {
            h,
            panel,
            simulated: self.ui.simulation.is_some(),
            board: self.ui.audience.board.clone(),
        });
        let _ = SetFocus(h);
    }

    pub(super) unsafe fn compose_key(&mut self, h: HWND, key: VIRTUAL_KEY) -> Option<bool> {
        if self.feeds.composer.as_ref()?.h != h {
            return None;
        }
        if matches!(key, VK_ESCAPE | VK_RETURN) {
            self.close_composer(key == VK_RETURN);
            self.redraw();
            return Some(true);
        }
        // The native edit control handles selection, Unicode, clipboard and IME.
        Some(false)
    }

    pub(super) unsafe fn close_composer(&mut self, send: bool) {
        let Some(edit) = self.feeds.composer.take() else {
            return;
        };
        let mut data = [0u16; 1025];
        let count = GetWindowTextW(edit.h, &mut data);
        let _ = DestroyWindow(edit.h);
        if send
            && count > 0
            && edit.simulated == self.ui.simulation.is_some()
            && Arc::ptr_eq(&edit.board, &self.ui.audience.board)
        {
            self.submit_chat(
                edit.panel,
                Some(String::from_utf16_lossy(&data[..count as usize])),
            );
        }
    }

    unsafe fn submit_chat(&mut self, panel: Panel, text: Option<String>) {
        let index = panel.feed().unwrap();
        if self.feeds.pending.is_some() {
            self.ui.audience.feeds[index].notice = "Wait for the last action.".into();
            return;
        }
        let message = match self.ui.prepare_chat(panel, text) {
            Ok(None) => "Simulated locally",
            Err(e) => e,
            Ok(Some(request)) => {
                let (tx, rx) = mpsc::channel();
                let h = self.h.0 as usize;
                if std::thread::Builder::new()
                    .name("Chat action".into())
                    .spawn(move || {
                        let result = if request.source == 0 {
                            request.execute(crate::watch::twitch(), None)
                        } else {
                            request.execute(None, crate::watch::owner(request.source - 1))
                        };
                        let _ = tx.send(result);
                        let _ = PostMessageW(HWND(h as _), COMPLETE, WPARAM(0), LPARAM(0));
                    })
                    .is_ok()
                {
                    self.feeds.pending = Some((panel, rx));
                    "Sending…"
                } else {
                    "Could not start chat worker."
                }
            }
        };
        self.ui.audience.feeds[index].notice = message.into();
    }

    pub(super) unsafe fn complete_chat(&mut self) {
        if let Some((panel, rx)) = self.feeds.pending.take() {
            let status = match rx.try_recv() {
                Ok(Ok(())) => "Confirmed by platform",
                Ok(Err(message)) => message,
                Err(_) => "Check the connection.",
            };
            if self.ui.simulation.is_none() {
                self.ui.audience.feeds[panel.feed().unwrap()].notice = status.into();
            }
            self.redraw();
        }
    }

    pub(super) unsafe fn feed_wheel(&mut self, h: HWND, w: WPARAM, l: LPARAM) {
        if self.ui.page != Page::Studio {
            return;
        }
        let mut cursor = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        let _ = ScreenToClient(h, &mut cursor);
        let panel = self.panel_for(h).or_else(|| {
            FEEDS.into_iter().find(|&p| {
                self.ui.panel_row.slots[p as usize].is_some_and(|r| {
                    r.contains(cursor.x as f32 / self.scale, cursor.y as f32 / self.scale)
                })
            })
        });
        if let Some(p) = panel.filter(|p| *p != Panel::Stats && p.feed().is_some()) {
            self.act(Action::FeedControl(
                p,
                Control::Scroll(if (w.0 >> 16) as i16 > 0 { 2 } else { -2 }),
            ));
        }
    }
}
