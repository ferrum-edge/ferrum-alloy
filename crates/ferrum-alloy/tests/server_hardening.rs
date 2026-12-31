//! Connection hardening over real sockets: a peer that never sends a
//! complete request head, goes idle after a request, or stops taking its
//! response cannot keep a connection slot, on either listener and whatever
//! protocol it starts, upgraded (WebSocket) connections keep theirs, and
//! shutdown leaves no connection, upgraded connection, or HTTP/2 handler
//! behind, including a connection stuck in a TLS handshake.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::routing::{get, post};
use bytes::Bytes;
use ferrum_alloy::config::AlloyConfig;
use ferrum_alloy::{AlloyApp, ServerStats};
use futures_util::StreamExt;
use http::{Request, StatusCode};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

const HEADER_READ_TIMEOUT: Duration = Duration::from_millis(300);
const IDLE_TIMEOUT: Duration = Duration::from_millis(500);
const WRITE_STALL_TIMEOUT: Duration = Duration::from_millis(600);
const BODY_READ_STALL_TIMEOUT: Duration = Duration::from_millis(300);
/// Upper bound for the server to act on a timer or shutdown. Generous, so
/// slow CI hosts do not flake; the defects it catches never resolve at all.
const WITHIN: Duration = Duration::from_secs(5);
const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// An empty SETTINGS frame: with the preface, a valid HTTP/2 connection with
/// no request.
const H2_EMPTY_SETTINGS: &[u8] = &[0, 0, 0, 4, 0, 0, 0, 0, 0];
/// A PING frame, which the server must acknowledge with a PING of its own.
const H2_PING_FRAME: &[u8] = &[0, 0, 8, 6, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
/// The initial HTTP/2 flow-control window, for a stream and a connection.
const H2_INITIAL_WINDOW: u32 = 65_535;
const H2_DATA: u8 = 0x0;
const H2_HEADERS: u8 = 0x1;
const H2_RST_STREAM: u8 = 0x3;
const H2_PING: u8 = 0x6;
const H2_GOAWAY: u8 = 0x7;
const H2_WINDOW_UPDATE: u8 = 0x8;
/// The HTTP/2 `CANCEL` error code.
const H2_CANCEL: u32 = 0x8;
/// The size of each chunk of the endless `/flood` response.
const FLOOD_CHUNK: usize = 16 * 1024;
/// The size of the `/big` response, sent in one chunk.
const BIG_BODY: usize = 2 * 1024 * 1024;
/// The size of the one chunk of the `/burst` response, which then waits for
/// the application forever: more than the initial HTTP/2 window.
const BURST: usize = 128 * 1024;
/// How much a slow reader takes at a time, and how long it waits in between.
const BITE: usize = 16 * 1024;
/// Keep each pause well below the configured idle timeout, with room for CI
/// scheduling delays, while making the complete body take several timeouts.
const PAUSE: Duration = Duration::from_millis(IDLE_TIMEOUT.as_millis() as u64 / 8);

fn router() -> Router {
    Router::new()
        .route("/hello", get(|| async { "hello" }))
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(HEADER_READ_TIMEOUT * 3).await;
                "slow"
            }),
        )
        .route(
            "/forever",
            get(|| async {
                let (mut sender, body) =
                    http_body_util::channel::Channel::<Bytes, Infallible>::new(1);
                tokio::spawn(async move {
                    let tick = Bytes::from_static(b"tick\n");
                    while sender.send_data(tick.clone()).await.is_ok() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                });
                Body::new(body)
            }),
        )
        .route(
            "/flood",
            get(|| async {
                let (mut sender, body) =
                    http_body_util::channel::Channel::<Bytes, Infallible>::new(1);
                tokio::spawn(async move {
                    let chunk = Bytes::from(vec![b'x'; FLOOD_CHUNK]);
                    while sender.send_data(chunk.clone()).await.is_ok() {}
                });
                Body::new(body)
            }),
        )
        .route("/big", get(big))
        .route("/burst", get(burst))
        .route("/once", get(once))
        .route(
            "/echo",
            post(|body: Bytes| async move { body.len().to_string() }),
        )
        .route(
            "/slowread",
            post(|body: Body| async move {
                // The handler does other work before it starts reading:
                // that time is not the peer stalling.
                tokio::time::sleep(BODY_READ_STALL_TIMEOUT * 3).await;
                let collected = body.collect().await.unwrap().to_bytes();
                collected.len().to_string()
            }),
        )
}

/// A response of [`BIG_BODY`] bytes in one chunk.
async fn big() -> Bytes {
    Bytes::from(vec![b'x'; BIG_BODY])
}

/// A response of one [`BURST`] byte chunk that then waits for the
/// application forever.
async fn burst() -> Body {
    chunk_then_wait(Bytes::from(vec![b'x'; BURST]))
}

/// A response of one short chunk that then waits for the application
/// forever.
async fn once() -> Body {
    chunk_then_wait(Bytes::from_static(b"tick\n"))
}

/// A response body that produces `chunk` and then waits for the application
/// forever.
fn chunk_then_wait(chunk: Bytes) -> Body {
    let chunk = futures_util::stream::once(async move { Ok::<_, Infallible>(chunk) });
    Body::from_stream(chunk.chain(futures_util::stream::pending()))
}

/// [`router`] with `/ws`, a WebSocket echo session that ignores shutdown and
/// sets `ended` when it ends.
fn websocket_router(ended: Arc<AtomicBool>) -> Router {
    use axum::extract::ws::{Message, WebSocketUpgrade};
    router().route(
        "/ws",
        get(move |upgrade: WebSocketUpgrade| {
            let ended = Arc::clone(&ended);
            async move {
                upgrade.on_upgrade(|mut socket| async move {
                    let _ended = SetOnDrop(ended);
                    while let Some(Ok(message)) = socket.recv().await {
                        if let Message::Text(text) = message {
                            let _ = socket
                                .send(Message::Text(format!("echo:{text}").into()))
                                .await;
                        }
                    }
                })
            }
        }),
    )
}

/// Opens a WebSocket session on `/ws`.
async fn open_websocket(addr: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            b"GET /ws HTTP/1.1\r\nhost: t\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\nsec-websocket-version: 13\r\n\r\n",
        )
        .await
        .unwrap();
    let mut head = vec![0u8; 1024];
    let n = stream.read(&mut head).await.unwrap();
    let text = String::from_utf8_lossy(&head[..n]);
    assert!(text.starts_with("HTTP/1.1 101"), "{text}");
    stream
}

/// Sends `text` (at most 125 bytes) on a WebSocket session and returns the
/// text of the reply.
async fn echo(session: &mut TcpStream, text: &str) -> String {
    let mask = [1u8, 2, 3, 4];
    let mut frame = vec![0x81, 0x80 | text.len() as u8];
    frame.extend_from_slice(&mask);
    let masked = text.bytes().zip(mask.iter().cycle());
    frame.extend(masked.map(|(byte, key)| byte ^ key));
    session.write_all(&frame).await.unwrap();
    let mut reply = [0u8; 128];
    let n = tokio::time::timeout(WITHIN, session.read(&mut reply))
        .await
        .expect("the session answers")
        .unwrap();
    assert!(n >= 2, "a reply frame arrived ({n} bytes)");
    String::from_utf8_lossy(&reply[2..n]).into_owned()
}

/// The application listener's counters, rendered as `/metrics` renders them.
fn app_metrics(stats: &ServerStats) -> String {
    ServerStats::render_prometheus(&[("app", stats)])
}

fn hardened() -> AlloyConfig {
    let mut config = support::config();
    config.server.header_read_timeout_ms = HEADER_READ_TIMEOUT.as_millis() as u64;
    config
}

fn idle_limited() -> AlloyConfig {
    let mut config = hardened();
    config.server.idle_timeout_ms = IDLE_TIMEOUT.as_millis() as u64;
    config
}

fn write_stall_limited() -> AlloyConfig {
    let mut config = hardened();
    config.server.write_stall_timeout_ms = WRITE_STALL_TIMEOUT.as_millis() as u64;
    config
}

fn body_stall_limited() -> AlloyConfig {
    let mut config = hardened();
    config.server.body_read_stall_timeout_ms = BODY_READ_STALL_TIMEOUT.as_millis() as u64;
    // The headers deadline would also bound these uploads; disable it so
    // only the body read stall timeout can close the connection.
    config.server.request_timeout_ms = 0;
    config.server.idle_timeout_ms = 60_000;
    config
}

/// A HEADERS frame for `GET path` on stream 1 that ends the stream.
fn h2_get(path: &str) -> Vec<u8> {
    h2_get_on(1, path)
}

/// A HEADERS frame for `GET path` on `stream` that ends the stream: HPACK
/// indexed `:method: GET` and `:scheme: http`, then literal `:path` and
/// `:authority` without indexing, so it needs no HPACK state.
fn h2_get_on(stream: u32, path: &str) -> Vec<u8> {
    let mut block = vec![0x82, 0x86];
    for (index, value) in [(0x04, path), (0x01, "localhost")] {
        block.push(index);
        block.push(value.len() as u8);
        block.extend_from_slice(value.as_bytes());
    }
    let mut frame = (block.len() as u32).to_be_bytes()[1..].to_vec();
    // Type HEADERS, flags END_STREAM | END_HEADERS.
    frame.extend_from_slice(&[H2_HEADERS, 0x5]);
    frame.extend_from_slice(&stream.to_be_bytes());
    frame.extend_from_slice(&block);
    frame
}

