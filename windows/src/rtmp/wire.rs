//! RTMP 1.0 simple handshake, chunk streams and server control messages.
//! A publisher accepts bounded control traffic, never an inbound media track.
use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

pub(super) fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}
pub(super) trait Socket: Read + Write {
    fn readable(&self) -> io::Result<bool>;
}
impl Socket for TcpStream {
    fn readable(&self) -> io::Result<bool> {
        self.set_nonblocking(true)?;
        let result = self.peek(&mut [0u8; 1]);
        self.set_nonblocking(false)?;
        match result {
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
        }
    }
}
impl<S: Socket> Socket for native_tls::TlsStream<S> {
    fn readable(&self) -> io::Result<bool> {
        if self.buffered_read_size().map_err(io::Error::other)? > 0 {
            return Ok(true);
        }
        self.get_ref().readable()
    }
}

pub(super) fn handshake(io: &mut impl Socket) -> io::Result<()> {
    let mut c = [0u8; 1537];
    c[0] = 3;
    getrandom::fill(&mut c[9..]).map_err(|_| io::Error::other("System randomness unavailable"))?;
    io.write_all(&c)?;
    io.flush()?;
    let mut s = [0u8; 1537];
    io.read_exact(&mut s)?;
    if s[0] != 3 {
        return Err(invalid());
    }
    // C2 echoes S1 time and random data. The peer may wait for C2 before S2.
    s[5..9].fill(0);
    io.write_all(&s[1..])?;
    io.flush()?;
    io.read_exact(&mut s[1..])?;
    if c[9..] != s[9..] {
        return Err(invalid());
    }
    Ok(())
}

#[derive(Default)]
struct Channel {
    id: usize,
    kind: u8,
    extended: bool,
    remaining: usize,
    len: usize,
    body: Vec<u8>,
}
const EXT: u32 = 0x00ff_ffff;
const MAX_IN: usize = 64 * 1024;
const MAX_CHANNELS: usize = 16;
const OUT: usize = 4096;

pub(super) struct Wire<S> {
    socket: S,
    read_chunk: usize,
    write_chunk: usize,
    received: u64,
    acked: u64,
    ack_size: u64,
    channels: Vec<Channel>,
    batch: Vec<u8>,
    next_poll: Instant,
}

#[derive(Debug, PartialEq)]
pub(super) enum Reply {
    Other,
    Connected,
    Created(u32),
    Publishing,
    Rejected,
}
fn command(data: &[u8]) -> io::Result<Reply> {
    if data.len() < 3 || data[0] != 2 {
        return Ok(Reply::Other);
    }
    let n = u16::from_be_bytes([data[1], data[2]]) as usize;
    let name = data.get(3..3 + n).ok_or_else(invalid)?;
    let args = &data[3 + n..];
    let contains = |s: &[u8]| args.windows(s.len()).any(|part| part == s);
    match name {
        b"_error" => Ok(Reply::Rejected),
        b"_result" if args.len() >= 9 && args[0] == 0 => {
            let transaction = f64::from_be_bytes(args[1..9].try_into().unwrap());
            if transaction == 1. {
                return Ok(Reply::Connected);
            }
            if transaction == 4. {
                let stream = args.get(9..19).ok_or_else(invalid)?;
                if !matches!(stream[0], 5 | 6) || stream[1] != 0 {
                    return Err(invalid());
                }
                let id = f64::from_be_bytes(stream[2..].try_into().unwrap());
                if !(1.0..=u32::MAX as f64).contains(&id) || id.fract() != 0. {
                    return Err(invalid());
                }
                return Ok(Reply::Created(id as u32));
            }
            Ok(Reply::Other)
        }
        b"onStatus" if contains(b"NetStream.Publish.Start") => Ok(Reply::Publishing),
        // A remote shutdown is retryable. Don't tell the owner to change
        // the key when the server closes a working connection.
        b"close" => Err(ErrorKind::ConnectionAborted.into()),
        b"onStatus"
            if contains(b"Connect.Closed")
                || contains(b"Connect.Failed")
                || contains(b"Connect.IdleTimeOut")
                || contains(b"Connect.AppShutdown")
                || contains(b"Publish.Stop")
                || contains(b"Publish.Failed") =>
        {
            Err(ErrorKind::ConnectionAborted.into())
        }
        b"onStatus"
            if contains(b"error")
                || contains(b"Failed")
                || contains(b"BadName")
                || contains(b"InvalidApp")
                || contains(b"Denied")
                || contains(b"Rejected")
                || contains(b"Stop")
                || contains(b"Closed") =>
        {
            Ok(Reply::Rejected)
        }
        _ => Ok(Reply::Other),
    }
}

