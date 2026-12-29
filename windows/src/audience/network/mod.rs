//! Audience clients. Interactive chat actions use direct broadcaster grants.
//! Each provider runs on its own worker, independent of capture and controls.
mod actions;
mod emotes;
pub use emotes::Emotes;
mod streamerbot;
pub use streamerbot::StreamerBot;
pub mod subscribers;
mod tikfinity;
mod tiktok;
mod twitch;
mod youtube;
use super::{Board, Channel, Event};
use serde_json::Value;
use std::{
    io::{ErrorKind, Read},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{protocol::WebSocketConfig, Error as WsError, Message, WebSocket};
pub use twitch::{pair, Login, Pairing};

pub type Shared = Arc<Mutex<Board>>;
pub type SecretUpdate = fn(&Login, &Login) -> bool;

#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn stop(&self) {
        self.0.store(true, Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Relaxed)
    }
    fn wait(&self, duration: Duration) -> bool {
        let until = Instant::now() + duration;
        while !self.stopped() {
            let time = until.saturating_duration_since(Instant::now());
            if time.is_zero() {
                return true;
            }
            thread::park_timeout(time.min(Duration::from_secs(2)));
        }
        false
    }
}

#[derive(Clone)]
struct Worker {
    board: Shared,
    cancel: Cancel,
}
impl Worker {
    fn with(&self, edit: impl FnOnce(&mut Board)) {
        if let Ok(mut b) = self.board.lock() {
            if !self.cancel.stopped() {
                let previous = (b.channels, b.history.views);
                edit(&mut b);
                if (b.channels, b.history.views) != previous {
                    b.revision = b.revision.wrapping_add(1);
                }
                b.sample_viewers(Instant::now());
            }
        }
    }
    fn status(&self, n: usize, status: &'static str) {
        self.with(|b| {
            b.channels[n] = Channel {
                count: None,
                status,
            }
        });
    }
    fn message(&self, e: Event) {
        self.with(|b| b.apply(e));
    }
}

#[derive(Default)]
pub struct Connection {
    pub board: Shared,
    cancel: Cancel,
    threads: Vec<JoinHandle<()>>,
    tiktok: Option<tiktok::Reader>,
}
impl Connection {
    fn new(board: Shared) -> Self {
        Self {
            board,
            cancel: Cancel::default(),
            threads: Vec::new(),
            tiktok: None,
        }
    }

    pub fn start(
        board: Shared,
        twitch: Option<Login>,
        refresh: SecretUpdate,
        videos: Vec<String>,
        key: Option<String>,
    ) -> Self {
        let mut connection = Self::new(board);
        if let Some(login) = twitch {
            connection.spawn("Twitch", 0..1, move |worker, api| {
                twitch::run(worker, api, login, refresh)
            });
        }
        if !videos.is_empty() {
            let n = videos.len().min(2);
            connection.spawn("YouTube", 1..n + 1, move |worker, api| match key {
                Some(key) => youtube::run(worker, api, videos, key),
                None => {
                    for i in 1..n + 1 {
                        worker.status(i, "Add API key")
                    }
                }
            });
        }
        connection
    }
    fn spawn(
        &mut self,
        name: &str,
        slots: std::ops::Range<usize>,
        job: impl FnOnce(Worker, Api) + Send + 'static,
    ) {
        let indices = slots.clone();
        self.spawn_worker(name, slots, move |task| {
            if let Some(api) = Api::new() {
                job(task, api)
            } else {
                for n in indices {
                    task.status(n, "TLS unavailable")
                }
            }
        });
    }
    fn spawn_worker(
        &mut self,
        name: &str,
        slots: std::ops::Range<usize>,
        job: impl FnOnce(Worker) + Send + 'static,
    ) {
        let worker = Worker {
            board: self.board.clone(),
            cancel: self.cancel.clone(),
        };
        let task = worker.clone();
        for n in slots.clone() {
            worker.status(n, "Connecting")
        }
        match thread::Builder::new()
            .name(name.into())
            .spawn(move || job(task))
        {
            Ok(thread) => self.threads.push(thread),
            Err(_) => {
                for n in slots {
                    worker.status(n, "Cannot start")
                }
            }
        }
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.tiktok = None;
        self.cancel.stop();
        for h in &self.threads {
            h.thread().unpark()
        }
        if let Ok(mut board) = self.board.lock() {
            board.offline();
        }
        // Blocking DNS/TLS work may still be unwinding. It has no reference to
        // a window, credentials in the UI, or a subsequent session.
    }
}

