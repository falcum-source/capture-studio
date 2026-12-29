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
    fn finish(&mut self) {}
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

    fn finish(&mut self) {
        // Send close_notify before the underlying TCP half-close.
        let _ = self.shutdown();
        self.get_mut().finish();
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
    let transaction = args
        .strip_prefix(&[0])
        .and_then(|n| n.get(..8))
        .map(|n| f64::from_be_bytes(n.try_into().unwrap()));
    match name {
        // releaseStream and FCPublish are optional legacy calls. Some
        // servers don't implement them. Never treat their _error as a
        // publish success, and still require createStream and Publish.Start.
        b"_error"
            if matches!(transaction, Some(2. | 3.))
                && !contains(b"BadName")
                && !contains(b"Denied")
                && !contains(b"Rejected") =>
        {
            Ok(Reply::Other)
        }
        b"_error" => Ok(Reply::Rejected),
        b"_result" => {
            let Some(transaction) = transaction else {
                return Ok(Reply::Other);
            };
            if transaction == 1. {
                return Ok(Reply::Connected);
            }
            if transaction == 4. {
                // A vacant command object can be null, undefined or an
                // empty AMF object. Only accept a complete numeric ID.
                let value = match &args[9..] {
                    [5 | 6, 0, rest @ ..] | [3, 0, 0, 9, 0, rest @ ..] => rest,
                    _ => return Err(invalid()),
                };
                let bytes = value.get(..8).ok_or_else(invalid)?;
                let id = f64::from_be_bytes(bytes.try_into().unwrap());
                if !(1.0..=u32::MAX as f64).contains(&id) || id.fract() != 0. {
                    return Err(invalid());
                }
                return Ok(Reply::Created(id as u32));
            }
            Ok(Reply::Other)
        }
        b"onStatus" | b"onFCPublish"
            if contains(b"BadName") || contains(b"Denied") || contains(b"Rejected") =>
        {
            Ok(Reply::Rejected)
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
                || contains(b"InvalidApp")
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
    /// Commands must reach the peer immediately, before awaiting a reply.
    pub fn write(
        &mut self,
        id: u8,
        kind: u8,
        stream: u32,
        time: u32,
        prefix: &[u8],
        data: &[u8],
    ) -> io::Result<()> {
        self.queue(id, kind, stream, time, prefix, data)?;
        self.send_batch(kind == 20)
    }

    /// Append to the bounded chunk buffer. Only already available media
    /// messages are combined, never a later frame or a control exchange.
    pub fn queue(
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
        Ok(())
    }

    pub fn flush_media(&mut self) -> io::Result<()> {
        self.send_batch(false)
    }

    pub fn finish(mut self) {
        self.socket.finish();
    }

    fn send_batch(&mut self, command: bool) -> io::Result<()> {
        let buf = &mut self.batch;
        if buf.is_empty() {
            return Ok(());
        }
        let sent = self.socket.write_all(buf).and_then(|_| self.socket.flush());
        // Do not keep a key in the reusable output buffer after AMF commands.
        if command {
            buf.fill(0);
        }
        buf.clear();
        sent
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
        writes: usize,
        flushes: usize,
    }
    impl Write for Mock {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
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
    fn combining_ready_media_preserves_chunk_bytes_and_limits_socket_writes() {
        let (mut separate, mut together) = pair();
        separate.write_chunk = OUT;
        together.write_chunk = OUT;
        for (stream, n) in [(6, 48), (6, 16_000), (4, 420), (7, 440)] {
            let data = vec![stream; n];
            let kind = if stream == 6 { 9 } else { 8 };
            separate
                .write(stream, kind, 1, EXT + 10, &[3; 5], &data)
                .unwrap();
            together
                .queue(stream, kind, 1, EXT + 10, &[3; 5], &data)
                .unwrap();
        }
        together.flush_media().unwrap();
        assert_eq!(separate.socket.sent, together.socket.sent);
        assert_eq!((separate.socket.writes, separate.socket.flushes), (4, 4));
        assert_eq!((together.socket.writes, together.socket.flushes), (1, 1));
        let capacity = together.batch.capacity();
        let data = vec![17; 6 * capacity];
        separate.write(6, 9, 1, 20, &[4; 5], &data).unwrap();
        together.queue(6, 9, 1, 20, &[4; 5], &data).unwrap();
        together.flush_media().unwrap();
        assert_eq!(together.batch.capacity(), capacity);
        assert_eq!(separate.socket.sent, together.socket.sent);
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
    fn builtins_only_send_the_key_at_publish_and_require_acceptance() {
        use super::super::{routes, start, Amf};
        for site in [1, 2] {
            let mut doc = crate::studio::Studio::default();
            doc.outputs.streams[0].site = site;
            let key = b"synthetic-only";
            let endpoints = routes(&doc, |_| Some(key.to_vec())).unwrap();
            let target = endpoints[0].as_ref().unwrap();
            let (mut server, mut client) = pair();
            Amf::command("_result", 1).send(&mut server, 0).unwrap();
            Amf::command("onBWDone", 0).send(&mut server, 0).unwrap();
            let mut created = Amf::command("_result", 4);
            created.null();
            created.number(1.);
            created.send(&mut server, 0).unwrap();
            let mut denied = Amf::command("onStatus", 0);
            denied.null();
            denied.object();
            denied.name("code", "NetStream.Publish.BadName");
            denied.end();
            denied.send(&mut server, 1).unwrap();
            client.socket.input = Cursor::new(server.socket.sent);
            let error = start(&mut client, target, doc.quality()).unwrap_err();
            assert!(error.rejected());
            assert_eq!(error.label(), "Publish rejected");
            let sent = &client.socket.sent;
            assert_eq!(sent.windows(key.len()).filter(|w| *w == key).count(), 1);
            let includes = |name: &str| sent.windows(name.len()).any(|w| w == name.as_bytes());
            assert!(includes("createStream") && includes("publish"));
            assert!(
                !includes("releaseStream") && !includes("FCPublish") && !includes("onMetaData")
            );
        }
    }

    #[test]
    fn tiktok_publishes_the_complete_signed_key_once_and_sends_portrait_metadata() {
        use super::super::{routes, start, Amf, Codec};
        use crate::studio::{Studio, TIKTOK};
        let mut doc = Studio::read("", || 2);
        let d = &mut doc.outputs.streams[0];
        d.site = TIKTOK;
        d.profile.vertical = true;
        d.server = "rtmps://ingest.example.test:443/game/".into();
        d.codec = Codec::Hevc;
        d.vod = Some(2);
        doc.normalise();
        let key = format!(
            "stream-synthetic?region=test&token={}+%2F=",
            "x".repeat(512)
        );
        let blob = doc.outputs.streams[0].credential_blob(&key);
        let endpoints = routes(&doc, |_| Some(blob.clone())).unwrap();
        let target = endpoints[0].as_ref().unwrap();
        assert!(target.tls && !target.vod && !target.legacy_commands);
        assert_eq!(target.app, "game");
        assert_eq!(target.codec, Codec::H264);
        let (mut server, mut client) = pair();
        Amf::command("_result", 1).send(&mut server, 0).unwrap();
        let mut created = Amf::command("_result", 4);
        created.null();
        created.number(1.);
        created.send(&mut server, 0).unwrap();
        let mut accepted = Amf::command("onStatus", 0);
        accepted.null();
        accepted.object();
        accepted.name("code", "NetStream.Publish.Start");
        accepted.end();
        accepted.send(&mut server, 1).unwrap();
        client.socket.input = Cursor::new(server.socket.sent);
        assert_eq!(start(&mut client, target, doc.quality()).unwrap(), 1);
        let sent = &client.socket.sent;
        assert_eq!(
            sent.windows(key.len())
                .filter(|w| *w == key.as_bytes())
                .count(),
            1
        );
        for (name, value) in [
            ("width", 720.),
            ("height", 1280.),
            ("framerate", 30.),
            ("videocodecid", 7.),
            ("audiocodecid", 10.),
        ] {
            let mut field = Amf::new();
            field.numeric(name, value);
            assert!(sent.windows(field.0.len()).any(|w| w == field.0));
        }
        doc.outputs.streams[0].server = "rtmp://other.example.test/game".into();
        let error = routes(&doc, |_| Some(blob.clone())).err().unwrap();
        assert!(
            error.contains("TikTok")
                && !error.contains("example.test")
                && !error.contains("synthetic")
        );
        assert!(routes(&doc, |_| Some(key.as_bytes().to_vec())).is_err());
    }

    #[test]
    fn only_youtube_advertises_the_selected_enhanced_codec() {
        use super::super::{connect, metadata, routes, video_header, Amf, Codec, Kind};
        for (site, codec, expected, config, key, delta) in [
            (
                2,
                Codec::Av1,
                Some(*b"av01"),
                *b"\x90av01",
                *b"\x91av01",
                *b"\xa1av01",
            ),
            (
                2,
                Codec::Hevc,
                Some(*b"hvc1"),
                *b"\x90hvc1",
                *b"\x93hvc1",
                *b"\xa3hvc1",
            ),
            (
                2,
                Codec::H264,
                None,
                [23, 0, 0, 0, 0],
                [23, 1, 0, 0, 0],
                [39, 1, 0, 0, 0],
            ),
            (
                1,
                Codec::Av1,
                None,
                [23, 0, 0, 0, 0],
                [23, 1, 0, 0, 0],
                [39, 1, 0, 0, 0],
            ),
        ] {
            let mut doc = crate::studio::Studio::default();
            doc.outputs.streams[0].site = site;
            doc.outputs.streams[0].codec = codec;
            let endpoints = routes(&doc, |_| Some(b"synthetic-only".to_vec())).unwrap();
            let target = endpoints[0].as_ref().unwrap();
            let (mut server, mut client) = pair();
            Amf::command("_result", 1).send(&mut server, 0).unwrap();
            client.socket.input = Cursor::new(server.socket.sent);
            connect(&mut client, target).unwrap();
            metadata(&mut client, 7, doc.quality(), target).unwrap();
            let sent = &client.socket.sent;
            let includes = |v: &[u8]| sent.windows(v.len()).any(|w| w == v);
            assert_eq!(includes(b"fourCcList"), expected.is_some());
            if let Some(code) = expected {
                let mut ad = b"fourCcList\x0a\0\0\0\x01\x02\0\x04".to_vec();
                ad.extend_from_slice(&code);
                assert!(includes(&ad));
            }
            let mut field = b"videocodecid\0".to_vec();
            field.extend_from_slice(&(expected.map_or(7, u32::from_be_bytes) as f64).to_be_bytes());
            assert!(includes(&field));
            assert_eq!(video_header(target.codec, Kind::Config), config);
            assert_eq!(video_header(target.codec, Kind::Key), key);
            assert_eq!(video_header(target.codec, Kind::Video), delta);
        }
    }

    #[test]
    fn optional_commands_cannot_authorize_or_block_a_valid_publish() {
        use super::super::{start, Amf, Endpoint};
        let (mut server, mut client) = pair();
        Amf::command("_result", 1).send(&mut server, 0).unwrap();
        for id in [2, 3] {
            let mut unsupported = Amf::command("_error", id);
            unsupported.null();
            unsupported.text(b"Method not found");
            unsupported.send(&mut server, 0).unwrap();
        }
        let mut created = Amf::command("_result", 4);
        created.object();
        created.end();
        created.number(17.);
        created.send(&mut server, 0).unwrap();
        let mut published = Amf::command("onStatus", 0);
        published.null();
        published.object();
        published.name("code", "NetStream.Publish.Start");
        published.end();
        published.send(&mut server, 17).unwrap();
        client.socket.input = Cursor::new(server.socket.sent);
        let target = Endpoint::new("rtmps://example.test/live", "local-key").unwrap();
        let q = crate::studio::Studio::default().quality();
        assert_eq!(start(&mut client, &target, q).unwrap(), 17);
        for id in [0, 1, 4, 5] {
            assert_eq!(
                command(&Amf::command("_error", id).0).unwrap(),
                Reply::Rejected
            );
        }
        let mut denied = Amf::command("_error", 3);
        denied.text(b"NetStream.Publish.Denied");
        assert_eq!(command(&denied.0).unwrap(), Reply::Rejected);
        let mut early = Amf::command("onFCPublish", 0);
        early.text(b"NetStream.Publish.Start");
        assert_eq!(command(&early.0).unwrap(), Reply::Other);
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

#[cfg(test)]
#[test]
fn reconnect_after_disconnect_but_stop_on_rejection() {
    use super::{Counters, Endpoint};
    use std::{
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering::Relaxed},
        thread,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("rtmp://{}/live", listener.local_addr().unwrap());
    let target = Endpoint::new(&host, "synthetic-only").unwrap();
    let server = thread::spawn(move || {
        for code in ["NetStream.Publish.Start", "NetStream.Publish.BadName"] {
            let client = listener.accept().unwrap().0;
            client
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut peer = answer_publish(client, code);
            if code.ends_with("Start") {
                // Read metadata and AAC configuration before dropping the socket.
                peer.receive().unwrap();
                peer.receive().unwrap();
            }
        }
    });
    let (_tx, rx) = crossbeam_channel::bounded(1);
    let stats = Counters::default();
    let mut attempts = Vec::new();
    let q = crate::studio::Studio::default().quality();
    let failure = target
        .publish_with_retries(q, &rx, &stats, &AtomicBool::new(false), |n, e| {
            assert!(!stats.live.load(Relaxed));
            assert!(stats.request_key.swap(false, Relaxed));
            attempts.push((n, e.label()));
        })
        .unwrap_err();
    assert_eq!(attempts, [(1, "Stream disconnected")]);
    assert!(failure.rejected());
    assert!(!stats.live.load(Relaxed) && !stats.request_key.load(Relaxed));
    server.join().unwrap();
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

#[test]
fn shared_video_sends_separate_twitch_live_and_vod_aac_but_only_one_mix_elsewhere() {
    use super::{metadata, routes, send_media, ASC};
    use crate::{
        media::{Counters, Fanout, Kind},
        studio::Studio,
    };
    use std::{
        net::TcpListener,
        sync::{
            atomic::{AtomicBool, Ordering::Relaxed},
            Arc,
        },
        thread,
    };

    let mut doc = Studio::default();
    doc.outputs.streams[0].site = 1;
    doc.outputs.streams[0].track = 3;
    doc.outputs.streams[0].vod = Some(5);
    doc.outputs.streams[1].site = 2;
    doc.outputs.streams[1].track = 5;
    doc.outputs.streams[1].vod = Some(3);
    let targets = routes(&doc, |_| Some(b"test".to_vec())).unwrap();
    assert!(!targets[1].as_ref().unwrap().vod);
    let twitch = targets[0].as_ref().unwrap();
    assert!(twitch.vod);
    let mut fanout = Fanout::new(4_000_000);
    let mut attach = |track, vod, live| {
        let stats = Arc::<Counters>::default();
        stats.live.store(live, Relaxed);
        let rx = fanout.add_routed(stats.clone(), track, vod);
        (stats, rx)
    };
    let (stats, rx) = attach(3, Some(5), false);
    let (_, youtube) = attach(5, None, true);
    let (_, disk) = attach(2, None, true);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut peer = Wire::new(listener.accept().unwrap().0);
    peer.socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut sender = Wire::new(socket);
    sender.enlarge().unwrap();
    metadata(&mut sender, 1, doc.quality(), twitch).unwrap();
    thread::scope(|scope| {
        let publish =
            scope.spawn(|| send_media(sender, 1, twitch, &rx, &stats, &AtomicBool::new(false)));
        let start = Instant::now();
        while !stats.request_key.load(Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::yield_now();
        }
        assert_eq!(fanout.audio(5, 0, &[99]), 0);
        fanout.send(Kind::Config, 10_000, 0, &[1]);
        fanout.send(Kind::Key, 10_000, 0, &[2]);
        assert_eq!(fanout.audio(3, 32_000, &[30]), 1);
        assert_eq!(fanout.audio(5, 31_000, &[50]), 2);
        assert_eq!(fanout.audio(2, 31_000, &[20]), 1);
        assert_eq!(fanout.audio(0, 31_000, &[0]), 0);
        // A missing video reference must block predicted pictures without
        // muting either independent AAC track on an established connection.
        fanout.wait_for_key();
        assert_eq!(fanout.send(Kind::Video, 50_000, 1, &[9]), 0);
        assert_eq!(fanout.audio(3, 53_000, &[31]), 1);
        assert_eq!(fanout.audio(5, 52_000, &[51]), 2);
        drop(fanout);
        publish.join().unwrap().unwrap();
    });
    let config = |prefix: &[u8]| [prefix, &ASC].concat();
    peer.receive().unwrap(); // Set Chunk Size
    peer.receive().unwrap(); // metadata
    for (id, body) in [(4, config(&[0xaf, 0])), (7, config(b"\x95\x00mp4a\x01"))] {
        peer.receive().unwrap();
        let ch = peer.channels.iter().find(|c| c.id == id).unwrap();
        assert_eq!((ch.kind, &ch.body), (8, &body));
    }
    peer.receive().unwrap(); // AVC header
    peer.receive().unwrap(); // keyframe
    for (id, ms, body) in [
        (4, 22, &[0xaf, 1, 30][..]),
        (7, 21, &b"\x95\x01mp4a\x01\x32"[..]),
        (4, 43, &[0xaf, 1, 31][..]),
        (7, 42, &b"\x95\x01mp4a\x01\x33"[..]),
    ] {
        let header = peer.header::<12>().unwrap();
        assert_eq!(
            header,
            [id, 0, 0, ms, 0, 0, body.len() as u8, 8, 1, 0, 0, 0]
        );
        let mut bytes = vec![0; body.len()];
        peer.socket.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, body);
    }
    for (receiver, samples) in [(youtube, &[50, 51][..]), (disk, &[20][..])] {
        let packets: Vec<_> = receiver.try_iter().collect();
        assert_eq!(packets.len(), 2 + samples.len());
        for (packet, sample) in packets[2..].iter().zip(samples) {
            assert_eq!(packet.kind, Kind::Audio);
            assert!(!packet.vod);
            assert_eq!(packet.data.as_slice(), [*sample]);
        }
    }
}

#[test]
fn multistream_delays_one_publish_and_preserves_video_audio_and_vod_timestamps() {
    use super::{Delay, Endpoint};
    use crate::{
        media::{Counters, Fanout, Kind},
        studio::Studio,
    };
    use std::{
        net::TcpListener,
        sync::{
            atomic::{AtomicBool, Ordering::Relaxed},
            Arc,
        },
        thread,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("rtmp://{}/live", listener.local_addr().unwrap());
    let mut target = Endpoint::new(&host, "synthetic-only").unwrap();
    target.vod = true;
    let mut doc = Studio::default();
    doc.outputs.streams[0].site = 1;
    doc.outputs.streams[0].delay_seconds = 1;
    let [Some(delay), _, _] = Delay::prepare(&std::env::temp_dir(), &doc).unwrap() else {
        panic!()
    };
    let stats = Arc::<Counters>::default();
    let mut source = Fanout::new(4_000_000);
    let input = source.subscribe(stats.clone(), 3, Some(5), true);
    let other = Arc::<Counters>::default();
    other.live.store(true, Relaxed);
    let immediate = source.add_routed(other, 3, None);
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    source.send(Kind::Config, 10_000, 0, &[1]);
    source.send(Kind::Key, 10_000, 1, &[2]);
    source.audio(3, 32_000, &[30]);
    source.audio(5, 31_000, &[50]);
    thread::scope(|scope| {
        let client = scope.spawn(|| {
            delay.run(&input, &stats, &stop, |packets| {
                assert!(start.elapsed() >= Duration::from_secs(1));
                target.publish(doc.quality(), packets, &stats, &stop)
            })
        });
        let sent: Vec<_> = immediate.try_iter().map(|p| p.data[0]).collect();
        assert_eq!(sent, [1, 2, 30]);
        listener.set_nonblocking(true).unwrap();
        let socket = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            if start.elapsed() > Duration::from_secs(5) {
                stop.store(true, Relaxed);
                panic!("delayed publisher did not start");
            }
            thread::sleep(Duration::from_millis(5));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut peer = answer_publish(socket, "NetStream.Publish.Start");
        for _ in 0..3 {
            peer.receive().unwrap(); // metadata and two AAC configs
        }
        for (id, kind, ms, payload) in [
            (6, 9, 0, &[0x17, 0, 0, 0, 0, 1][..]),
            (6, 9, 0, &[0x17, 1, 0, 0, 0, 2][..]),
            (4, 8, 22, &[0xaf, 1, 30][..]),
            (7, 8, 21, &b"\x95\x01mp4a\x01\x32"[..]),
        ] {
            let header = peer.header::<12>().unwrap();
            assert_eq!(
                header,
                [id, 0, 0, ms, 0, 0, payload.len() as u8, kind, 5, 0, 0, 0]
            );
            let mut data = vec![0; payload.len()];
            peer.socket.read_exact(&mut data).unwrap();
            assert_eq!(data, payload);
        }
        source.send(Kind::Video, 50_000, 1, &[3]);
        stop.store(true, Relaxed);
        client.join().unwrap().unwrap();
        assert_eq!(stats.sent.load(Relaxed), 4);
    });
}