/// A frame of `kind` on `stream` whose payload is `value`, as for
/// RST_STREAM and WINDOW_UPDATE.
fn h2_u32_frame(kind: u8, stream: u32, value: u32) -> Vec<u8> {
    let mut frame = vec![0, 0, 4, kind, 0];
    frame.extend_from_slice(&stream.to_be_bytes());
    frame.extend_from_slice(&value.to_be_bytes());
    frame
}

/// Sets its flag when dropped.
struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn request(uri: &str) -> Request<Empty<Bytes>> {
    Request::get(uri)
        .header("host", "localhost")
        .body(Empty::new())
        .unwrap()
}

/// Waits up to [`WITHIN`] for the server to close `stream` (EOF or reset),
/// discarding anything it sends first.
async fn closed_by_server<S: AsyncRead + Unpin>(stream: &mut S) -> bool {
    let mut buf = [0u8; 1024];
    let closed = async {
        loop {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
        }
    };
    tokio::time::timeout(WITHIN, closed).await.is_ok()
}

/// Reads HTTP/2 frames until the server closes `stream` and returns their
/// types, or `None` when it is still open after [`WITHIN`].
async fn frame_types_until_closed(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut received = Vec::new();
    let read_all = async {
        let mut buf = [0u8; 4096];
        loop {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => received.extend_from_slice(&buf[..n]),
            }
        }
    };
    tokio::time::timeout(WITHIN, read_all).await.ok()?;
    Some(frames(&received).iter().map(|&(kind, _)| kind).collect())
}

/// Like [`frame_types_until_closed`], but sends a PING every 50 ms and never
/// a WINDOW_UPDATE, and returns each frame's type and payload length.
async fn frames_until_closed_pinging<S>(stream: &mut S) -> Option<Vec<(u8, usize)>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut received = Vec::new();
    let read_all = async {
        let mut buf = [0u8; 4096];
        let mut ping = tokio::time::interval(Duration::from_millis(50));
        loop {
            tokio::select! {
                read = stream.read(&mut buf) => match read {
                    Ok(0) | Err(_) => return,
                    Ok(n) => received.extend_from_slice(&buf[..n]),
                },
                _ = ping.tick() => {
                    // The server may have closed the connection already.
                    let _ = stream.write_all(H2_PING_FRAME).await;
                    let _ = stream.flush().await;
                }
            }
        }
    };
    tokio::time::timeout(WITHIN, read_all).await.ok()?;
    Some(frames(&received))
}

/// Reads HTTP/2 frames for `period`, sending a PING every 50 ms and never a
/// WINDOW_UPDATE, and returns each frame's type and payload length, or `None`
/// when the server closes the connection first.
async fn frames_for_pinging(stream: &mut TcpStream, period: Duration) -> Option<Vec<(u8, usize)>> {
    let mut received = Vec::new();
    let until = tokio::time::Instant::now() + period;
    let mut buf = [0u8; 4096];
    let mut ping = tokio::time::interval(Duration::from_millis(50));
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(until) => return Some(frames(&received)),
            read = stream.read(&mut buf) => match read {
                Ok(0) | Err(_) => return None,
                Ok(n) => received.extend_from_slice(&buf[..n]),
            },
            _ = ping.tick() => {
                // The server may have closed the connection already.
                let _ = stream.write_all(H2_PING_FRAME).await;
                let _ = stream.flush().await;
            }
        }
    }
}

/// Reads from `stream` until the complete HTTP/2 DATA frames received carry
/// `len` payload bytes in all.
async fn read_data(stream: &mut TcpStream, len: usize) {
    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    let read_all = async {
        while complete_data(&received) < len {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0, "the connection stays open");
            received.extend_from_slice(&buf[..n]);
        }
    };
    tokio::time::timeout(WITHIN, read_all)
        .await
        .expect("the response data arrived");
}

/// The DATA payload bytes of the complete HTTP/2 frames in `bytes`.
fn complete_data(bytes: &[u8]) -> usize {
    let mut data = 0;
    let mut rest = bytes;
    while rest.len() >= 9 {
        let length = u32::from_be_bytes([0, rest[0], rest[1], rest[2]]) as usize;
        let Some(next) = rest.get(9 + length..) else {
            break;
        };
        if rest[3] == H2_DATA {
            data += length;
        }
        rest = next;
    }
    data
}

/// The type and payload length of each HTTP/2 frame in `bytes`.
fn frames(bytes: &[u8]) -> Vec<(u8, usize)> {
    let mut frames = Vec::new();
    let mut rest = bytes;
    while rest.len() >= 9 {
        let length = u32::from_be_bytes([0, rest[0], rest[1], rest[2]]) as usize;
        frames.push((rest[3], length));
        rest = rest.get(9 + length..).unwrap_or_default();
    }
    frames
}