impl<S: Socket> Wire<S> {
    pub fn new(socket: S) -> Self {
        Self {
            socket,
            read_chunk: 128,
            write_chunk: 128,
            received: 0,
            acked: 0,
            ack_size: 2_500_000,
            channels: Vec::with_capacity(MAX_CHANNELS),
            batch: Vec::with_capacity(64 * 1024),
            next_poll: Instant::now(),
        }
    }
    pub fn enlarge(&mut self) -> io::Result<()> {
        self.write(2, 1, 0, 0, &[], &(OUT as u32).to_be_bytes())?;
        self.write_chunk = OUT;
        Ok(())
    }
    /// Chunk the FLV prefix and packet without cloning any encoded video.
    pub fn write(
        &mut self,
        id: u8,
        kind: u8,
        stream: u32,
        time: u32,
        prefix: &[u8],
        data: &[u8],
    ) -> io::Result<()> {
        let n = prefix.len() + data.len();
        if n > EXT as usize || n == 0 || prefix.len() > self.write_chunk || !(2..=63).contains(&id)
        {
            return Err(invalid());
        }
        let mut pos = 0;
        let buf = &mut self.batch;
        buf.clear();
        while pos < n {
            if buf.len() + self.write_chunk + 16 > buf.capacity() {
                self.socket.write_all(buf)?;
                buf.clear();
            }
            if pos == 0 {
                buf.push(id);
                buf.extend_from_slice(&time.min(EXT).to_be_bytes()[1..]);
                buf.extend_from_slice(&(n as u32).to_be_bytes()[1..]);
                buf.push(kind);
                buf.extend_from_slice(&stream.to_le_bytes());
            } else {
                buf.push(0xc0 | id);
            }
            if time >= EXT {
                buf.extend_from_slice(&time.to_be_bytes());
            }
            let end = (pos + self.write_chunk).min(n);
            if pos == 0 {
                buf.extend_from_slice(prefix);
                pos = prefix.len();
            }
            buf.extend_from_slice(&data[pos - prefix.len()..end - prefix.len()]);
            pos = end;
        }
        self.socket.write_all(buf)?;
        self.socket.flush()?;
        // Do not keep a key in the reusable output buffer after AMF commands.
        if kind == 20 {
            buf.fill(0);
        }
        Ok(())
    }

