//! Outbound RTMP/RTMPS. H.264 + AAC uses legacy FLV tags. YouTube can
//! additionally publish AV1 and HEVC with Enhanced RTMP video headers.
mod backlog;
mod delay;
mod failure;
mod wire;

pub use delay::Delay;
pub use failure::PublishError;
use failure::Stage;

use crate::{
    codec::Codec,
    media::{Counters, Kind, Packet},
    mp4::ASC,
    studio::{valid_server, Quality},
};
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};
use wire::{invalid, Reply, Socket, Wire};

// Put cancellation below TLS so a silent TLS peer and a silent RTMP peer
// have the same stop behaviour. Never restart a partially read message.
struct Transport<'a> {
    tcp: TcpStream,
    stop: &'a AtomicBool,
    stats: &'a Counters,
    backlog: backlog::SocketQueue,
    deadline: Instant,
}

impl Transport<'_> {
    fn check(&self) -> io::Result<()> {
        if self.stop.load(Relaxed) {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        if !self.stats.live.load(Relaxed) && Instant::now() >= self.deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

impl Read for Transport<'_> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let started = Instant::now();
        loop {
            self.check()?;
            match self.tcp.read(data) {
                Err(e)
                    if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
                        && started.elapsed() < Duration::from_secs(5) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
}
impl Write for Transport<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // A live session still sends FCUnpublish and deleteStream on stop.
        if !self.stats.live.load(Relaxed) {
            self.check()?;
        }
        let sent = self.tcp.write(data)?;
        self.backlog.written(&self.tcp, sent, self.stats);
        Ok(sent)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
impl Socket for Transport<'_> {
    fn readable(&self) -> io::Result<bool> {
        self.tcp.readable()
    }

    fn finish(&mut self) {
        // An unread acknowledgement at close can reset TCP and discard
        // the last video packets. Send FIN after deleteStream, then drain
        // replies briefly. Bypass the live reader's longer retry loop.
        if self.tcp.shutdown(Shutdown::Write).is_err() {
            return;
        }
        let end = Instant::now() + Duration::from_millis(300);
        let mut reply = [0; 2048];
        for _ in 0..32 {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.tcp.set_read_timeout(Some(left)).is_err() {
                break;
            }
            if !matches!(self.tcp.read(&mut reply), Ok(1..)) {
                break;
            }
        }
    }
}

#[derive(PartialEq, Eq)]
pub struct Endpoint {
    pub tls: bool,
    host: String,
    port: u16,
    app: String,
    url: String,
    key: Vec<u8>,
    legacy_commands: bool,
    codec: Codec,
    vod: bool,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        self.key.fill(0);
    }
}
impl Endpoint {
    pub fn new(server: &str, key: &str) -> io::Result<Self> {
        let url = server.trim_end_matches('/');
        if url.len() > 2048
            || !valid_server(url)
            || key.is_empty()
            || key.starts_with("rtmp://")
            || key.starts_with("rtmps://")
            || key.len() > 1024
            || key.contains(char::is_whitespace)
            || key.contains(char::is_control)
        {
            return Err(invalid());
        }
        let tls = url.starts_with("rtmps://");
        let (address, app) = url.split_once("://").unwrap().1.split_once('/').unwrap();
        let (host, port) = match address.rsplit_once(':') {
            Some((h, p)) if !address.ends_with(']') => {
                (h, p.parse::<u16>().map_err(|_| invalid())?)
            }
            _ => (address, if tls { 443 } else { 1935 }),
        };
        let host = host.trim_matches(['[', ']']).to_owned();
        Ok(Self {
            tls,
            host,
            port,
            app: app.to_owned(),
            url: url.into(),
            key: key.as_bytes().to_vec(),
            legacy_commands: true,
            codec: Codec::H264,
            vod: false,
        })
    }
    fn socket(&self, stop: &AtomicBool, attempt: usize) -> Result<TcpStream, PublishError> {
        let addresses = (&*self.host, self.port)
            .to_socket_addrs()
            .map_err(|e| Stage::Resolve.error(e))?;
        let mut last = ErrorKind::NotConnected.into();
        for address in candidates(addresses, attempt) {
            if stop.load(Relaxed) {
                return Err(Stage::Tcp.error(ErrorKind::ConnectionAborted.into()));
            }
            match TcpStream::connect_timeout(&address, Duration::from_secs(3)) {
                Ok(sock) => {
                    sock.set_nodelay(true)
                        .and_then(|_| sock.set_read_timeout(Some(Duration::from_millis(200))))
                        .and_then(|_| sock.set_write_timeout(Some(Duration::from_secs(3))))
                        .map_err(|e| Stage::Tcp.error(e))?;
                    return Ok(sock);
                }
                Err(e) => last = e,
            }
        }
        Err(Stage::Tcp.error(last))
    }

    pub fn publish(
        &self,
        q: Quality,
        rx: &Receiver<Packet>,
        stats: &Counters,
        stop: &AtomicBool,
    ) -> Result<(), PublishError> {
        self.publish_attempt(q, rx, stats, stop, 0)
    }

    pub fn publish_with_retries(
        &self,
        q: Quality,
        rx: &Receiver<Packet>,
        stats: &Counters,
        stop: &AtomicBool,
        mut retry: impl FnMut(usize, PublishError),
    ) -> Result<(), PublishError> {
        let mut attempts = 0;
        while !stop.load(Relaxed) {
            let since = Instant::now();
            let result = self.publish_attempt(q, rx, stats, stop, attempts);
            let connected = stats.live.swap(false, Relaxed);
            if stop.load(Relaxed) {
                return Ok(());
            }
            let Err(error) = result else { return Ok(()) };
            if connected && since.elapsed() > Duration::from_secs(30) {
                attempts = 0;
            }
            if error.rejected() || attempts == 4 {
                return Err(error);
            }
            attempts += 1;
            retry(attempts, error);
            // Never hold queued encoder buffers across a reconnect. Only a
            // successful publish enables the sink and requests a new keyframe.
            while rx.try_recv().is_ok() {}
            for _ in 0..(10 << (attempts - 1)) {
                if stop.load(Relaxed) {
                    return Ok(());
                }
                std::thread::park_timeout(Duration::from_millis(100));
            }
        }
        Ok(())
    }

    fn publish_attempt(
        &self,
        q: Quality,
        rx: &Receiver<Packet>,
        stats: &Counters,
        stop: &AtomicBool,
        attempt: usize,
    ) -> Result<(), PublishError> {
        if stop.load(Relaxed) {
            return Ok(());
        }
        stats.live.store(false, Relaxed);
        let sock = Transport {
            tcp: self.socket(stop, attempt)?,
            stop,
            stats,
            backlog: backlog::SocketQueue::new(q.bitrate),
            deadline: Instant::now() + Duration::from_secs(12),
        };
        if self.tls {
            let tls = native_tls::TlsConnector::new().map_err(|_| Stage::Tls.error(invalid()))?;
            let socket = tls
                .connect(&self.host, sock)
                .map_err(|_| Stage::Tls.error(ErrorKind::ConnectionAborted.into()))?;
            send(socket, self, q, rx, stats, stop)
        } else {
            send(sock, self, q, rx, stats, stop)
        }
    }
}

// Include both address families in the four-connection budget. Rotate on retry
// so a TCP connection that fails later in TLS/RTMP can't pin every attempt.
fn candidates(
    addresses: impl Iterator<Item = SocketAddr>,
    attempt: usize,
) -> impl Iterator<Item = SocketAddr> {
    let mut list: Vec<_> = addresses.collect();
    if let Some(first) = list.first() {
        if let Some(other) = list.iter().position(|a| a.is_ipv4() != first.is_ipv4()) {
            list.swap(1, other);
        }
        let start = attempt % list.len();
        list.rotate_left(start);
    }
    list.into_iter().take(4)
}

struct Amf(Vec<u8>);
impl Amf {
    fn new() -> Self {
        Self(Vec::with_capacity(2048))
    }
    fn command(name: &str, id: u32) -> Self {
        let mut a = Self::new();
        a.text(name.as_bytes());
        a.number(id as f64);
        a
    }
    fn raw(&mut self, s: &[u8]) {
        self.0.extend_from_slice(&(s.len() as u16).to_be_bytes());
        self.0.extend_from_slice(s);
    }
    fn text(&mut self, s: &[u8]) {
        self.0.push(2);
        self.raw(s);
    }
    fn null(&mut self) {
        self.0.push(5);
    }
    fn number(&mut self, n: f64) {
        self.0.push(0);
        self.0.extend_from_slice(&n.to_be_bytes());
    }
    fn object(&mut self) {
        self.0.push(3);
    }
    fn end(&mut self) {
        self.0.extend_from_slice(&[0, 0, 9]);
    }
    fn name(&mut self, key: &str, value: &str) {
        self.raw(key.as_bytes());
        self.text(value.as_bytes());
    }
    fn numeric(&mut self, key: &str, value: f64) {
        self.raw(key.as_bytes());
        self.number(value);
    }
    fn send<S: Socket>(&mut self, wire: &mut Wire<S>, stream: u32) -> io::Result<()> {
        let result = wire.write(if stream == 0 { 3 } else { 5 }, 20, stream, 0, &[], &self.0);
        self.0.fill(0);
        result
    }
}
fn fourcc(codec: Codec) -> Option<[u8; 4]> {
    match codec {
        Codec::H264 => None,
        Codec::Av1 => Some(*b"av01"),
        Codec::Hevc => Some(*b"hvc1"),
    }
}

// B-frames are disabled. AVC uses a zero composition offset, AV1 has
// none, and HEVC uses CodedFramesX to elide its zero composition offset.
pub(crate) fn video_header(codec: Codec, kind: Kind) -> [u8; 5] {
    let frame = if kind == Kind::Video { 0x20 } else { 0x10 };
    let Some([a, b, c, d]) = fourcc(codec) else {
        return [frame | 7, u8::from(kind != Kind::Config), 0, 0, 0];
    };
    let packet = match (kind, codec) {
        (Kind::Config, _) => 0,
        (_, Codec::Hevc) => 3,
        _ => 1,
    };
    [0x80 | frame | packet, a, b, c, d]
}

fn connect<S: Socket>(wire: &mut Wire<S>, target: &Endpoint) -> io::Result<()> {
    wire.enlarge()?;
    let mut a = Amf::command("connect", 1);
    a.object();
    a.name("app", &target.app);
    a.name("type", "nonprivate");
    a.name("flashVer", "FMLE/3.0 (compatible; Capture Studio)");
    a.name("tcUrl", &target.url);
    a.numeric("capabilities", 15.);
    a.numeric("audioCodecs", 1024.);
    a.numeric("videoCodecs", 128.);
    if let Some(code) = fourcc(target.codec) {
        a.raw(b"fourCcList");
        a.0.extend_from_slice(&[10, 0, 0, 0, 1]); // AMF0 strict array
        a.text(&code);
    }
    a.numeric("objectEncoding", 0.);
    a.end();
    a.send(wire, 0)?;
    wire.await_reply(Reply::Connected)?;
    Ok(())
}

fn create_stream<S: Socket>(wire: &mut Wire<S>, target: &Endpoint) -> io::Result<u32> {
    // The built-in services accept createStream directly. Keep the two
    // older FMLE calls only for custom receivers that may depend on them.
    if target.legacy_commands {
        for (name, id) in [("releaseStream", 2), ("FCPublish", 3)] {
            let mut a = Amf::command(name, id);
            a.null();
            a.text(&target.key);
            a.send(wire, 0)?;
        }
    }
    let mut a = Amf::command("createStream", 4);
    a.null();
    a.send(wire, 0)?;
    let Reply::Created(id) = wire.await_reply(Reply::Created(0))? else {
        return Err(invalid());
    };
    Ok(id)
}

fn request_publish<S: Socket>(wire: &mut Wire<S>, target: &Endpoint, id: u32) -> io::Result<()> {
    let mut a = Amf::command("publish", 0);
    a.null();
    a.text(&target.key);
    a.text(b"live");
    a.send(wire, id)?;
    wire.await_reply(Reply::Publishing)?;
    Ok(())
}

// Twitch uses ordinary AAC on track 0 and Enhanced RTMP AudioMultitrack
// (OneTrack, mp4a, track ID 1) for the archive, on the same publication.
fn audio<S: Socket>(
    wire: &mut Wire<S>,
    id: u32,
    time: u32,
    vod: bool,
    header: bool,
    data: &[u8],
) -> io::Result<()> {
    let packet_type = u8::from(!header);
    if vod {
        wire.queue(
            7,
            8,
            id,
            time,
            &[0x95, packet_type, b'm', b'p', b'4', b'a', 1],
            data,
        )
    } else {
        wire.queue(4, 8, id, time, &[0xaf, packet_type], data)
    }
}

fn metadata<S: Socket>(
    wire: &mut Wire<S>,
    id: u32,
    q: Quality,
    target: &Endpoint,
) -> io::Result<()> {
    let mut meta = Amf::new();
    meta.text(b"@setDataFrame");
    meta.text(b"onMetaData");
    meta.object();
    for (name, value) in [
        ("width", q.width),
        ("height", q.height),
        ("framerate", q.fps),
        (
            "videocodecid",
            fourcc(target.codec).map_or(7, u32::from_be_bytes),
        ),
        ("audiocodecid", 10),
        ("audiosamplerate", 48000),
        ("audiosamplesize", 16),
        ("videodatarate", q.bitrate / 1000),
        ("audiodatarate", q.audio / 1000),
    ] {
        meta.numeric(name, value as f64);
    }
    meta.raw(b"stereo");
    meta.0.extend_from_slice(&[1, 1]);
    meta.name("encoder", "Capture Studio");
    meta.end();
    wire.write(5, 18, id, 0, &[], &meta.0)?;
    audio(wire, id, 0, false, true, &ASC)?;
    if target.vod {
        audio(wire, id, 0, true, true, &ASC)?;
    }
    wire.flush_media()
}

fn start<S: Socket>(
    wire: &mut Wire<S>,
    target: &Endpoint,
    q: Quality,
) -> Result<u32, PublishError> {
    connect(wire, target).map_err(|e| Stage::Connect.error(e))?;
    let id = create_stream(wire, target).map_err(|e| Stage::Create.error(e))?;
    request_publish(wire, target, id).map_err(|e| Stage::Publish.error(e))?;
    metadata(wire, id, q, target).map_err(|e| Stage::Media.error(e))?;
    Ok(id)
}

fn send<S: Socket>(
    mut socket: S,
    target: &Endpoint,
    q: Quality,
    rx: &Receiver<Packet>,
    stats: &Counters,
    stop: &AtomicBool,
) -> Result<(), PublishError> {
    if stop.load(Relaxed) {
        return Ok(());
    }
    wire::handshake(&mut socket).map_err(|e| Stage::Handshake.error(e))?;
    let mut wire = Wire::new(socket);
    if stop.load(Relaxed) {
        return Ok(());
    }
    let id = start(&mut wire, target, q)?;
    send_media(wire, id, target, rx, stats, stop).map_err(|e| Stage::Media.error(e))
}

fn send_media<S: Socket>(
    mut wire: Wire<S>,
    id: u32,
    target: &Endpoint,
    rx: &Receiver<Packet>,
    stats: &Counters,
    stop: &AtomicBool,
) -> io::Result<()> {
    if stop.load(Relaxed) {
        return Ok(());
    }
    while rx.try_recv().is_ok() {}
    stats.live.store(true, Relaxed);
    stats.request_key.store(true, Relaxed);
    let mut base = None;
    let mut started = false;
    let mut last_time = [0; 3];
    // Hold each packet until the socket accepts it so the fanout still
    // sees the full backlog during a slow write, including the keyframe.
    const MAX_BATCH: usize = 8;
    let mut in_flight = Vec::with_capacity(MAX_BATCH);
    while !stop.load(Relaxed) {
        wire.poll()?;
        let first = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(p) => p,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        let mut bytes = 0;
        for p in std::iter::once(first).chain(rx.try_iter()).take(MAX_BATCH) {
            if p.kind == Kind::Config {
                base.get_or_insert(p.us);
            }
            let Some(elapsed) = base.and_then(|ts| p.us.checked_sub(ts)) else {
                continue;
            };
            let ms = (elapsed / 1000) as u32;
            // The encoders have different latency. Keep each track monotonic
            // without pulling audio forward to the latest video timestamp.
            let track = (p.kind == Kind::Audio) as usize + usize::from(p.vod);
            let time = ms.max(last_time[track]);
            match p.kind {
                Kind::Video if !started => continue,
                Kind::Config | Kind::Key | Kind::Video => {
                    let header = video_header(target.codec, p.kind);
                    wire.queue(6, 9, id, time, &header, &p.data)?;
                    started |= p.kind == Kind::Key;
                }
                Kind::Audio if started && (!p.vod || target.vod) => {
                    audio(&mut wire, id, time, p.vod, false, &p.data)?
                }
                _ => continue,
            }
            last_time[track] = time;
            bytes += p.data.len();
            in_flight.push(p);
            if bytes >= 32 * 1024 || stop.load(Relaxed) {
                break;
            }
        }
        wire.flush_media()?;
        stats.sent.fetch_add(bytes as u64, Relaxed);
        in_flight.clear();
    }
    if target.legacy_commands {
        let mut a = Amf::command("FCUnpublish", 5);
        a.null();
        a.text(&target.key);
        if a.send(&mut wire, 0).is_err() {
            return Ok(());
        }
    }
    let mut end = Amf::command("deleteStream", 6);
    end.null();
    end.number(id as f64);
    if end.send(&mut wire, 0).is_ok() {
        wire.finish();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_drains_final_acknowledgements_even_after_stop() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let stats = Counters::default();
        stats.live.store(true, Relaxed);
        let mut transport = Transport {
            tcp,
            stop: &AtomicBool::new(true),
            stats: &stats,
            backlog: backlog::SocketQueue::new(6_000_000),
            deadline: Instant::now(),
        };
        transport.write_all(b"last media").unwrap();
        peer.write_all(b"acknowledged").unwrap();
        peer.shutdown(Shutdown::Write).unwrap();
        transport.finish();
        let mut delivered = Vec::new();
        peer.read_to_end(&mut delivered).unwrap();
        assert_eq!(delivered, b"last media");
        assert_eq!(transport.tcp.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn a_silent_server_cannot_keep_a_finished_output_open() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (peer, _) = listener.accept().unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut transport = Transport {
                    tcp,
                    stop: &AtomicBool::new(false),
                    stats: &Counters::default(),
                    backlog: backlog::SocketQueue::new(6_000_000),
                    deadline: Instant::now(),
                };
                transport.finish();
                let _ = done.send(());
            });
            let result = finished.recv_timeout(Duration::from_secs(2));
            drop(peer);
            result.unwrap();
        });
    }

    #[test]
    fn stop_interrupts_silent_rtmp_and_tls_peers() {
        use std::{net::TcpListener, thread};
        for protocol in ["rtmp", "rtmps"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("{protocol}://{}/live", listener.local_addr().unwrap());
            let target = Endpoint::new(&url, "synthetic-only").unwrap();
            let stats = Counters::default();
            let stop = AtomicBool::new(false);
            let (_tx, rx) = crossbeam_channel::bounded(1);
            let q = crate::studio::Studio::default().quality();
            thread::scope(|scope| {
                let client = scope.spawn(|| target.publish(q, &rx, &stats, &stop));
                let mut peer = listener.accept().unwrap().0;
                peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                peer.read_exact(&mut [0; 1]).unwrap();
                // Leave the connection open with no response. Stop must not
                // wait for the full connect timeout or enable the encoder.
                let started = Instant::now();
                stop.store(true, Relaxed);
                let _ = client.join().unwrap();
                eprintln!("{protocol} stop during handshake: {:?}", started.elapsed());
                assert!(started.elapsed() < Duration::from_secs(2));
            });
            assert!(!stats.live.load(Relaxed));
            assert!(!stats.request_key.load(Relaxed));
        }
    }

    #[test]
    fn retries_try_the_other_ip_family_without_changing_servers() {
        let addrs = [
            "[::1]:443",
            "[::2]:443",
            "[::3]:443",
            "[::4]:443",
            "127.0.0.1:443",
        ]
        .map(|s| s.parse::<SocketAddr>().unwrap());
        let first = candidates(addrs.into_iter(), 0).collect::<Vec<_>>();
        assert_eq!(first.len(), 4);
        assert_eq!(first[..2], [addrs[0], addrs[4]]);
        assert_eq!(candidates(addrs.into_iter(), 1).next(), Some(addrs[4]));
        assert_eq!(candidates([addrs[0]].into_iter(), 4).next(), Some(addrs[0]));
        assert_eq!(candidates(std::iter::empty(), 2).next(), None);
    }

    #[test]
    fn builtin_secure_servers_keep_separate_credentials() {
        let mut doc = crate::studio::Studio::default();
        doc.outputs.example();
        let outputs = routes(&doc, |name| Some(name.as_bytes().to_vec())).unwrap();
        for (i, (host, app)) in [
            ("a.rtmps.youtube.com", "live2"),
            ("ingest.global-contribute.live-video.net", "app"),
            ("a.rtmps.youtube.com", "live2"),
        ]
        .into_iter()
        .enumerate()
        {
            let target = outputs[i].as_ref().unwrap();
            assert!(target.tls);
            assert_eq!(target.host, host);
            assert_eq!(target.port, 443);
            assert_eq!(target.app, app);
            assert_eq!(target.key, doc.outputs.streams[i].credential(i).as_bytes());
        }
    }

    #[test]
    fn servers_and_keys_are_separate() {
        let t = Endpoint::new("rtmps://a.rtmps.youtube.com:443/live2", "abcde-123").unwrap();
        assert_eq!(t.app, "live2");
        assert_eq!(t.port, 443);
        assert!(t.tls);
        assert!(!t.url.contains("abcde"));
        let t = Endpoint::new("rtmp://[::1]:1936/live/test/", "test").unwrap();
        assert_eq!(t.host, "::1");
        assert_eq!(t.port, 1936);
        assert_eq!(t.app, "live/test");
        assert!(Endpoint::new("rtmps://example.com/live", "bad\nkey").is_err());
        assert!(Endpoint::new("rtmp://example.com/test", "").is_err());
        let addr = "rtmps://example.com/live";
        assert!(Endpoint::new(addr, "rtmps://example.com/live/secret").is_err());
        assert!(Endpoint::new(addr, &"x".repeat(1024)).is_ok());
        assert!(Endpoint::new(addr, &"x".repeat(1025)).is_err());
    }
}

