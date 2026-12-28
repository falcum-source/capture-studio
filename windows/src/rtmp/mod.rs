//! Outbound RTMP/RTMPS. The handshake, AMF and FLV messages follow RTMP
//! 1.0 and match RootEncoder's H.264 + AAC publishing sequence.
mod wire;

use crate::{
    media::{Counters, Kind, Packet},
    mp4::ASC,
    studio::{valid_server, Quality},
};
use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};
use wire::{invalid, Reply, Socket, Wire};

// Put cancellation below TLS so a silent TLS peer and a silent RTMP peer
// have the same stop behaviour. Never restart a partially read message.
struct Transport<'a> {
    tcp: TcpStream,
    stop: &'a AtomicBool,
    published: &'a AtomicBool,
    deadline: Instant,
}

impl Transport<'_> {
    fn check(&self) -> io::Result<()> {
        if self.stop.load(Relaxed) {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        if !self.published.load(Relaxed) && Instant::now() >= self.deadline {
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
        if !self.published.load(Relaxed) {
            self.check()?;
        }
        self.tcp.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
impl Socket for Transport<'_> {
    fn readable(&self) -> io::Result<bool> {
        self.tcp.readable()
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
        })
    }
    fn socket(&self, stop: &AtomicBool) -> io::Result<TcpStream> {
        let addresses = (&*self.host, self.port).to_socket_addrs()?;
        for address in addresses.take(4) {
            if stop.load(Relaxed) {
                return Err(ErrorKind::ConnectionAborted.into());
            }
            if let Ok(sock) = TcpStream::connect_timeout(&address, Duration::from_secs(3)) {
                sock.set_nodelay(true)?;
                sock.set_read_timeout(Some(Duration::from_millis(200)))?;
                sock.set_write_timeout(Some(Duration::from_secs(3)))?;
                return Ok(sock);
            }
        }
        Err(ErrorKind::NotConnected.into())
    }
    pub fn publish(
        &self,
        q: Quality,
        rx: &Receiver<Packet>,
        stats: &Counters,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        if stop.load(Relaxed) {
            return Ok(());
        }
        stats.live.store(false, Relaxed);
        let sock = Transport {
            tcp: self.socket(stop)?,
            stop,
            published: &stats.live,
            deadline: Instant::now() + Duration::from_secs(12),
        };
        if self.tls {
            let tls = native_tls::TlsConnector::new().map_err(|_| invalid())?;
            let socket = tls
                .connect(&self.host, sock)
                .map_err(|_| io::Error::from(ErrorKind::ConnectionAborted))?;
            send(socket, self, q, rx, stats, stop)
        } else {
            send(sock, self, q, rx, stats, stop)
        }
    }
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
fn start<S: Socket>(wire: &mut Wire<S>, target: &Endpoint, q: Quality) -> io::Result<u32> {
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
    a.numeric("objectEncoding", 0.);
    a.end();
    a.send(wire, 0)?;
    wire.await_reply(Reply::Connected)?;
    for (name, id) in [("releaseStream", 2), ("FCPublish", 3)] {
        let mut a = Amf::command(name, id);
        a.null();
        a.text(&target.key);
        a.send(wire, 0)?;
    }
    let mut a = Amf::command("createStream", 4);
    a.null();
    a.send(wire, 0)?;
    let Reply::Created(id) = wire.await_reply(Reply::Created(0))? else {
        return Err(invalid());
    };
    let mut a = Amf::command("publish", 0);
    a.null();
    a.text(&target.key);
    a.text(b"live");
    a.send(wire, id)?;
    wire.await_reply(Reply::Publishing)?;
    let mut meta = Amf::new();
    meta.text(b"@setDataFrame");
    meta.text(b"onMetaData");
    meta.object();
    for (name, value) in [
        ("width", q.width),
        ("height", q.height),
        ("framerate", q.fps),
        ("videocodecid", 7),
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
    wire.write(4, 8, id, 0, &[0xaf, 0], &ASC)?;
    Ok(id)
}

fn send<S: Socket>(
    mut socket: S,
    target: &Endpoint,
    q: Quality,
    rx: &Receiver<Packet>,
    stats: &Counters,
    stop: &AtomicBool,
) -> io::Result<()> {
    if stop.load(Relaxed) {
        return Ok(());
    }
    wire::handshake(&mut socket)?;
    let mut wire = Wire::new(socket);
    if stop.load(Relaxed) {
        return Ok(());
    }
    let id = start(&mut wire, target, q)?;
    if stop.load(Relaxed) {
        return Ok(());
    }
    while rx.try_recv().is_ok() {}
    stats.live.store(true, Relaxed);
    stats.request_key.store(true, Relaxed);
    let mut base = None;
    let mut started = false;
    let mut last_time = [0; 2];
    while !stop.load(Relaxed) {
        wire.poll()?;
        let p = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(p) => p,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        if p.kind == Kind::Config {
            base.get_or_insert(p.us);
        }
        let Some(elapsed) = base.and_then(|ts| p.us.checked_sub(ts)) else {
            continue;
        };
        let ms = (elapsed / 1000) as u32;
        // The two encoders have different latency. Keep each track monotonic
        // without pulling audio forward to the latest video timestamp.
        let track = (p.kind == Kind::Audio) as usize;
        let time = ms.max(last_time[track]);
        match p.kind {
            Kind::Config => wire.write(6, 9, id, time, &[0x17, 0, 0, 0, 0], &p.data)?,
            Kind::Key => {
                wire.write(6, 9, id, time, &[0x17, 1, 0, 0, 0], &p.data)?;
                started = true;
            }
            Kind::Video if started => wire.write(6, 9, id, time, &[0x27, 1, 0, 0, 0], &p.data)?,
            Kind::Audio if started => wire.write(4, 8, id, time, &[0xaf, 1], &p.data)?,
            _ => continue,
        }
        last_time[track] = time;
        stats.sent.fetch_add(p.data.len() as u64, Relaxed);
    }
    let mut a = Amf::command("FCUnpublish", 5);
    a.null();
    a.text(&target.key);
    if a.send(&mut wire, 0).is_ok() {
        let mut end = Amf::command("deleteStream", 6);
        end.null();
        end.number(id as f64);
        let _ = end.send(&mut wire, 0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
    }
}

/// Resolve all credentials before opening any output. Custom keys are bound
/// to the exact saved endpoint, so changing a server requires a new key.
pub fn routes(
    doc: &crate::studio::Studio,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<[Option<Endpoint>; crate::outputs::SLOTS], String> {
    let mut result: [Option<Endpoint>; crate::outputs::SLOTS] = Default::default();
    for (slot, d) in doc.outputs.active() {
        let n = slot + 1;
        let bad = || format!("Enter a stream key for output {n} in Settings.");
        let mut bytes = read(&d.credential(slot)).ok_or_else(bad)?;
        let target = std::str::from_utf8(&bytes).ok().and_then(|s| {
            let key = if d.site == 3 {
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
        let target = target.ok_or_else(bad)?;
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
