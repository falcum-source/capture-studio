//! Safe to show and export. Never retain a server's response, address or key.
use std::io::{self, ErrorKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Delay,
    Resolve,
    Tcp,
    Tls,
    Handshake,
    Connect,
    Create,
    Publish,
    Media,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublishError {
    stage: Stage,
    kind: ErrorKind,
}

impl Stage {
    pub(super) fn error(self, e: io::Error) -> PublishError {
        PublishError {
            stage: self,
            kind: e.kind(),
        }
    }
}

impl PublishError {
    pub fn kind(self) -> ErrorKind {
        self.kind
    }

    pub fn rejected(self) -> bool {
        matches!(
            self.stage,
            Stage::Connect | Stage::Create | Stage::Publish | Stage::Media
        ) && self.kind == ErrorKind::PermissionDenied
    }

    pub fn label(self) -> &'static str {
        match self.stage {
            Stage::Delay => "Stream delay failed",
            Stage::Resolve => "DNS lookup failed",
            Stage::Tcp => "Server unreachable",
            Stage::Tls => "TLS connection failed",
            Stage::Handshake => "RTMP handshake failed",
            Stage::Connect if self.rejected() => "Connection rejected",
            Stage::Connect => "RTMP connect failed",
            Stage::Create => "Stream setup failed",
            Stage::Publish | Stage::Media if self.rejected() => "Publish rejected",
            Stage::Publish => "Publish failed",
            Stage::Media => "Stream disconnected",
        }
    }

    pub fn hint(self) -> &'static str {
        match self.stage {
            Stage::Delay => "Check free disk space or shorten the delay.",
            Stage::Resolve => "Check the server name and network.",
            Stage::Tcp => "Check the network and server port.",
            Stage::Tls => "Check the server, certificate and PC clock.",
            Stage::Publish | Stage::Media if self.rejected() => "Check the key and live access.",
            Stage::Connect | Stage::Create if self.rejected() => {
                "Check the server path and access."
            }
            _ if matches!(self.kind, ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                "The server timed out."
            }
            _ if self.kind == ErrorKind::InvalidData => "Unexpected RTMP response.",
            Stage::Media => "Check the connection and upload speed.",
            _ => "Check the stream server and connection.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        live::{Live, Mode},
        performance::{Destination, Performance},
        studio::Studio,
    };

    #[test]
    fn replay_bitrate_cannot_mask_a_stopped_stream() {
        let mut plan = Studio::default();
        plan.outputs.streams[0].site = 2;
        plan.full = false;
        plan.replay = 1;
        let mut live = Live::new(Mode::Stream, &plan);
        live.started = true;
        live.buffered = 21;
        let mut report = Performance {
            rate: 9740,
            ..Default::default()
        };
        let failure = Stage::Publish.error(io::Error::new(
            ErrorKind::PermissionDenied,
            "sensitive server message",
        ));
        report.targets[0] = Destination {
            active: true,
            service: "YouTube",
            failure: Some(failure),
            kbps: 8112,
            ..Default::default()
        };
        live.update_outputs(&report);
        assert_eq!((live.kbps, live.failed, live.connected), (0, 1, 0));
        assert_eq!(live.label(), "Stream stopped");
        assert!(live.warning().unwrap().contains("Replay"));
        let (msg, failed) = live.completion(None, Some("retry 4".into()));
        assert!(failed && msg.contains("YouTube") && msg.contains("Publish rejected"));
        assert!(!msg.contains("sensitive") && !msg.contains("retry"));
        assert!(report.report().contains("Publish rejected"));
        assert!(!report.report().contains("sensitive"));
    }

    #[test]
    fn only_online_destinations_contribute_to_upload() {
        let mut plan = Studio::default();
        plan.outputs.example();
        plan.full = true;
        let mut live = Live::new(Mode::Stream, &plan);
        let mut report = Performance {
            rate: 26000,
            ..Default::default()
        };
        for (i, d) in report.targets.iter_mut().enumerate() {
            d.active = true;
            d.connected = true;
            d.kbps = 1000 * (i + 1) as u64;
        }
        live.update_outputs(&report);
        assert_eq!((live.connected, live.failed, live.kbps), (3, 0, 6000));
        let failure = Stage::Tls.error(ErrorKind::ConnectionAborted.into());
        report.targets[1].connected = false;
        report.targets[1].retry = Some((2, failure));
        live.update_outputs(&report);
        assert_eq!((live.connected, live.failed, live.kbps), (2, 0, 4000));
        assert!(live.retry_detail().unwrap().contains("Retry 2 of 4"));
        report.targets[1].connected = true;
        live.update_outputs(&report);
        assert!(live.retry_detail().is_none());
        report.targets[1].connected = false;
        report.targets[1].retry = None;
        report.targets[1].failure = Some(failure);
        live.update_outputs(&report);
        assert_eq!((live.connected, live.failed, live.kbps), (2, 1, 4000));
        let (msg, failed) = live.completion(Some("movie.mp4"), None);
        assert!(
            failed && msg.contains("movie.mp4") && msg.contains("Twitch") && msg.contains("TLS")
        );
        assert!(!msg.contains("key"));
        assert!(!failure.rejected());
        let mut local = Live::new(Mode::Record, &Mode::Record.plan(&plan).unwrap());
        local.update_outputs(&Performance {
            rate: 9740,
            ..Default::default()
        });
        assert_eq!(local.kbps, 9740);
    }
}