struct Api {
    http: ureq::Agent,
    tls: native_tls::TlsConnector,
    #[cfg(test)]
    local: Option<String>,
}
impl Api {
    fn new() -> Option<Self> {
        let tls = native_tls::TlsConnector::new().ok()?;
        let http = ureq::AgentBuilder::new()
            .https_only(true)
            .redirects(0)
            .tls_connector(Arc::new(tls.clone()))
            .user_agent(concat!("CaptureStudio/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(9))
            .build();
        Some(Self {
            http,
            tls,
            #[cfg(test)]
            local: None,
        })
    }
    fn request(&self, method: &str, url: &str) -> ureq::Request {
        #[cfg(test)]
        if let Some(server) = &self.local {
            let path = url::Url::parse(url).unwrap().path().to_string();
            return self.http.request(method, &format!("{server}{path}"));
        }
        self.http.request(method, url)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Network,
    Expired,
    Denied,
    Limit,
    Pending,
    Slow,
    Invalid,
}
type Result<T> = std::result::Result<T, Failure>;
fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(16_384)
        .write_buffer_size(4096)
        .max_write_buffer_size(65536)
        .max_message_size(Some(256 * 1024))
        .max_frame_size(Some(256 * 1024))
}

fn local_socket(port: u16, endpoint: &str) -> Result<WebSocket<std::net::TcpStream>> {
    use std::net::{Ipv4Addr, TcpStream};
    use tungstenite::client::client_with_config;
    let addr = (Ipv4Addr::LOCALHOST, port).into();
    let timeout = Duration::from_secs(3);
    let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|_| Failure::Network)?;
    tcp.set_write_timeout(Some(timeout))
        .map_err(|_| Failure::Network)?;
    tcp.set_read_timeout(Some(timeout))
        .map_err(|_| Failure::Network)?;
    let url = format!("ws://{addr}{endpoint}");
    let (socket, _) =
        client_with_config(url, tcp, Some(socket_config())).map_err(|_| Failure::Invalid)?;
    socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| Failure::Network)?;
    Ok(socket)
}

fn read_socket<S: std::io::Read + std::io::Write>(ws: &mut WebSocket<S>) -> Result<Option<Value>> {
    match ws.read() {
        Ok(Message::Text(text)) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| Failure::Invalid),
        Ok(Message::Close(_)) => Err(Failure::Network),
        Ok(_) => Ok(None),
        Err(WsError::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Ok(None)
        }
        Err(_) => Err(Failure::Network),
    }
}

fn json(response: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    let reply = match response {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return Err(Failure::Network),
    };
    let code = reply.status();
    if code == 401 {
        return Err(Failure::Expired);
    }
    if code == 429 {
        return Err(Failure::Limit);
    }
    if code >= 500 {
        return Err(Failure::Network);
    }
    const MAX: u64 = 1024 * 1024;
    let mut data = Vec::new();
    reply
        .into_reader()
        .take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| Failure::Network)?;
    if data.len() > MAX as usize {
        return Err(Failure::Invalid);
    }
    let body: Value = serde_json::from_slice(&data).map_err(|_| Failure::Invalid)?;
    if (200..300).contains(&code) && body.is_object() {
        return Ok(body);
    }
    if matches!(
        body["error"]["errors"][0]["reason"].as_str(),
        Some("quotaExceeded" | "rateLimitExceeded" | "dailyLimitExceeded")
    ) {
        return Err(Failure::Limit);
    }
    match body["message"].as_str().or_else(|| body["error"].as_str()) {
        Some("authorization_pending") => Err(Failure::Pending),
        Some("slow_down") => Err(Failure::Slow),
        _ => Err(Failure::Denied),
    }
}
fn value<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.chars().any(|c| c.is_control()))
        .ok_or(Failure::Invalid)
}

#[cfg(test)]
fn fake(replies: Vec<(u16, Value)>) -> (Api, JoinHandle<Vec<String>>) {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let local = format!("http://{}", server.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for (code, body) in replies {
            let (mut client, _) = server.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut client);
            let mut data = String::new();
            while !data.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut data).unwrap() > 0)
            }
            let size: usize = data
                .lines()
                .filter_map(|s| s.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
                .map(|(_, n)| n.trim().parse().unwrap())
                .unwrap_or_default();
            let mut buf = vec![0; size];
            reader.read_exact(&mut buf).unwrap();
            data.push_str(std::str::from_utf8(&buf).unwrap());
            requests.push(data);
            let text = body.to_string();
            write!(client,"HTTP/1.1 {code} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",text.len()).unwrap();
        }
        requests
    });
    let mut api = Api::new().unwrap();
    api.http = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(3))
        .build();
    api.local = Some(local);
    (api, thread)
}