/// Resolve all credentials before opening any output. Bind keys to the
/// exact saved endpoint so changing a server requires a new key.
pub fn routes(
    doc: &crate::studio::Studio,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<[Option<Endpoint>; crate::outputs::SLOTS], String> {
    let mut result: [Option<Endpoint>; crate::outputs::SLOTS] = Default::default();
    for (slot, d) in doc.outputs.active() {
        let n = slot + 1;
        let bad = || {
            if d.site == crate::studio::TIKTOK {
                format!(
                    "Check the server URL and stream key from TikTok LIVE Center for output {n}."
                )
            } else {
                format!("Enter a stream key for output {n} in Settings.")
            }
        };
        let mut bytes = read(&d.credential(slot)).ok_or_else(bad)?;
        let target = std::str::from_utf8(&bytes).ok().and_then(|s| {
            let key = if d.needs_server() {
                let (bound, key) = s.split_once('\n')?;
                if bound != d.server {
                    return None;
                }
                key
            } else {
                s
            };
            Endpoint::new(d.address(), key).ok()
        });
        bytes.fill(0);
        let mut target = target.ok_or_else(bad)?;
        target.legacy_commands = d.site == 3;
        target.codec = d.video_codec();
        target.vod = d.vod_track().is_some();
        if result.iter().flatten().any(|other| {
            other.host.eq_ignore_ascii_case(&target.host)
                && other.app == target.app
                && other.port == target.port
                && other.key == target.key
        }) {
            return Err(format!(
                "Output {n} repeats another output’s key. Use separate keys."
            ));
        }
        result[slot] = Some(target);
    }
    Ok(result)
}
#[test]
fn secret_binding_and_duplicate_outputs() {
    let mut doc = crate::studio::Studio::default();
    doc.outputs.example();
    assert!(routes(&doc, |_| None).is_err());
    let msg = routes(&doc, |_| Some(b"private-string".to_vec()))
        .err()
        .unwrap();
    assert!(!msg.contains("private-string") && msg.contains("3"));
    let ok = routes(&doc, |name| Some(name.as_bytes().to_vec())).unwrap();
    assert_eq!(ok.iter().filter(|o| o.is_some()).count(), 3);
    let mut doc = crate::studio::Studio::default();
    let dest = &mut doc.outputs.streams[1];
    dest.site = 3;
    dest.server = "rtmps://example.org/live".into();
    assert!(routes(&doc, |_| Some(b"rtmps://example.net/live\nsecret".to_vec())).is_err());
    assert!(routes(&doc, |_| Some(b"rtmps://example.org/live\nsecret".to_vec())).is_ok());
    let local = crate::live::Mode::Record.plan(&doc).unwrap();
    assert!(routes(&local, |_| panic!("local capture requested a secret")).is_ok());
}
