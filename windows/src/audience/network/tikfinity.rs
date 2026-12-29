//! TikFinity Desktop broadcasts chat events to local WebSocket clients.
//! The connection is independent of broadcaster logins and stream outputs.
use super::{local_socket, read_socket, Connection, Failure, Result, Worker};
use crate::audience::{events::tikfinity, TIKTOK_CHAT};
use std::time::Duration;

impl Connection {
    pub fn tikfinity(&mut self, port: u16) {
        self.spawn_worker("TikFinity", TIKTOK_CHAT..TIKTOK_CHAT + 1, move |worker| {
            while !worker.cancel.stopped() {
                if session(&worker, port).is_ok() {
                    break;
                }
                worker.status(TIKTOK_CHAT, "Offline · retrying");
                if !worker.cancel.wait(Duration::from_secs(4)) {
                    break;
                }
            }
        });
    }
}

fn session(worker: &Worker, port: u16) -> Result<()> {
    let mut socket = local_socket(port, "/")?;
    worker.status(TIKTOK_CHAT, "Waiting for chat");
    while !worker.cancel.stopped() {
        match read_socket(&mut socket) {
            Ok(Some(packet)) => {
                if let Some(event) = tikfinity(&packet) {
                    worker.with(|board| {
                        board.channels[TIKTOK_CHAT].status = "Receiving chat";
                        board.apply(event);
                    });
                }
            }
            Ok(None) | Err(Failure::Invalid) => {}
            Err(e) => return Err(e),
        }
    }
    let _ = socket.close(None);
    Ok(())
}