/// Waits up to [`WITHIN`] for `counter` to become non-zero.
async fn counted(counter: &AtomicU64) {
    let deadline = Instant::now() + WITHIN;
    while counter.load(Ordering::Relaxed) == 0 {
        assert!(Instant::now() < deadline, "not counted within {WITHIN:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Connects with a small receive buffer, so that the server's writes block
/// soon after the client stops reading.
async fn connect_with_small_window(addr: SocketAddr) -> TcpStream {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(16 * 1024).unwrap();
    socket.connect(addr).await.unwrap()
}

/// Binds a loopback listener whose connections have a small send buffer, so
/// that a large response waits in the server rather than in the kernel, and
/// the server keeps writing it for as long as the client reads it.
fn listener_with_small_send_buffer() -> (TcpListener, u32) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_send_buffer_size(16 * 1024).unwrap();
    let effective_send_buffer_size = socket.send_buffer_size().unwrap();
    socket.bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
    (socket.listen(1024).unwrap(), effective_send_buffer_size)
}

/// Reads the HTTP/1.1 response to `GET /big` from `stream`, [`BITE`] bytes
/// at most at a time and [`PAUSE`] apart, and returns how much of its body
/// arrived before it was complete or the connection ended.
async fn read_big_http1_slowly(stream: &mut TcpStream) -> usize {
    read_big_http1(stream, |_| PAUSE).await
}

/// Reads the HTTP/1.1 response to `GET /big` from `stream`, [`BITE`] bytes
/// at most at a time, waiting `pause(reads)` after each read, where `reads`
/// counts the reads so far, and returns how much of its body arrived before
/// it was complete or the connection ended.
async fn read_big_http1(stream: &mut TcpStream, pause: impl Fn(usize) -> Duration) -> usize {
    let mut head = Vec::new();
    let mut body = None;
    let mut buf = vec![0u8; BITE];
    let mut reads = 0;
    loop {
        let n = tokio::time::timeout(WITHIN, stream.read(&mut buf))
            .await
            .expect("the HTTP/1.1 response keeps coming")
            .unwrap_or(0);
        body = match body {
            Some(body) => Some(body + n),
            None => {
                head.extend_from_slice(&buf[..n]);
                let end = head.windows(4).position(|window| window == b"\r\n\r\n");
                end.map(|end| head.len() - end - 4)
            }
        };
        if n == 0 || body >= Some(BIG_BODY) {
            return body.unwrap_or_default();
        }
        reads += 1;
        tokio::time::sleep(pause(reads)).await;
    }
}

/// Reads the HTTP/2 response body of `GET /big`, one DATA frame (at most
/// [`BITE`] bytes) at a time and [`PAUSE`] apart, and returns how much of it
/// arrived before it ended or failed. Once the rest of the body fits in the
/// flow-control window, the server may have written all of it and has
/// nothing left to do, so the reader takes the rest without pausing: the
/// connection is then rightly idle, and is closed after the idle timeout.
async fn read_big_http2_slowly(body: &mut Incoming) -> usize {
    let mut received = 0;
    loop {
        let frame = tokio::time::timeout(WITHIN, body.frame())
            .await
            .expect("the HTTP/2 response keeps coming");
        let Some(Ok(frame)) = frame else {
            return received;
        };
        if let Ok(data) = frame.into_data() {
            received += data.len();
        }
        if BIG_BODY.saturating_sub(received) > H2_INITIAL_WINDOW as usize {
            tokio::time::sleep(PAUSE).await;
        }
    }
}

/// Reads `body` for `period` and then up to one more data frame, failing if
/// the stream ends or fails first.
async fn still_streaming_after(body: &mut Incoming, period: Duration) {
    let until = Instant::now() + period;
    loop {
        let frame = tokio::time::timeout(WITHIN, body.frame())
            .await
            .expect("the stream keeps sending")
            .expect("the stream has not ended")
            .expect("the stream has not failed");
        if frame.is_data() && Instant::now() >= until {
            return;
        }
    }
}

/// One HTTP/1.1 request on a fresh connection; `None` when the connection is
/// closed without a response (for example, at the connection limit).
async fn try_get(addr: SocketAddr, path: &str) -> Option<StatusCode> {
    let tcp = TcpStream::connect(addr).await.ok()?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(tcp)).await.ok()?;
    tokio::spawn(connection);
    let response = sender.send_request(request(path)).await.ok()?;
    Some(response.status())
}

/// Retries until the listener serves a request again, which needs a free
/// connection slot.
async fn served_again(addr: SocketAddr, path: &str) -> StatusCode {
    let deadline = Instant::now() + WITHIN;
    loop {
        let attempt = tokio::time::timeout(Duration::from_secs(2), try_get(addr, path)).await;
        if let Ok(Some(status)) = attempt {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "{addr} did not serve a request again within {WITHIN:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_silent_connection_is_closed_and_releases_its_slot() {
    let mut config = hardened();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut silent = TcpStream::connect(server.addr).await.unwrap();
    let started = Instant::now();
    assert!(
        closed_by_server(&mut silent).await,
        "a connection that sends nothing is closed"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= HEADER_READ_TIMEOUT / 2,
        "closed by the header read timeout, not at once ({elapsed:?})"
    );
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_partial_http2_preface_is_closed_and_releases_its_slot() {
    let mut config = hardened();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut partial = TcpStream::connect(server.addr).await.unwrap();
    partial.write_all(&H2_PREFACE[..16]).await.unwrap();
    assert!(
        closed_by_server(&mut partial).await,
        "a connection that stops inside the HTTP/2 preface is closed"
    );
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_http2_connection_without_a_request_is_closed() {
    let mut config = hardened();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut idle = TcpStream::connect(server.addr).await.unwrap();
    idle.write_all(H2_PREFACE).await.unwrap();
    idle.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    assert!(
        closed_by_server(&mut idle).await,
        "an HTTP/2 connection that never sends HEADERS is closed"
    );
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// A client that pre-warmed an HTTP/2 connection learns from `GOAWAY` that
/// it is closing, so a request it sends at that moment can be retried
/// safely instead of meeting a bare reset.
#[tokio::test]
async fn an_http2_connection_without_a_request_is_sent_goaway() {
    let server = support::start(AlloyApp::new("hardening").router(router()), hardened()).await;
    let mut idle = TcpStream::connect(server.addr).await.unwrap();
    idle.write_all(H2_PREFACE).await.unwrap();
    idle.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    let started = Instant::now();
    let frames = frame_types_until_closed(&mut idle)
        .await
        .expect("the idle HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    assert!(
        frames.contains(&H2_GOAWAY),
        "GOAWAY is sent before the connection closes (frame types: {frames:?})"
    );
    assert!(
        elapsed >= HEADER_READ_TIMEOUT / 2,
        "closed by the header read timeout, not at once ({elapsed:?})"
    );
    assert_eq!(
        server.stats.first_request_timeouts.load(Ordering::Relaxed),
        1
    );
    server.shutdown().await.unwrap();
}

/// A peer that sends one request and then only keeps the connection open is
/// sent `GOAWAY` once no request has been in flight for the idle timeout,
/// and its slot is freed.
#[tokio::test]
async fn an_idle_http2_connection_after_a_request_is_sent_goaway() {
    let mut config = idle_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut idle = TcpStream::connect(server.addr).await.unwrap();
    idle.write_all(H2_PREFACE).await.unwrap();
    idle.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    idle.write_all(&h2_get("/hello")).await.unwrap();
    let started = Instant::now();
    let frames = frame_types_until_closed(&mut idle)
        .await
        .expect("the idle HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    let response = frames.iter().position(|&kind| kind == H2_HEADERS);
    let goaway = frames.iter().position(|&kind| kind == H2_GOAWAY);
    assert!(
        response.is_some() && goaway > response,
        "the request is answered, then GOAWAY is sent (frame types: {frames:?})"
    );
    assert!(
        elapsed >= IDLE_TIMEOUT / 2,
        "closed by the idle timeout, not at once ({elapsed:?})"
    );
    let stats = &server.stats;
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.first_request_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// A well-behaved client that keeps its HTTP/2 connection open after a
/// request is disconnected by the idle timeout, and its slot is freed. A
/// request that runs longer than the idle timeout is not idle time.
#[tokio::test]
async fn an_idle_http2_client_is_disconnected_and_releases_its_slot() {
    let mut config = idle_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let io = TokioIo::new(tcp);
    let (mut sender, connection) = http2::handshake(TokioExecutor::new(), io).await.unwrap();
    let connection = tokio::spawn(connection);
    let slow = format!("http://{}/slow", server.addr);
    let response = sender.send_request(request(&slow)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    // The client keeps `sender`, so only the server can end the connection.
    let closed = tokio::time::timeout(WITHIN, connection).await;
    assert!(closed.is_ok(), "the server closed the idle connection");
    drop(sender);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    let stats = &server.stats;
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 1);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_management_listener_closes_silent_connections_and_frees_its_slots() {
    let server = support::start(AlloyApp::new("hardening").router(router()), hardened()).await;
    // The management listener admits 64 connections: occupy all of them.
    let mut held = Vec::new();
    for _ in 0..64 {
        held.push(TcpStream::connect(server.management).await.unwrap());
    }
    held[0].write_all(&H2_PREFACE[..16]).await.unwrap();
    for stream in &mut held {
        assert!(
            closed_by_server(stream).await,
            "a management connection without a request is closed"
        );
    }
    assert_eq!(
        served_again(server.management, "/livez").await,
        StatusCode::OK
    );
    server.shutdown().await.unwrap();
}

/// The management listener's connection counters reach `/metrics` under the
/// `listener="management"` label, next to the application listener's, with
/// each metric family described once (#290).
#[tokio::test]
async fn the_management_listener_counts_rejected_connections_on_metrics() {
    // The default header read timeout (10 s) keeps the held connections open
    // for the whole test.
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        support::config(),
    )
    .await;
    let mut held = Vec::new();
    for _ in 0..64 {
        held.push(TcpStream::connect(server.management).await.unwrap());
    }
    let mut over = TcpStream::connect(server.management).await.unwrap();
    assert!(
        closed_by_server(&mut over).await,
        "a connection over the management limit is closed"
    );
    drop(held);
    assert_eq!(
        served_again(server.management, "/livez").await,
        StatusCode::OK
    );
    let bearer = format!("Bearer {}", support::TOKEN);
    let metrics = support::fetch_with(
        &server.management_url("/metrics"),
        &[("authorization", &bearer)],
    )
    .await;
    assert_eq!(metrics.status, StatusCode::OK);
    let text = metrics.text();
    let rejected = |listener: &str| -> u64 {
        let prefix = format!("ferrum_alloy_rejected_connections_total{{listener=\"{listener}\"}} ");
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix(prefix.as_str()))
            .unwrap_or_else(|| panic!("no {prefix:?} sample in {text}"));
        line.parse().unwrap()
    };
    assert!(rejected("management") >= 1, "{text}");
    assert_eq!(rejected("app"), 0, "{text}");
    for family in [
        "ferrum_alloy_rejected_connections_total",
        "ferrum_alloy_active_connections",
    ] {
        assert_eq!(
            text.matches(&format!("# TYPE {family} ")).count(),
            1,
            "{family} is described once: {text}"
        );
    }
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn slow_responses_and_idle_http2_connections_are_not_cut() {
    let server = support::start(AlloyApp::new("hardening").router(router()), hardened()).await;
    // HTTP/1.1: the handler takes longer than the header read timeout.
    assert_eq!(try_get(server.addr, "/slow").await, Some(StatusCode::OK));

    // HTTP/2: one connection, idle for longer than the timeout between
    // requests, then a slow request on the same connection.
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let io = TokioIo::new(tcp);
    let (mut sender, connection) = http2::handshake(TokioExecutor::new(), io).await.unwrap();
    tokio::spawn(connection);
    let hello = format!("http://{}/hello", server.addr);
    let response = sender.send_request(request(&hello)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_2);
    tokio::time::sleep(HEADER_READ_TIMEOUT * 3).await;
    let slow = format!("http://{}/slow", server.addr);
    let response = sender.send_request(request(&slow)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// A request stays in flight until its response body ends, not just until
/// its handler returns, so a response stream that outlasts the idle timeout
/// several times over is never cut, on either protocol.
#[tokio::test]
async fn long_response_streams_outlive_the_idle_timeout_on_either_protocol() {
    let server = support::start(AlloyApp::new("hardening").router(router()), idle_limited()).await;
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let (mut sender, connection) = http1::handshake(TokioIo::new(tcp)).await.unwrap();
    tokio::spawn(connection);
    let response = sender.send_request(request("/forever")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_11);
    let mut http1_body = response.into_body();

    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let io = TokioIo::new(tcp);
    let (mut sender, connection) = http2::handshake(TokioExecutor::new(), io).await.unwrap();
    tokio::spawn(connection);
    let forever = format!("http://{}/forever", server.addr);
    let response = sender.send_request(request(&forever)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_2);
    let mut http2_body = response.into_body();

    tokio::join!(
        still_streaming_after(&mut http1_body, IDLE_TIMEOUT * 4),
        still_streaming_after(&mut http2_body, IDLE_TIMEOUT * 4),
    );
    assert_eq!(server.stats.idle_timeouts.load(Ordering::Relaxed), 0);
    drop((http1_body, http2_body));
    server.shutdown().await.unwrap();
}

/// An upgraded (WebSocket) connection leaves Hyper after the `101` response,
/// so neither the idle timeout nor the header read timeout cuts the session.
#[tokio::test]
async fn a_websocket_session_outlives_the_idle_timeout() {
    let routes = websocket_router(Arc::new(AtomicBool::new(false)));
    let server = support::start(AlloyApp::new("hardening").router(routes), idle_limited()).await;
    let mut session = open_websocket(server.addr).await;
    tokio::time::sleep(IDLE_TIMEOUT * 3 + HEADER_READ_TIMEOUT).await;
    assert_eq!(echo(&mut session, "hi").await, "echo:hi");
    assert_eq!(server.stats.idle_timeouts.load(Ordering::Relaxed), 0);
    drop(session);
    server.shutdown().await.unwrap();
}

/// An upgraded (WebSocket) connection keeps its connection slot after Hyper
/// hands its socket over to the application, so sessions cannot outnumber
/// `max_connections`, and frees the slot once the session ends.
#[tokio::test]
async fn an_upgraded_session_keeps_its_connection_slot_until_it_ends() {
    let mut config = hardened();
    config.server.max_connections = 1;
    let ended = Arc::new(AtomicBool::new(false));
    let routes = websocket_router(Arc::clone(&ended));
    let server = support::start(AlloyApp::new("hardening").router(routes), config).await;
    let stats = Arc::clone(&server.stats);
    let mut session = open_websocket(server.addr).await;
    // Hyper's connection task ends right after the `101`.
    tokio::time::sleep(HEADER_READ_TIMEOUT).await;
    assert_eq!(echo(&mut session, "hi").await, "echo:hi");
    assert_eq!(
        stats.active_connections.load(Ordering::Relaxed),
        1,
        "the session is an open connection"
    );
    let refused = tokio::time::timeout(WITHIN, try_get(server.addr, "/hello"))
        .await
        .expect("the connection is refused at once");
    assert_eq!(refused, None, "no slot is left for another connection");
    assert_eq!(stats.rejected_connections.load(Ordering::Relaxed), 1);
    assert_eq!(echo(&mut session, "again").await, "echo:again");
    drop(session);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    assert!(ended.load(Ordering::SeqCst), "the session ended");
    server.shutdown().await.unwrap();
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 0);
}

/// An upgraded (WebSocket) session that ignores shutdown is drained like any
/// other connection: shutdown waits for it for the drain budget, then fails
/// its reads and writes, which ends it, and `serve_on` returns only after
/// the session has ended and its socket is closed.
#[tokio::test]
async fn an_upgraded_session_is_force_closed_at_the_drain_budget() {
    let mut config = hardened();
    config.shutdown.drain_timeout_ms = 300;
    let ended = Arc::new(AtomicBool::new(false));
    let routes = websocket_router(Arc::clone(&ended));
    let server = support::start(AlloyApp::new("hardening").router(routes), config).await;
    let stats = Arc::clone(&server.stats);
    let mut session = open_websocket(server.addr).await;
    assert_eq!(echo(&mut session, "hi").await, "echo:hi");
    let started = Instant::now();
    server.lifecycle.trigger_shutdown();
    tokio::time::timeout(WITHIN, server.task)
        .await
        .expect("serve_on returned")
        .unwrap()
        .unwrap();
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(250),
        "waited for the drain budget ({elapsed:?})"
    );
    assert!(
        ended.load(Ordering::SeqCst),
        "the session ended before serve_on returned"
    );
    assert!(
        closed_by_server(&mut session).await,
        "the session's socket is closed"
    );
    assert_eq!(stats.force_closed_connections.load(Ordering::Relaxed), 1);
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 0);
}

/// Hands the upgrade future to the test without polling the upgraded I/O.
/// Keeping even an unawaited OnUpgrade must not keep TCP alive after drain.
fn unpolled_upgrade_router() -> (
    Router,
    tokio::sync::mpsc::UnboundedReceiver<hyper::upgrade::OnUpgrade>,
) {
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let routes = Router::new().route(
        "/raw",
        get(move |mut request: Request<Body>| {
            let upgrade = hyper::upgrade::on(&mut request);
            sender.send(upgrade).unwrap();
            async {
                http::Response::builder()
                    .status(StatusCode::SWITCHING_PROTOCOLS)
                    .header(http::header::CONNECTION, "upgrade")
                    .header(http::header::UPGRADE, "raw")
                    .body(Body::empty())
                    .unwrap()
            }
        }),
    );
    (routes, receiver)
}

async fn unpolled_upgrade_closes_before_return<I>(
    server: support::TestServer,
    mut client: I,
    mut receiver: tokio::sync::mpsc::UnboundedReceiver<hyper::upgrade::OnUpgrade>,
    await_upgrade: bool,
) where
    I: AsyncRead + AsyncWrite + Unpin,
{
    client
        .write_all(b"GET /raw HTTP/1.1\r\nhost: t\r\nupgrade: raw\r\nconnection: Upgrade\r\n\r\n")
        .await
        .unwrap();
    client.flush().await.unwrap();
    let mut head = Vec::new();
    tokio::time::timeout(WITHIN, async {
        while !head.ends_with(b"\r\n\r\n") {
            head.push(client.read_u8().await.unwrap());
            assert!(head.len() <= 1024, "bounded upgrade response");
        }
    })
    .await
    .expect("101 response arrived");
    assert!(head.starts_with(b"HTTP/1.1 101"), "{head:?}");
    let mut pending = Some(receiver.recv().await.unwrap());
    let held = if await_upgrade {
        Some(
            tokio::time::timeout(WITHIN, pending.take().unwrap())
                .await
                .expect("upgrade delivered")
                .unwrap(),
        )
    } else {
        None
    };
    held_upgrade_closes_before_return(server, client, (held, pending)).await;
}

async fn held_upgrade_closes_before_return<I: AsyncRead + Unpin, H>(
    server: support::TestServer,
    mut client: I,
    held: H,
) {
    // The application-held object is never polled before server return.
    let stats = Arc::clone(&server.stats);
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 1);
    let mut refused = TcpStream::connect(server.addr).await.unwrap();
    assert!(
        closed_by_server(&mut refused).await,
        "upgrade keeps its permit"
    );
    assert_eq!(stats.rejected_connections.load(Ordering::Relaxed), 1);
    let started = Instant::now();
    server.lifecycle.trigger_shutdown();
    let mut task = server.task;
    tokio::select! {
        biased;
        closed = closed_by_server(&mut client) => {
            assert!(closed, "client observed EOF/reset while the upgrade was held");
        }
        result = &mut task => panic!("server returned before client closure: {result:?}"),
    }
    assert_eq!(stats.force_closed_connections.load(Ordering::Relaxed), 1);
    tokio::time::timeout(WITHIN, task)
        .await
        .expect("unpolled upgrade cannot keep serve_on waiting")
        .unwrap()
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(250));
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 1);
    drop(held);
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 0);
    assert_eq!(stats.force_closed_connections.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn unpolled_tcp_upgrades_are_shut_down_before_serving_returns() {
    for await_upgrade in [false, true] {
        let mut config = hardened();
        config.server.max_connections = 1;
        config.shutdown.drain_timeout_ms = 300;
        let (routes, receiver) = unpolled_upgrade_router();
        let server = support::start(AlloyApp::new("hardening").router(routes), config).await;
        let client = TcpStream::connect(server.addr).await.unwrap();
        unpolled_upgrade_closes_before_return(server, client, receiver, await_upgrade).await;
    }
}

#[tokio::test]
async fn unpolled_websocket_is_shut_down_before_serving_returns() {
    use axum::extract::ws::{WebSocket, WebSocketUpgrade};
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<WebSocket>();
    let routes = Router::new().route(
        "/ws",
        get(move |upgrade: WebSocketUpgrade| {
            let sender = sender.clone();
            async move {
                upgrade.on_upgrade(move |socket| async move {
                    assert!(sender.send(socket).is_ok());
                })
            }
        }),
    );
    let mut config = hardened();
    config.server.max_connections = 1;
    config.shutdown.drain_timeout_ms = 300;
    let server = support::start(AlloyApp::new("hardening").router(routes), config).await;
    let client = open_websocket(server.addr).await;
    let held = tokio::time::timeout(WITHIN, receiver.recv())
        .await
        .expect("application received the WebSocket")
        .unwrap();
    held_upgrade_closes_before_return(server, client, held).await;
}

/// Two application tasks that write to one upgraded connection both wait
/// on it once the peer reads nothing. At the drain budget both are woken and
/// fail, not only the last one to wait, so the session ends and its socket
/// is closed before `serve_on` returns.
#[tokio::test]
async fn every_task_waiting_on_an_upgraded_connection_is_woken_at_the_drain_budget() {
    let ended = [
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    ];
    let writers = ended.clone();
    let handler = move |request: Request<Body>| two_writers(request, writers.clone());
    let routes = router().route("/raw", get(handler));
    let mut config = hardened();
    config.shutdown.drain_timeout_ms = 300;
    let (listener, _) = listener_with_small_send_buffer();
    let server =
        support::start_on(AlloyApp::new("hardening").router(routes), config, listener).await;
    let stats = Arc::clone(&server.stats);
    let mut client = connect_with_small_window(server.addr).await;
    let upgrade = b"GET /raw HTTP/1.1\r\nhost: t\r\nupgrade: raw\r\nconnection: Upgrade\r\n\r\n";
    client.write_all(upgrade).await.unwrap();
    let mut head = [0u8; 64];
    let n = client.read(&mut head).await.unwrap();
    let text = String::from_utf8_lossy(&head[..n]);
    assert!(text.starts_with("HTTP/1.1 101"), "{text}");
    // Read nothing more, so that both writers end up waiting.
    tokio::time::sleep(HEADER_READ_TIMEOUT).await;
    assert!(
        ended.iter().all(|ended| !ended.load(Ordering::SeqCst)),
        "both writers are still writing"
    );
    server.lifecycle.trigger_shutdown();
    tokio::time::timeout(WITHIN, server.task)
        .await
        .expect("serve_on returned")
        .unwrap()
        .unwrap();
    assert!(
        ended.iter().all(|ended| ended.load(Ordering::SeqCst)),
        "both writers ended before serve_on returned"
    );
    assert!(
        closed_by_server(&mut client).await,
        "the upgraded socket is closed"
    );
    assert_eq!(stats.force_closed_connections.load(Ordering::Relaxed), 1);
    assert_eq!(stats.active_connections.load(Ordering::Relaxed), 0);
}

/// Answers `101` and then writes to the upgraded connection from two tasks
/// until writing fails; each sets its flag in `ended` when it ends.
async fn two_writers(
    mut request: Request<Body>,
    ended: [Arc<AtomicBool>; 2],
) -> http::Response<Body> {
    let upgrade = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        let upgraded = upgrade.await.unwrap();
        let io = Arc::new(std::sync::Mutex::new(TokioIo::new(upgraded)));
        for ended in ended {
            tokio::spawn(write_until_it_fails(Arc::clone(&io), ended));
        }
    });
    http::Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(http::header::CONNECTION, "upgrade")
        .header(http::header::UPGRADE, "raw")
        .body(Body::empty())
        .unwrap()
}

/// Writes to `io` until a write fails, without holding the lock while it
/// waits, so that another task can wait on `io` as well.
async fn write_until_it_fails(io: SharedUpgraded, ended: Arc<AtomicBool>) {
    let _ended = SetOnDrop(ended);
    let chunk = vec![b'x'; 64 * 1024];
    loop {
        let write = std::future::poll_fn(|cx| {
            let mut io = io.lock().unwrap();
            Pin::new(&mut *io).poll_write(cx, &chunk)
        });
        if !matches!(write.await, Ok(written) if written > 0) {
            return;
        }
    }
}

type SharedUpgraded = Arc<std::sync::Mutex<TokioIo<hyper::upgrade::Upgraded>>>;

/// Hyper lets go of a response body as soon as it has taken the last chunk,
/// long before a slow reader has all of a large response. Idle time counts
/// from the last response data written, and a transport that cannot take a
/// write is not idle, so a reader that keeps taking data gets the whole
/// response however long it takes, on either protocol.
#[tokio::test]
async fn slow_readers_of_a_finished_response_outlive_the_idle_timeout() {
    let (listener, effective_send_buffer_size) = listener_with_small_send_buffer();
    let server = support::start_on(
        AlloyApp::new("hardening").router(router()),
        idle_limited(),
        listener,
    )
    .await;
    assert!(
        BIG_BODY > effective_send_buffer_size as usize * 4,
        "response ({BIG_BODY} bytes) must exceed the effective listener send buffer ({effective_send_buffer_size} bytes) by at least four times"
    );
    let minimum_transfer_time = PAUSE * (BIG_BODY / BITE) as u32;
    assert!(
        minimum_transfer_time > IDLE_TIMEOUT * 3,
        "the configured pacing must keep the download slower than three idle timeouts ({minimum_transfer_time:?})"
    );
    let mut http1 = connect_with_small_window(server.addr).await;
    http1
        .write_all(b"GET /big HTTP/1.1\r\nhost: t\r\n\r\n")
        .await
        .unwrap();

    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let (mut sender, connection) = http2::Builder::new(TokioExecutor::new())
        .initial_stream_window_size(H2_INITIAL_WINDOW)
        .initial_connection_window_size(H2_INITIAL_WINDOW)
        .handshake(TokioIo::new(tcp))
        .await
        .unwrap();
    let connection = tokio::spawn(connection);
    let big = format!("http://{}/big", server.addr);
    let response = sender.send_request(request(&big)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_2);
    let mut http2_body = response.into_body();

    let started = Instant::now();
    // Close each client as soon as its own body is complete. Holding the
    // faster connection open until join! returns lets it legitimately go
    // idle while the other client is still downloading.
    let (http1_received, http2_received) = tokio::join!(
        async {
            let received = read_big_http1_slowly(&mut http1).await;
            drop(http1);
            received
        },
        async {
            let received = read_big_http2_slowly(&mut http2_body).await;
            drop((http2_body, sender));
            // The driver owns the socket even after its response ends.
            connection.abort();
            let _ = connection.await;
            received
        },
    );
    let elapsed = started.elapsed();
    let closed = async {
        while server.stats.active_connections.load(Ordering::Relaxed) > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WITHIN, closed)
        .await
        .expect("both completed clients released their connection slots");
    let close_reasons = format!(
        "idle={}, write_stall={}, first_request={}",
        server.stats.idle_timeouts.load(Ordering::Relaxed),
        server.stats.write_stall_timeouts.load(Ordering::Relaxed),
        server.stats.first_request_timeouts.load(Ordering::Relaxed),
    );
    assert_eq!(
        http1_received, BIG_BODY,
        "the whole HTTP/1.1 response arrived (server close reasons: {close_reasons}; effective SO_SNDBUF {effective_send_buffer_size} bytes; elapsed {elapsed:?})"
    );
    assert_eq!(
        http2_received, BIG_BODY,
        "the whole HTTP/2 response arrived (server close reasons: {close_reasons}; effective SO_SNDBUF {effective_send_buffer_size} bytes; elapsed {elapsed:?})"
    );
    assert!(
        elapsed > IDLE_TIMEOUT * 3,
        "the downloads outlasted the idle timeout several times ({elapsed:?})"
    );
    assert_eq!(
        server.stats.idle_timeouts.load(Ordering::Relaxed),
        0,
        "the slow-reader connections must not close by timeout (server close reasons: {close_reasons})"
    );
    assert_eq!(
        server.stats.write_stall_timeouts.load(Ordering::Relaxed),
        0,
        "the slow-reader connections must not close by write stall (server close reasons: {close_reasons})"
    );
    assert_eq!(
        server.stats.first_request_timeouts.load(Ordering::Relaxed),
        0
    );
    server.shutdown().await.unwrap();
}

/// The rest of a finished HTTP/1.1 response that waits in Hyper's write
/// buffer for a reader that pauses keeps the connection from being idle: the
/// transport cannot take a write, so only the write stall timeout applies,
/// and the reader gets the whole response once it reads again, although no
/// response data was written for several idle timeouts.
#[tokio::test]
async fn a_finished_http1_response_waiting_on_a_full_transport_is_not_idle() {
    let (listener, _) = listener_with_small_send_buffer();
    let server = support::start_on(
        AlloyApp::new("hardening").router(router()),
        idle_limited(),
        listener,
    )
    .await;
    let mut stream = connect_with_small_window(server.addr).await;
    stream
        .write_all(b"GET /big HTTP/1.1\r\nhost: t\r\n\r\n")
        .await
        .unwrap();
    // Stop reading after the first read for several idle timeouts, then
    // take the rest at once.
    let pause = |reads: usize| match reads {
        1 => IDLE_TIMEOUT * 4,
        _ => Duration::ZERO,
    };
    let received = read_big_http1(&mut stream, pause).await;
    let close_reasons = format!(
        "idle={}, write_stall={}",
        server.stats.idle_timeouts.load(Ordering::Relaxed),
        server.stats.write_stall_timeouts.load(Ordering::Relaxed),
    );
    assert_eq!(
        received, BIG_BODY,
        "the whole response arrived (server close reasons: {close_reasons})"
    );
    assert_eq!(
        server.stats.idle_timeouts.load(Ordering::Relaxed),
        0,
        "the connection was not closed as idle (server close reasons: {close_reasons})"
    );
    assert_eq!(
        server.stats.write_stall_timeouts.load(Ordering::Relaxed),
        0,
        "the pause was shorter than the write stall timeout (server close reasons: {close_reasons})"
    );
    drop(stream);
    server.shutdown().await.unwrap();
}

/// A peer that asks for a response larger than the initial HTTP/2 window and
/// never sends WINDOW_UPDATE takes none of the rest of it once the response
/// body has ended, so no response data is written and the idle timeout still
/// closes the connection, however many PINGs the peer sends.
#[tokio::test]
async fn a_finished_http2_response_without_window_updates_is_closed_by_the_idle_timeout() {
    let mut config = idle_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let stats = Arc::clone(&server.stats);
    let mut stalled = TcpStream::connect(server.addr).await.unwrap();
    stalled.write_all(H2_PREFACE).await.unwrap();
    stalled.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    stalled.write_all(&h2_get("/big")).await.unwrap();
    let started = Instant::now();
    let frames = frames_until_closed_pinging(&mut stalled)
        .await
        .expect("the HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
    let response = kinds.iter().position(|&kind| kind == H2_HEADERS);
    let goaway = kinds.iter().position(|&kind| kind == H2_GOAWAY);
    assert!(
        response.is_some() && goaway > response,
        "the response starts, then GOAWAY is sent (frame types: {kinds:?})"
    );
    let data: usize = frames
        .iter()
        .filter(|&&(kind, _)| kind == H2_DATA)
        .map(|&(_, length)| length)
        .sum();
    assert!(
        (1..=H2_INITIAL_WINDOW as usize).contains(&data),
        "the response filled the initial window and no more ({data} bytes)"
    );
    assert!(
        elapsed >= IDLE_TIMEOUT / 2,
        "closed by the idle timeout, not at once ({elapsed:?})"
    );
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// The same peer with a write stall timeout shorter than the idle timeout:
/// the rest of the finished response that Hyper still holds counts as
/// waiting to be written, so the write stall timeout closes the connection.
#[tokio::test]
async fn a_finished_http2_response_without_window_updates_is_closed_by_the_write_stall_timeout() {
    let mut config = write_stall_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let stats = Arc::clone(&server.stats);
    let mut stalled = TcpStream::connect(server.addr).await.unwrap();
    stalled.write_all(H2_PREFACE).await.unwrap();
    stalled.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    stalled.write_all(&h2_get("/big")).await.unwrap();
    let started = Instant::now();
    let frames = frames_until_closed_pinging(&mut stalled)
        .await
        .expect("the HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
    let response = kinds.iter().position(|&kind| kind == H2_HEADERS);
    let goaway = kinds.iter().position(|&kind| kind == H2_GOAWAY);
    assert!(
        response.is_some() && goaway > response,
        "the response starts, then GOAWAY is sent (frame types: {kinds:?})"
    );
    assert!(
        elapsed >= WRITE_STALL_TIMEOUT / 2,
        "closed by the write stall timeout, not at once ({elapsed:?})"
    );
    assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// A peer that asks for a response larger than the initial HTTP/2 window and
/// never sends WINDOW_UPDATE, while sending PINGs the server must answer, is
/// sent `GOAWAY` once no response data has been written for the write stall
/// timeout. Its slot is freed and its stream handler ends.
#[tokio::test]
async fn an_http2_response_without_window_updates_is_sent_goaway_and_releases_its_slot() {
    let mut config = write_stall_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let stats = Arc::clone(&server.stats);
    let mut stalled = TcpStream::connect(server.addr).await.unwrap();
    stalled.write_all(H2_PREFACE).await.unwrap();
    stalled.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    stalled.write_all(&h2_get("/flood")).await.unwrap();
    let started = Instant::now();
    let frames = frames_until_closed_pinging(&mut stalled)
        .await
        .expect("the stalled HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
    let response = kinds.iter().position(|&kind| kind == H2_HEADERS);
    let goaway = kinds.iter().position(|&kind| kind == H2_GOAWAY);
    assert!(
        response.is_some() && goaway > response,
        "the response starts, then GOAWAY is sent (frame types: {kinds:?})"
    );
    assert!(
        kinds.contains(&H2_PING),
        "the server kept answering PINGs (frame types: {kinds:?})"
    );
    let data: usize = frames
        .iter()
        .filter(|&&(kind, _)| kind == H2_DATA)
        .map(|&(_, length)| length)
        .sum();
    assert!(
        (1..=H2_INITIAL_WINDOW as usize).contains(&data),
        "the response filled the initial window and no more ({data} bytes)"
    );
    assert!(
        elapsed >= WRITE_STALL_TIMEOUT / 2,
        "closed by the write stall timeout, not at once ({elapsed:?})"
    );
    assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    let text = app_metrics(&stats);
    assert!(
        text.contains("ferrum_alloy_write_stall_timeouts_total{listener=\"app\"} 1\n"),
        "{text}"
    );
    server.shutdown().await.unwrap();
    assert_eq!(
        stats.force_closed_streams.load(Ordering::Relaxed),
        0,
        "the stalled stream handler ended with its connection"
    );
}

/// Hyper takes a whole response chunk once the HTTP/2 window has room for
/// one byte of it, holds what does not fit, and goes back to the body. A
/// peer that never sends WINDOW_UPDATE while the body then waits for the
/// application is still sent `GOAWAY` once no response data has been written
/// for the write stall timeout, and its slot is freed.
#[tokio::test]
async fn an_http2_chunk_held_beyond_the_window_is_sent_goaway_while_the_body_waits() {
    let mut config = write_stall_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let stats = Arc::clone(&server.stats);
    let mut stalled = TcpStream::connect(server.addr).await.unwrap();
    stalled.write_all(H2_PREFACE).await.unwrap();
    stalled.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    stalled.write_all(&h2_get("/burst")).await.unwrap();
    let started = Instant::now();
    let frames = frames_until_closed_pinging(&mut stalled)
        .await
        .expect("the stalled HTTP/2 connection is closed");
    let elapsed = started.elapsed();
    let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
    let response = kinds.iter().position(|&kind| kind == H2_HEADERS);
    let goaway = kinds.iter().position(|&kind| kind == H2_GOAWAY);
    assert!(
        response.is_some() && goaway > response,
        "the response starts, then GOAWAY is sent (frame types: {kinds:?})"
    );
    let data: usize = frames
        .iter()
        .filter(|&&(kind, _)| kind == H2_DATA)
        .map(|&(_, length)| length)
        .sum();
    assert!(
        (1..=H2_INITIAL_WINDOW as usize).contains(&data),
        "the chunk filled the initial window and no more ({data} bytes)"
    );
    assert!(
        elapsed >= WRITE_STALL_TIMEOUT / 2,
        "closed by the write stall timeout, not at once ({elapsed:?})"
    );
    assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
    assert_eq!(
        stats.force_closed_streams.load(Ordering::Relaxed),
        0,
        "the stalled stream handler ended with its connection"
    );
}

/// Once the peer has taken all of a chunk, nothing is held for it: a
/// response stream that then waits for the application is not cut, however
/// long it waits.
#[tokio::test]
async fn an_http2_stream_waiting_after_its_data_was_taken_is_not_cut() {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        write_stall_limited(),
    )
    .await;
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let (mut sender, connection) = http2::Builder::new(TokioExecutor::new())
        .initial_stream_window_size(H2_INITIAL_WINDOW)
        .initial_connection_window_size(H2_INITIAL_WINDOW)
        .handshake(TokioIo::new(tcp))
        .await
        .unwrap();
    tokio::spawn(connection);
    let burst = format!("http://{}/burst", server.addr);
    let response = sender.send_request(request(&burst)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_2);
    let mut body = response.into_body();
    let mut received = 0;
    while received < BURST {
        let frame = tokio::time::timeout(WITHIN, body.frame())
            .await
            .expect("the chunk keeps coming")
            .expect("the stream has not ended")
            .expect("the stream has not failed");
        if let Ok(data) = frame.into_data() {
            received += data.len();
        }
    }
    assert_eq!(received, BURST);
    let waiting = tokio::time::timeout(WRITE_STALL_TIMEOUT * 3, body.frame()).await;
    assert!(waiting.is_err(), "the stream is still open and waiting");
    assert_eq!(server.stats.write_stall_timeouts.load(Ordering::Relaxed), 0);
    drop(body);
    server.shutdown().await.unwrap();
}

/// A stream reset while Hyper holds part of its one chunk discards that
/// part, so it no longer counts as waiting to be written: another stream on
/// the connection that waits for the application afterwards is not cut.
#[tokio::test]
async fn data_held_for_a_reset_http2_stream_does_not_stall_its_connection() {
    a_reset_stream_leaves_nothing_held("/burst").await;
}

/// The same for an endless response with many chunks, of which Hyper holds
/// several (and one more it has taken from the body) when the stream is
/// reset, as when a client cancels a download.
#[tokio::test]
async fn data_held_for_a_reset_multi_chunk_http2_stream_does_not_stall_its_connection() {
    a_reset_stream_leaves_nothing_held("/flood").await;
}

/// Takes the initial window's worth of `path` on stream 1, resets it, then
/// opens `/once` on stream 3, which waits for the application after its one
/// chunk, and checks that the connection is not closed as stalled.
async fn a_reset_stream_leaves_nothing_held(path: &str) {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        write_stall_limited(),
    )
    .await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream.write_all(H2_PREFACE).await.unwrap();
    stream.write_all(H2_EMPTY_SETTINGS).await.unwrap();
    stream.write_all(&h2_get_on(1, path)).await.unwrap();
    // The initial window's worth of the response; Hyper holds the rest.
    read_data(&mut stream, H2_INITIAL_WINDOW as usize).await;
    stream
        .write_all(&h2_u32_frame(H2_RST_STREAM, 1, H2_CANCEL))
        .await
        .unwrap();
    // Room on the connection for the next response's data.
    stream
        .write_all(&h2_u32_frame(H2_WINDOW_UPDATE, 0, H2_INITIAL_WINDOW))
        .await
        .unwrap();
    stream.write_all(&h2_get_on(3, "/once")).await.unwrap();
    let frames = frames_for_pinging(&mut stream, WRITE_STALL_TIMEOUT * 3)
        .await
        .expect("the connection stays open");
    let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
    assert!(
        kinds.contains(&H2_DATA),
        "the second response's data arrived (frame types: {kinds:?})"
    );
    assert!(
        !kinds.contains(&H2_GOAWAY),
        "the connection was not closed (frame types: {kinds:?})"
    );
    assert_eq!(server.stats.write_stall_timeouts.load(Ordering::Relaxed), 0);
    drop(stream);
    server.shutdown().await.unwrap();
}

/// An HTTP/1.1 client that stops reading its response, so that the server's
/// writes block on a zero TCP receive window, is disconnected once no
/// response data has been written for the write stall timeout, and its slot
/// is freed.
#[tokio::test]
async fn an_http1_client_that_stops_reading_is_disconnected_and_releases_its_slot() {
    let mut config = write_stall_limited();
    config.server.max_connections = 1;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut stream = connect_with_small_window(server.addr).await;
    stream
        .write_all(b"GET /flood HTTP/1.1\r\nhost: t\r\n\r\n")
        .await
        .unwrap();
    let started = Instant::now();
    let mut head = [0u8; 64];
    let n = stream.read(&mut head).await.unwrap();
    assert!(
        head[..n].starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&head[..n])
    );
    // Stop reading until the server gives up on the response.
    counted(&server.stats.write_stall_timeouts).await;
    let elapsed = started.elapsed();
    assert!(
        elapsed >= WRITE_STALL_TIMEOUT / 2,
        "closed by the write stall timeout, not at once ({elapsed:?})"
    );
    assert!(
        closed_by_server(&mut stream).await,
        "the connection is closed"
    );
    let stats = &server.stats;
    assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
    assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(served_again(server.addr, "/hello").await, StatusCode::OK);
    server.shutdown().await.unwrap();
}

/// Readers far slower than the server, which keep it waiting on the
/// transport (HTTP/1.1) or on flow control (HTTP/2) for most of the time, are
/// not cut while they keep taking data.
#[tokio::test]
async fn slow_readers_that_keep_reading_are_not_cut_on_either_protocol() {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        write_stall_limited(),
    )
    .await;
    let mut http1 = TcpStream::connect(server.addr).await.unwrap();
    http1
        .write_all(b"GET /flood HTTP/1.1\r\nhost: t\r\n\r\n")
        .await
        .unwrap();

    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let (mut sender, connection) = http2::Builder::new(TokioExecutor::new())
        .initial_stream_window_size(H2_INITIAL_WINDOW)
        .initial_connection_window_size(H2_INITIAL_WINDOW)
        .handshake(TokioIo::new(tcp))
        .await
        .unwrap();
    tokio::spawn(connection);
    let flood = format!("http://{}/flood", server.addr);
    let response = sender.send_request(request(&flood)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.version(), http::Version::HTTP_2);
    let mut http2_body = response.into_body();

    let period = WRITE_STALL_TIMEOUT * 3;
    let pause = Duration::from_millis(10);
    tokio::join!(
        async {
            let until = Instant::now() + period;
            let mut buf = vec![0u8; 64 * 1024];
            while Instant::now() < until {
                let n = tokio::time::timeout(WITHIN, http1.read(&mut buf))
                    .await
                    .expect("the HTTP/1.1 response keeps coming")
                    .expect("the HTTP/1.1 connection has not failed");
                assert!(n > 0, "the HTTP/1.1 response was not cut");
                tokio::time::sleep(pause).await;
            }
        },
        async {
            let until = Instant::now() + period;
            while Instant::now() < until {
                let frame = tokio::time::timeout(WITHIN, http2_body.frame())
                    .await
                    .expect("the HTTP/2 response keeps coming")
                    .expect("the HTTP/2 response has not ended")
                    .expect("the HTTP/2 response has not failed");
                assert!(frame.is_data());
                tokio::time::sleep(pause).await;
            }
        },
    );
    assert_eq!(server.stats.write_stall_timeouts.load(Ordering::Relaxed), 0);
    drop((http1, http2_body));
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn every_connection_is_closed_when_serve_on_returns() {
    let mut config = hardened();
    config.shutdown.drain_timeout_ms = 300;
    let server = support::start(AlloyApp::new("hardening").router(router()), config).await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"GET /forever HTTP/1.1\r\nhost: t\r\n\r\n")
        .await
        .unwrap();
    let mut buf = [0u8; 256];
    let _ = stream.read(&mut buf).await.unwrap();
    server.lifecycle.trigger_shutdown();
    tokio::time::timeout(WITHIN, server.task)
        .await
        .expect("serve_on returned within the drain budget")
        .unwrap()
        .unwrap();
    assert!(
        closed_by_server(&mut stream).await,
        "the endless stream was force-closed"
    );
    assert_eq!(
        server
            .stats
            .force_closed_connections
            .load(Ordering::Relaxed),
        1,
        "the force-closed connection is counted"
    );
    // The counter reaches `/metrics` under its documented name.
    let text = app_metrics(&server.stats);
    assert!(
        text.contains("ferrum_alloy_force_closed_connections_total{listener=\"app\"} 1\n"),
        "{text}"
    );
}

/// HTTP/2 handlers run on stream tasks apart from their connection. One
/// still running at the drain budget is cancelled and counted, and is gone
/// by the time `serve_on` returns.
#[tokio::test]
async fn a_hanging_http2_handler_is_cancelled_at_the_drain_budget() {
    let entered = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let hang = {
        let entered = Arc::clone(&entered);
        let dropped = Arc::clone(&dropped);
        move || {
            let entered = Arc::clone(&entered);
            let dropped = Arc::clone(&dropped);
            async move {
                let _guard = SetOnDrop(dropped);
                entered.notify_one();
                tokio::time::sleep(Duration::from_secs(3_600)).await;
                "done"
            }
        }
    };
    let mut config = hardened();
    config.shutdown.drain_timeout_ms = 300;
    let routes = router().route("/hang", get(hang));
    let server = support::start(AlloyApp::new("hardening").router(routes), config).await;
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let io = TokioIo::new(tcp);
    let (mut sender, connection) = http2::handshake(TokioExecutor::new(), io).await.unwrap();
    tokio::spawn(connection);
    let hang = format!("http://{}/hang", server.addr);
    tokio::spawn(async move {
        let _ = sender.send_request(request(&hang)).await;
    });
    tokio::time::timeout(WITHIN, entered.notified())
        .await
        .expect("the handler is running");
    server.lifecycle.trigger_shutdown();
    tokio::time::timeout(WITHIN, server.task)
        .await
        .expect("serve_on returned within the drain budget")
        .unwrap()
        .unwrap();
    assert!(
        dropped.load(Ordering::SeqCst),
        "the handler was cancelled before serve_on returned"
    );
    assert_eq!(
        server.stats.force_closed_streams.load(Ordering::Relaxed),
        1,
        "the cancelled stream task is counted"
    );
    let text = app_metrics(&server.stats);
    assert!(
        text.contains("ferrum_alloy_force_closed_streams_total{listener=\"app\"} 1\n"),
        "{text}"
    );
}

#[cfg(feature = "tls")]
mod tls {
    use super::*;

    use ferrum_alloy::config::TlsSettings;

    use crate::support::pki::{self, Ca};

    /// Longer than every bound in these tests: a handshake that ends is
    /// ended by the server, not by this timeout.
    const HANDSHAKE_TIMEOUT_MS: u64 = 10_000;

    struct Tls {
        _dir: tempfile::TempDir,
        ca: Ca,
        config: AlloyConfig,
    }

    fn tls_listener(drain_timeout_ms: u64) -> Tls {
        let dir = tempfile::tempdir().unwrap();
        let ca = Ca::new("hardening-test-ca");
        let server = ca.server();
        let mut config = hardened();
        let mut tls = TlsSettings::new(
            pki::write(dir.path(), "server.pem", &server.cert_pem),
            pki::write(dir.path(), "server.key", &server.key_pem),
        );
        tls.handshake_timeout_ms = HANDSHAKE_TIMEOUT_MS;
        tls.reload_interval_ms = 0;
        config.server.tls = Some(tls);
        config.shutdown.drain_timeout_ms = drain_timeout_ms;
        Tls {
            _dir: dir,
            ca,
            config,
        }
    }

    /// Connects without sending a ClientHello, lets the accept loop start the
    /// handshake, then shuts down. `serve_on` must return well before the
    /// handshake timeout, with the socket already closed.
    async fn stalled_handshake_at_shutdown(drain_timeout_ms: u64) {
        let tls = tls_listener(drain_timeout_ms);
        let server = support::start(AlloyApp::new("hardening").router(router()), tls.config).await;
        let mut stalled = TcpStream::connect(server.addr).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let started = Instant::now();
        server.lifecycle.trigger_shutdown();
        tokio::time::timeout(WITHIN, server.task)
            .await
            .expect("serve_on returned before the handshake timeout")
            .unwrap()
            .unwrap();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(HANDSHAKE_TIMEOUT_MS),
            "shutdown did not wait for the handshake timeout ({elapsed:?})"
        );
        assert!(
            closed_by_server(&mut stalled).await,
            "the stalled handshake's socket is closed once serve_on returns"
        );
    }

    #[tokio::test]
    async fn a_stalled_handshake_does_not_survive_a_short_drain() {
        stalled_handshake_at_shutdown(50).await;
    }

    #[tokio::test]
    async fn a_stalled_handshake_does_not_hold_up_a_long_drain() {
        stalled_handshake_at_shutdown(30_000).await;
    }

    /// A client that never starts its handshake is closed at the handshake
    /// timeout, counted, and cannot keep the only connection slot.
    #[tokio::test]
    async fn a_stalled_handshake_is_closed_at_its_timeout_and_releases_its_slot() {
        let mut tls = tls_listener(2_000);
        tls.config.server.max_connections = 1;
        // Longer than the header read timeout, which must not apply yet.
        let timeout = Duration::from_millis(1_000);
        let settings = tls.config.server.tls.as_mut().unwrap();
        settings.handshake_timeout_ms = timeout.as_millis() as u64;
        let server = support::start(AlloyApp::new("hardening").router(router()), tls.config).await;
        let started = Instant::now();
        let mut stalled = TcpStream::connect(server.addr).await.unwrap();
        assert!(
            closed_by_server(&mut stalled).await,
            "a connection that never starts its handshake is closed"
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed >= timeout,
            "closed by the handshake timeout, not before it ({elapsed:?})"
        );
        let failures = &server.stats.tls_handshake_failures;
        counted(failures).await;
        assert_eq!(failures.load(Ordering::Relaxed), 1);
        let unsent = &server.stats.first_request_timeouts;
        assert_eq!(unsent.load(Ordering::Relaxed), 0, "not the header timeout");
        let client = pki::client_config(&tls.ca, None);
        let deadline = Instant::now() + WITHIN;
        loop {
            if let Some(status) = tls_get(server.addr, &client).await {
                assert_eq!(status, StatusCode::OK);
                break;
            }
            assert!(Instant::now() < deadline, "the TLS listener serves again");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_tls_connection_without_a_request_is_closed_and_releases_its_slot() {
        let mut tls = tls_listener(2_000);
        tls.config.server.max_connections = 1;
        let client = pki::client_config(&tls.ca, None);
        let server = support::start(AlloyApp::new("hardening").router(router()), tls.config).await;
        let tcp = TcpStream::connect(server.addr).await.unwrap();
        let name = rustls_pki_types::ServerName::try_from("localhost").unwrap();
        let mut stream = tokio_rustls::TlsConnector::from(client)
            .connect(name, tcp)
            .await
            .unwrap();
        assert!(
            closed_by_server(&mut stream).await,
            "a TLS connection that sends no request is closed"
        );
        // The slot is free again: a full TLS handshake and request succeed.
        let client = pki::client_config(&tls.ca, None);
        let deadline = Instant::now() + WITHIN;
        loop {
            if let Some(status) = tls_get(server.addr, &client).await {
                assert_eq!(status, StatusCode::OK);
                break;
            }
            assert!(Instant::now() < deadline, "the TLS listener serves again");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server.shutdown().await.unwrap();
    }

    fn write_stall_limited_tls() -> Tls {
        let mut tls = tls_listener(2_000);
        tls.config.server.write_stall_timeout_ms = WRITE_STALL_TIMEOUT.as_millis() as u64;
        tls
    }

    /// Completes a TLS handshake with the test listener over `tcp`.
    async fn tls_connect(tcp: TcpStream, ca: &Ca) -> tokio_rustls::client::TlsStream<TcpStream> {
        let name = rustls_pki_types::ServerName::try_from("localhost").unwrap();
        tokio_rustls::TlsConnector::from(pki::client_config(ca, None))
            .connect(name, tcp)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn unpolled_tls_upgrades_are_shut_down_before_serving_returns() {
        for await_upgrade in [false, true] {
            let mut tls = tls_listener(300);
            tls.config.server.max_connections = 1;
            let (routes, receiver) = unpolled_upgrade_router();
            let server =
                support::start(AlloyApp::new("hardening").router(routes), tls.config).await;
            let tcp = TcpStream::connect(server.addr).await.unwrap();
            let client = tls_connect(tcp, &tls.ca).await;
            unpolled_upgrade_closes_before_return(server, client, receiver, await_upgrade).await;
        }
    }

    /// The write stall timeout works above TLS: an HTTP/1.1 client that
    /// stops reading its response over TLS, so that rustls cannot pass on
    /// the server's writes, is disconnected, and its slot is freed.
    #[tokio::test]
    async fn a_tls_client_that_stops_reading_is_disconnected_and_releases_its_slot() {
        let mut tls = write_stall_limited_tls();
        tls.config.server.max_connections = 1;
        let server = support::start(AlloyApp::new("hardening").router(router()), tls.config).await;
        let tcp = connect_with_small_window(server.addr).await;
        let mut stream = tls_connect(tcp, &tls.ca).await;
        stream
            .write_all(b"GET /flood HTTP/1.1\r\nhost: t\r\n\r\n")
            .await
            .unwrap();
        stream.flush().await.unwrap();
        let started = Instant::now();
        let mut head = [0u8; 64];
        let n = stream.read(&mut head).await.unwrap();
        assert!(
            head[..n].starts_with(b"HTTP/1.1 200"),
            "{}",
            String::from_utf8_lossy(&head[..n])
        );
        // Stop reading until the server gives up on the response.
        counted(&server.stats.write_stall_timeouts).await;
        let elapsed = started.elapsed();
        assert!(
            elapsed >= WRITE_STALL_TIMEOUT / 2,
            "closed by the write stall timeout, not at once ({elapsed:?})"
        );
        assert!(
            closed_by_server(&mut stream).await,
            "the connection is closed"
        );
        let stats = &server.stats;
        assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
        assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
        let client = pki::client_config(&tls.ca, None);
        let deadline = Instant::now() + WITHIN;
        loop {
            if let Some(status) = tls_get(server.addr, &client).await {
                assert_eq!(status, StatusCode::OK);
                break;
            }
            assert!(Instant::now() < deadline, "the TLS listener serves again");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server.shutdown().await.unwrap();
    }

    /// The write stall timeout counts the HTTP/2 response data a TLS
    /// connection carries, not the TLS records beneath it: a peer that never
    /// sends WINDOW_UPDATE is sent `GOAWAY`, although every PING it sends is
    /// answered in a TLS record of its own.
    #[tokio::test]
    async fn an_http2_response_over_tls_without_window_updates_is_sent_goaway() {
        let tls = write_stall_limited_tls();
        let server = support::start(AlloyApp::new("hardening").router(router()), tls.config).await;
        let tcp = TcpStream::connect(server.addr).await.unwrap();
        let mut stalled = tls_connect(tcp, &tls.ca).await;
        stalled.write_all(H2_PREFACE).await.unwrap();
        stalled.write_all(H2_EMPTY_SETTINGS).await.unwrap();
        stalled.write_all(&h2_get("/flood")).await.unwrap();
        stalled.flush().await.unwrap();
        let frames = frames_until_closed_pinging(&mut stalled)
            .await
            .expect("the stalled HTTP/2 connection is closed");
        let kinds: Vec<u8> = frames.iter().map(|&(kind, _)| kind).collect();
        let response = kinds.iter().position(|&kind| kind == H2_HEADERS);
        let goaway = kinds.iter().position(|&kind| kind == H2_GOAWAY);
        assert!(
            response.is_some() && goaway > response,
            "the response starts, then GOAWAY is sent (frame types: {kinds:?})"
        );
        assert!(
            kinds.contains(&H2_PING),
            "the server kept answering PINGs (frame types: {kinds:?})"
        );
        let stats = &server.stats;
        assert_eq!(stats.write_stall_timeouts.load(Ordering::Relaxed), 1);
        assert_eq!(stats.idle_timeouts.load(Ordering::Relaxed), 0);
        server.shutdown().await.unwrap();
    }

    async fn tls_get(
        addr: SocketAddr,
        client: &std::sync::Arc<rustls::ClientConfig>,
    ) -> Option<StatusCode> {
        let tcp = TcpStream::connect(addr).await.ok()?;
        let name = rustls_pki_types::ServerName::try_from("localhost").ok()?;
        let connector = tokio_rustls::TlsConnector::from(std::sync::Arc::clone(client));
        let stream = connector.connect(name, tcp).await.ok()?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
        tokio::spawn(connection);
        let response = sender.send_request(request("/hello")).await.ok()?;
        Some(response.status())
    }
}

/// Reads until the server closes or `WITHIN` passes, returning what
/// arrived. The response head and body of these tests are tiny.
async fn read_response(stream: &mut TcpStream) -> String {
    let mut received = Vec::new();
    let mut buf = [0u8; 1024];
    let read_all = async {
        loop {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => received.extend_from_slice(&buf[..n]),
            }
        }
    };
    let _ = tokio::time::timeout(WITHIN, read_all).await;
    String::from_utf8_lossy(&received).into_owned()
}

/// A peer that sends a request head and then stops sending the body its
/// handler is reading loses the connection at the body read stall
/// timeout, although the headers deadline is disabled and nothing else
/// bounds the wait.
#[tokio::test]
async fn a_body_the_peer_stops_sending_is_closed_by_the_body_read_stall_timeout() {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        body_stall_limited(),
    )
    .await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"POST /echo HTTP/1.1\r\nhost: t\r\ncontent-length: 100\r\n\r\nx")
        .await
        .unwrap();
    assert!(
        closed_by_server(&mut stream).await,
        "the stalled upload connection is closed"
    );
    counted(&server.stats.body_read_stall_timeouts).await;
    assert_eq!(
        server
            .stats
            .body_read_stall_timeouts
            .load(Ordering::Relaxed),
        1
    );
    assert_eq!(server.stats.idle_timeouts.load(Ordering::Relaxed), 0);
    assert_eq!(server.stats.write_stall_timeouts.load(Ordering::Relaxed), 0);
    drop(stream);
    server.shutdown().await.unwrap();
}

/// The body read stall timeout is not a minimum transfer rate: a peer
/// that keeps sending, however slowly, completes its upload.
#[tokio::test]
async fn a_slow_sender_that_keeps_sending_completes_its_upload() {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        body_stall_limited(),
    )
    .await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(
            b"POST /echo HTTP/1.1\r\nhost: t\r\ncontent-length: 10\r\nconnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    for _ in 0..10 {
        stream.write_all(b"x").await.unwrap();
        stream.flush().await.unwrap();
        tokio::time::sleep(BODY_READ_STALL_TIMEOUT / 3).await;
    }
    let response = read_response(&mut stream).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("10"), "{response}");
    assert_eq!(
        server
            .stats
            .body_read_stall_timeouts
            .load(Ordering::Relaxed),
        0
    );
    drop(stream);
    server.shutdown().await.unwrap();
}

/// Time a handler spends before it starts reading the body is not a
/// stall: the whole body is already with the server, and the read
/// completes several stall timeouts after the head arrived.
#[tokio::test]
async fn a_handler_that_reads_late_is_not_a_body_stall() {
    let server = support::start(
        AlloyApp::new("hardening").router(router()),
        body_stall_limited(),
    )
    .await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"POST /slowread HTTP/1.1\r\nhost: t\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello")
        .await
        .unwrap();
    let response = read_response(&mut stream).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with('5'), "{response}");
    assert_eq!(
        server
            .stats
            .body_read_stall_timeouts
            .load(Ordering::Relaxed),
        0
    );
    drop(stream);
    server.shutdown().await.unwrap();
}