    fn header<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.socket.read_exact(&mut bytes)?;
        self.received += N as u64;
        Ok(bytes)
    }
    pub fn receive(&mut self) -> io::Result<Reply> {
        let tag = self.header::<1>()?[0];
        let id = match tag & 63 {
            0 => 64 + self.header::<1>()?[0] as usize,
            1 => 64 + u16::from_le_bytes(self.header()?) as usize,
            value => value as usize,
        };
        let fmt = tag >> 6;
        let index = match self.channels.iter().position(|ch| ch.id == id) {
            Some(i) => i,
            None if fmt == 0 && self.channels.len() < MAX_CHANNELS => {
                self.channels.push(Channel {
                    id,
                    ..Default::default()
                });
                self.channels.len() - 1
            }
            None => return Err(invalid()),
        };
        if fmt != 3 && self.channels[index].remaining > 0 {
            return Err(invalid());
        }
        if fmt <= 2 {
            let time = self.header::<3>()?;
            self.channels[index].extended = time == [255; 3];
        }
        if fmt <= 1 {
            let [a, b, c, kind] = self.header::<4>()?;
            let len = u32::from_be_bytes([0, a, b, c]) as usize;
            if len > MAX_IN {
                return Err(invalid());
            }
            let ch = &mut self.channels[index];
            ch.len = len;
            ch.kind = kind;
        }
        if fmt == 0 {
            self.header::<4>()?;
        }
        if self.channels[index].extended {
            self.header::<4>()?;
        }
        let ch = &mut self.channels[index];
        if ch.remaining == 0 {
            ch.body.resize(ch.len, 0);
            ch.remaining = ch.len;
        }
        let offset = ch.len - ch.remaining;
        let n = self.read_chunk.min(ch.remaining);
        self.socket.read_exact(&mut ch.body[offset..offset + n])?;
        self.received += n as u64;
        ch.remaining -= n;
        if self.received - self.acked >= self.ack_size {
            self.write(2, 3, 0, 0, &[], &(self.received as u32).to_be_bytes())?;
            self.acked = self.received;
        }
        let ch = &self.channels[index];
        if ch.remaining > 0 {
            return Ok(Reply::Other);
        }
        let data = &ch.body;
        let number = || {
            data.get(..4)
                .map(|p| u32::from_be_bytes(p.try_into().unwrap()))
                .ok_or_else(invalid)
        };
        match ch.kind {
            1 => {
                let size = number()? as usize;
                if size == 0 || size > 0x7fff_ffff {
                    return Err(invalid());
                }
                self.read_chunk = size;
            }
            2 => {
                let id = number()? as usize;
                if let Some(aborted) = self.channels.iter_mut().find(|ch| ch.id == id) {
                    aborted.remaining = 0;
                }
            }
            4 if data.starts_with(&[0, 6]) => {
                let mut pong = [0, 7, 0, 0, 0, 0];
                pong[2..].copy_from_slice(data.get(2..6).ok_or_else(invalid)?);
                self.write(2, 4, 0, 0, &[], &pong)?;
            }
            5 => self.ack_size = number()?.max(1) as u64,
            6 => {
                let window = number()?;
                self.write(2, 5, 0, 0, &[], &window.to_be_bytes())?;
            }
            17 if data.first() == Some(&0) => return command(&data[1..]),
            20 => return command(data),
            _ => {}
        }
        Ok(Reply::Other)
    }
    pub fn await_reply(&mut self, want: Reply) -> io::Result<Reply> {
        let start = Instant::now();
        for _ in 0..512 {
            let reply = self.receive()?;
            if reply == Reply::Rejected {
                return Err(ErrorKind::PermissionDenied.into());
            }
            if reply == want || (want == Reply::Created(0) && matches!(reply, Reply::Created(_))) {
                return Ok(reply);
            }
            if start.elapsed() > Duration::from_secs(10) {
                break;
            }
        }
        Err(ErrorKind::TimedOut.into())
    }
    pub fn poll(&mut self) -> io::Result<()> {
        if self.next_poll > Instant::now() {
            return Ok(());
        }
        self.next_poll = Instant::now() + Duration::from_millis(200);
        for _ in 0..16 {
            if !self.socket.readable()? {
                break;
            }
            if self.receive()? == Reply::Rejected {
                return Err(ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[derive(Default)]
    struct Mock {
        sent: Vec<u8>,
        input: Cursor<Vec<u8>>,
    }
    impl Write for Mock {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Read for Mock {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.input.read(out)
        }
    }
    impl Socket for Mock {
        fn readable(&self) -> io::Result<bool> {
            Ok(self.input.position() < self.input.get_ref().len() as u64)
        }
    }
    fn pair() -> (Wire<Mock>, Wire<Mock>) {
        (Wire::new(Mock::default()), Wire::new(Mock::default()))
    }
    #[test]
    fn chunks_round_trip_and_answer_ping() {
        let (mut a, mut b) = pair();
        a.write(2, 4, 0, 0, &[], &[0, 6, 0, 1, 2, 3]).unwrap();
        a.write(8, 9, 7, 0x1ffffff, &[0x17, 1, 0, 0, 0], &[42; 512])
            .unwrap();
        b.socket.input = Cursor::new(a.socket.sent);
        b.poll().unwrap();
        assert_eq!(&b.socket.sent[12..], &[0, 7, 0, 1, 2, 3]);
        assert_eq!(b.channels[1].remaining, 0);
        assert_eq!(&b.channels[1].body[5..], &[42; 512]);
    }
    #[test]
    fn refuse_oversized_or_unsolicited_control() {
        let (mut a, mut b) = pair();
        a.write(3, 20, 0, 0, &[], &[0; MAX_IN + 1]).unwrap();
        b.socket.input = Cursor::new(a.socket.sent);
        assert_eq!(b.receive().unwrap_err().kind(), ErrorKind::InvalidData);
        assert!(b.channels[0].body.is_empty());
        b.socket.input = Cursor::new(vec![0xc2]);
        assert!(b.receive().is_err());
    }
    #[test]
    fn detects_denied_publish_and_wrong_result() {
        assert_eq!(
            command(b"\x02\x00\x08onStatus\x00NetStream.Publish.BadName").unwrap(),
            Reply::Rejected
        );
        assert_eq!(command(b"\x02\x00\x06_error").unwrap(), Reply::Rejected);
        assert!(command(b"\x02\x00\x80onStatus").is_err());
        let mut a = super::super::Amf::command("_result", 4);
        a.null();
        a.number(42.);
        assert_eq!(command(&a.0).unwrap(), Reply::Created(42));
    }
}

#[cfg(test)]
fn answer_publish<S: Socket>(mut peer: S, code: &str) -> Wire<S> {
    use super::Amf;
    let mut hello = [0; 1537];
    peer.read_exact(&mut hello).unwrap();
    assert_eq!(hello[0], 3);
    peer.write_all(&hello).unwrap();
    peer.write_all(&hello[1..]).unwrap();
    peer.read_exact(&mut hello[1..]).unwrap();
    let mut w = Wire::new(peer);
    w.receive().unwrap();
    w.receive().unwrap();
    assert!(w
        .channels
        .iter()
        .any(|ch| ch.body.windows(7).any(|s| s == b"connect")));
    let connected = Amf::command("_result", 1);
    w.write(3, 20, 0, 0, &[], &connected.0).unwrap();
    for _ in 0..3 {
        w.receive().unwrap();
    }
    let mut stream = Amf::command("_result", 4);
    stream.null();
    stream.number(5.);
    w.write(3, 20, 0, 0, &[], &stream.0).unwrap();
    w.receive().unwrap();
    let mut status = Amf::command("onStatus", 0);
    status.null();
    status.object();
    status.name("code", code);
    status.end();
    w.write(5, 20, 5, 0, &[], &status.0).unwrap();
    w
}

#[cfg(test)]
#[test]
fn rejected_key_and_server_loss_are_distinct() {
    use super::{Counters, Endpoint};
    use std::{
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering::Relaxed},
        thread,
    };
    let q = crate::studio::Studio::default().quality();
    for (code, expected) in [
        ("NetStream.Publish.BadName", ErrorKind::PermissionDenied),
        ("NetStream.Publish.Denied", ErrorKind::PermissionDenied),
        ("NetConnection.Connect.Closed", ErrorKind::ConnectionAborted),
        ("NetStream.Publish.Failed", ErrorKind::ConnectionAborted),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("rtmp://{}/live", listener.local_addr().unwrap());
        let target = Endpoint::new(&host, "synthetic-only").unwrap();
        let server = thread::spawn(move || {
            let client = listener.accept().unwrap().0;
            client
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut peer = answer_publish(client, code);
            let mut media = [0; 1];
            assert_eq!(peer.socket.read(&mut media).unwrap(), 0);
        });
        let (_tx, rx) = crossbeam_channel::bounded(1);
        let stats = Counters::default();
        let error = target
            .publish(q, &rx, &stats, &AtomicBool::new(false))
            .unwrap_err();
        assert_eq!(error.kind(), expected);
        assert!(!stats.live.load(Relaxed));
        assert_eq!(stats.sent.load(Relaxed), 0);
        server.join().unwrap();
    }
}

#[cfg(all(test, unix))]
#[test]
#[ignore = "uses openssl to create an ephemeral local certificate"]
fn encrypted_publish_checks_the_certificate() {
    use super::{Endpoint, Quality};
    use native_tls::{Certificate, Identity, TlsAcceptor, TlsConnector};
    use std::{fs, net::TcpListener, process::Command, thread};
    let d = std::env::temp_dir().join(format!("capture-tls-{}", std::process::id()));
    fs::create_dir(&d).unwrap();
    let cert = d.join("local.pem");
    let key = d.join("local.key");
    let cmd = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost",
            "-keyout",
        ])
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .output()
        .unwrap();
    assert!(cmd.status.success());
    let identity =
        Identity::from_pkcs8(&fs::read(&cert).unwrap(), &fs::read(&key).unwrap()).unwrap();
    let authority = Certificate::from_pem(&fs::read(&cert).unwrap()).unwrap();
    fs::remove_dir_all(d).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let acceptor = TlsAcceptor::new(identity).unwrap();
        let first = listener.accept().unwrap().0;
        assert!(acceptor.accept(first).is_err());
        let next = listener.accept().unwrap().0;
        next.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let tls = acceptor.accept(next).unwrap();
        let mut w = answer_publish(tls, "NetStream.Publish.Start");
        w.receive().unwrap();
        w.receive().unwrap();
        w.receive().unwrap();
        assert!(w
            .channels
            .iter()
            .any(|ch| ch.body == [0x17, 1, 0, 0, 0, 7, 9, 12]));
    });
    let connect = || {
        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        stream
    };
    assert!(TlsConnector::new()
        .unwrap()
        .connect("localhost", connect())
        .is_err());
    let mut client = TlsConnector::builder()
        .add_root_certificate(authority)
        .build()
        .unwrap()
        .connect("localhost", connect())
        .unwrap();
    handshake(&mut client).unwrap();
    let mut w = Wire::new(client);
    let endpoint = Endpoint::new("rtmps://localhost/live", "local-key").unwrap();
    let q = Quality {
        width: 1280,
        height: 720,
        fps: 30,
        audio: 96000,
        bitrate: 2500000,
    };
    let id = super::start(&mut w, &endpoint, q).unwrap();
    assert_eq!(id, 5);
    w.write(6, 9, id, 0, &[0x17, 1, 0, 0, 0], &[7, 9, 12])
        .unwrap();
    server.join().unwrap();
}
