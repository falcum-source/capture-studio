//! A successful write can leave several seconds of video queued in TCP.
//! Observe the connection below TLS so both counters include wire overhead.
//! Keep the OS send buffer and its normal latency and throughput tuning.
use crate::media::Counters;
use std::{
    net::TcpStream,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

pub(super) struct SocketQueue {
    accepted: u64,
    next: Option<Instant>,
    threshold: u64,
    baseline: Option<(Instant, u64, u64)>,
}

impl SocketQueue {
    pub(super) fn new(video_bps: u32) -> Self {
        Self {
            accepted: 0,
            next: Some(Instant::now()),
            // A quarter second of video, with room for an ordinary batch.
            threshold: u64::from(video_bps / 32).max(64 * 1024),
            baseline: None,
        }
    }

    pub(super) fn written(&mut self, socket: &TcpStream, bytes: usize, stats: &Counters) {
        let Some(next) = self.next else {
            return;
        };
        // Account for partial writes and the handshake on this socket only.
        self.accepted = self.accepted.saturating_add(bytes as u64);
        if !stats.live.load(Relaxed) {
            return;
        }
        let now = Instant::now();
        if now < next {
            return;
        }
        let Some(queued) = pending(socket, self.accepted) else {
            // A missing counter must never fail publication. Leave the
            // normal packet queue feedback in charge until reconnect.
            stats.tcp_unsent.store(u64::MAX, Relaxed);
            self.next = None;
            return;
        };
        self.next = Some(now + Duration::from_millis(50));
        stats.tcp_unsent.store(queued, Relaxed);
        match self.growing(now, queued) {
            Some(0) => stats.pressure.store(true, Relaxed),
            Some(bps) => stats.congested_bps.store(bps, Relaxed),
            None => {}
        }
    }

    // Report the wire rate only while the unsent queue is growing.
    // A long gap between observations can include an idle encoder.
    fn growing(&mut self, now: Instant, queued: u64) -> Option<u64> {
        if queued < self.threshold {
            self.baseline = None;
            return None;
        }
        let current = (now, queued, self.accepted);
        let (start, before, accepted) = *self.baseline.get_or_insert(current);
        let elapsed = now.duration_since(start);
        // Allow a single large frame to drain. Require further growth
        // beyond normal fluctuations before signalling another reduction.
        let growth = queued.saturating_sub(before);
        if elapsed >= Duration::from_millis(250) && growth > self.threshold / 3 {
            self.baseline = Some(current);
            if elapsed > Duration::from_secs(1) {
                return Some(0);
            }
            // Both the accepted bytes and the queue include TLS framing.
            let sent = (self.accepted - accepted).saturating_sub(growth);
            return Some(sent.saturating_mul(8_000_000) / elapsed.as_micros() as u64);
        }
        if elapsed >= Duration::from_secs(1) && queued <= before {
            self.baseline = Some(current);
        }
        None
    }
}

#[cfg(windows)]
fn pending(socket: &TcpStream, accepted: u64) -> Option<u64> {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{TCP_INFO_v0, WSAIoctl, SIO_TCP_INFO, SOCKET};

    let version = 0u32;
    let mut info = TCP_INFO_v0::default();
    let mut returned = 0;
    let len = size_of::<TCP_INFO_v0>() as u32;
    // Both buffers live through this synchronous request. Version zero
    // works on older releases of Windows 10 that support SIO_TCP_INFO.
    let status = unsafe {
        WSAIoctl(
            SOCKET(socket.as_raw_socket() as usize),
            SIO_TCP_INFO,
            Some(std::ptr::from_ref(&version).cast()),
            size_of::<u32>() as u32,
            Some(std::ptr::from_mut(&mut info).cast()),
            len,
            &mut returned,
            None,
            None,
        )
    };
    // We only sample after the RTMP handshake has completed.
    (status == 0 && returned == len && info.BytesOut != 0)
        .then(|| accepted.saturating_sub(info.BytesOut))
}

#[cfg(target_os = "linux")]
fn pending(socket: &TcpStream, _accepted: u64) -> Option<u64> {
    use std::os::fd::AsRawFd;
    let mut queued = 0i32;
    // SIOCOUTQNSD returns an int and excludes bytes already in flight.
    let status = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCOUTQNSD, &mut queued) };
    (status == 0 && queued >= 0).then_some(queued as u64)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn pending(_socket: &TcpStream, _accepted: u64) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draining_keyframe_and_short_jitter_cannot_force_a_cut() {
        let mut queue = SocketQueue::new(6_000_000);
        let start = Instant::now();
        for (i, pending) in [300_000, 260_000, 270_000, 220_000, 0]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                queue.growing(start + Duration::from_millis(100 * i as u64), pending),
                None
            );
        }
        for i in 0..30 {
            let pending = 220_000 + 25_000 * (i % 2);
            assert_eq!(
                queue.growing(start + Duration::from_millis(500 + i * 100), pending),
                None
            );
        }
    }

    #[test]
    fn sustained_growth_signals_before_the_application_queue_is_blocked() {
        let mut queue = SocketQueue::new(6_000_000);
        let start = Instant::now();
        let mut observe = |ms, bytes| {
            // The application feeds the socket at 6 Mbps.
            queue.accepted = 250_000 + ms * 750;
            queue.growing(start + Duration::from_millis(ms), bytes)
        };
        assert_eq!(observe(0, 180_000), None);
        assert_eq!(observe(50, 200_000), None);
        assert_eq!(observe(200, 290_000), None);
        assert_eq!(observe(300, 300_000), Some(2_800_000));
        assert_eq!(observe(350, 370_000), None);
        assert_eq!(observe(550, 385_000), Some(3_280_000));
        assert_eq!(observe(700, 0), None);
        assert_eq!(observe(1000, 400_000), None);
        // A long pause allows a normal warning but no rapid cut.
        assert_eq!(observe(2500, 500_000), Some(0));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_local_socket_reports_drained_bytes_after_the_peer_reads_them() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut bytes = [0; 8192];
        client.write_all(&bytes).unwrap();
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(pending(&client, bytes.len() as u64), Some(0));
        let stats = Counters::default();
        stats.live.store(true, Relaxed);
        stats.tcp_unsent.store(u64::MAX, Relaxed);
        SocketQueue::new(6_000_000).written(&client, bytes.len(), &stats);
        assert_eq!(stats.tcp_unsent.load(Relaxed), 0);
        assert!(!stats.pressure.load(Relaxed));
    }
}
