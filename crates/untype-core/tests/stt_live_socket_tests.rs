//! Not in the Swift tests: the live WebSocket client against a local server.
//! The expected events, texts and frames are those `URLSessionWebSocketTask`
//! gave for the same server behaviour (macOS 27.3).
#![cfg(feature = "stt")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use untype_core::soniox_balance::{SonioxBalance, SonioxBalanceClient};
use untype_core::soniox_transcriber::{
    RealtimeWebSocketClient, RealtimeWebSocketHandlers, RealtimeWebSocketRequest, URLSessionRealtimeWebSocketClient,
};

type Log = Arc<Mutex<Vec<String>>>;

/// What the server does with one connection after the opening request.
#[derive(Clone)]
enum Server {
    /// Upgrades, waits for one frame, sends these bytes, then reads on.
    Frames(Vec<Vec<u8>>),
    /// The same, but ends the connection after the bytes.
    FramesThenDrop(Vec<Vec<u8>>),
    /// Answers with this instead of an upgrade.
    Answer(&'static str),
    /// Ends the connection without an answer.
    Hangup,
    /// Upgrades after this time.
    Slow(Duration),
}

fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    match payload.len() {
        short @ 0..=125 => out.push(short as u8),
        medium @ 126..=65_535 => {
            out.push(126);
            out.extend((medium as u16).to_be_bytes());
        }
        long => {
            out.push(127);
            out.extend((long as u64).to_be_bytes());
        }
    }
    out.extend(payload);
    out
}

fn close_frame(code: u16, reason: &str) -> Vec<u8> {
    frame(0x88, &[&code.to_be_bytes()[..], reason.as_bytes()].concat())
}

async fn read_frame(stream: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let first = stream.read_u8().await?;
    let second = stream.read_u8().await?;
    assert_eq!(second & 0x80, 0x80, "a client masks its frames");
    let length = match second & 0x7F {
        126 => stream.read_u16().await? as usize,
        127 => stream.read_u64().await? as usize,
        short => short as usize,
    };
    let mut mask = [0; 4];
    stream.read_exact(&mut mask).await?;
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload).await?;
    payload.iter_mut().enumerate().for_each(|(index, byte)| *byte ^= mask[index % 4]);
    Ok((first, payload))
}

fn show_frame((first, payload): (u8, Vec<u8>)) -> String {
    format!("{first:x}:{}", payload.escape_ascii())
}

async fn serve(server: Server, mut stream: TcpStream, seen: Log) {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        let Ok(byte) = stream.read_u8().await else { return };
        request.push(byte);
    }
    let request: String = request.iter().map(|byte| *byte as char).collect();
    seen.lock().unwrap().push(format!("REQUEST {request}"));
    let key = request
        .lines()
        .find_map(|line| line.to_ascii_lowercase().starts_with("sec-websocket-key: ").then(|| line[19..].to_string()));
    let (frames, drops) = match server {
        Server::Hangup => return,
        Server::Answer(answer) => {
            let _ = stream.write_all(answer.as_bytes()).await;
            return;
        }
        Server::Slow(wait) => {
            tokio::time::sleep(wait).await;
            (Vec::new(), false)
        }
        Server::Frames(frames) => (frames, false),
        Server::FramesThenDrop(frames) => (frames, true),
    };
    let accept = derive_accept_key(key.unwrap().as_bytes());
    let answer = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(answer.as_bytes()).await.is_err() {
        return;
    }
    let Ok(first) = read_frame(&mut stream).await else { return };
    seen.lock().unwrap().push(show_frame(first));
    for frame in frames {
        let _ = stream.write_all(&frame).await;
    }
    if drops {
        return;
    }
    while let Ok(received) = read_frame(&mut stream).await {
        let is_close = received.0 == 0x88;
        seen.lock().unwrap().push(show_frame(received));
        if is_close {
            return;
        }
    }
}

/// The address of a server that treats each connection alike, and what it saw.
async fn start(server: Server) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Log::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(server.clone(), stream, log.clone()));
        }
    });
    (address.to_string(), seen)
}

fn client(request: RealtimeWebSocketRequest, slow: Duration) -> (URLSessionRealtimeWebSocketClient, Log) {
    let client = URLSessionRealtimeWebSocketClient::new(request);
    let log = Log::default();
    let (texts, errors, closes) = (log.clone(), log.clone(), log.clone());
    client.set_handlers(RealtimeWebSocketHandlers::new(
        Arc::new(move |text: String| {
            let shown = if text.len() > 20 { format!("text {} long", text.len()) } else { format!("text {text}") };
            texts.lock().unwrap().push(shown);
            Box::pin(tokio::time::sleep(slow))
        }),
        Arc::new(move |error| {
            errors.lock().unwrap().push(format!("error {error}"));
            Box::pin(async {})
        }),
        Arc::new(move || {
            closes.lock().unwrap().push("closed".to_string());
            Box::pin(async {})
        }),
    ));
    (client, log)
}

fn lines(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

async fn until(log: &Log, condition: impl Fn(&[String]) -> bool) {
    for _ in 0..500 {
        if condition(&log.lock().unwrap()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not reached: {:?}", log.lock().unwrap());
}

async fn send(client: &URLSessionRealtimeWebSocketClient, text: &str) -> String {
    match client.send_text(text).await {
        Ok(()) => "ok".to_string(),
        Err(error) => error.to_string(),
    }
}

/// Connects, sends one frame and waits for the end: what the handlers were
/// told, and what a later send says.
async fn events_of(server: Server, slow: Duration) -> (Vec<String>, String, Log) {
    let (address, seen) = start(server).await;
    let (client, log) = client(RealtimeWebSocketRequest::new(format!("ws://{address}/x")), slow);
    client.connect().await.unwrap();
    let _ = send(&client, "hello").await;
    until(&log, |lines| lines.last().is_some_and(|line| line == "closed")).await;
    let later = send(&client, "later").await;
    (lines(&log), later, seen)
}

const NOT_CONNECTED: &str = "The operation couldn’t be completed. Socket is not connected";
const PROTOCOL_ERROR: &str = "The operation couldn’t be completed. Protocol error";
const BAD_RESPONSE: &str = "There was a bad response from the server.";
const LOST: &str = "The network connection was lost.";

#[tokio::test]
async fn the_opening_request_and_the_frames_are_those_of_url_session() {
    let (address, seen) = start(Server::Frames(vec![frame(0x89, b"pp"), frame(0x81, b"pinged")])).await;
    let mut request = RealtimeWebSocketRequest::new(format!("ws://{address}/v1/x?a=b%20c"));
    request.set_value("key", "xi-api-key");
    request.set_value("κλειδί", "x-greek");
    request.set_value("é", "x-latin");
    request.set_value("a\nb", "x-broken");
    let (client, log) = client(request, Duration::ZERO);
    assert_eq!(send(&client, "early").await, "soniox_network: WebSocket is not connected.");
    client.connect().await.unwrap();
    assert_eq!(
        client.connect().await.unwrap_err().to_string(),
        "soniox_protocol: WebSocket client connect() called more than once."
    );
    assert_eq!(send(&client, "hello").await, "ok");
    until(&log, |lines| !lines.is_empty()).await;
    client.send_binary(Bytes::from_static(&[1, 2])).await.unwrap();
    assert_eq!(send(&client, "").await, "ok");
    client.close();
    client.close();
    assert_eq!(send(&client, "late").await, "soniox_network: WebSocket is not connected.");
    until(&seen, |lines| lines.last().is_some_and(|line| line.starts_with("88"))).await;

    let seen = lines(&seen);
    assert_eq!(seen[1..], ["81:hello", "8a:pp", "82:\\x01\\x02", "81:", "88:\\x03\\xe8"]);
    let request = seen[0].strip_prefix("REQUEST ").unwrap();
    assert!(request.starts_with("GET /v1/x?a=b%20c HTTP/1.1\r\n"), "{request}");
    let header = |name: &str| {
        request.lines().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name).then_some(value)
        })
    };
    assert_eq!(header("host"), Some(address.as_str()));
    assert_eq!(header("connection"), Some("Upgrade"));
    assert_eq!(header("upgrade"), Some("websocket"));
    assert_eq!(header("sec-websocket-version"), Some("13"));
    assert_eq!(header("accept"), Some("*/*"));
    assert_eq!(header("accept-encoding"), Some("gzip, deflate"));
    assert_eq!(header("xi-api-key"), Some("key"));
    assert_eq!(header("x-greek"), Some(""));
    assert_eq!(header("x-latin"), Some("é"), "one Latin-1 byte");
    assert_eq!(header("x-broken"), None);
    // After close() nothing is reported.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(lines(&log), ["text pinged"]);
}

#[tokio::test]
async fn a_close_by_the_server_is_reported_with_its_reason() {
    for (sent, error, echoed) in [
        (
            close_frame(1008, "  API key not valid \n"),
            "The server closed the connection (1008): API key not valid",
            "88:\\x03\\xf0  API key not valid \\n",
        ),
        (close_frame(4001, "custom"), "The server closed the connection (4001): custom", "88:\\x0f\\xa1custom"),
        (close_frame(1000, ""), NOT_CONNECTED, "88:\\x03\\xe8"),
        (close_frame(1011, "  "), NOT_CONNECTED, "88:\\x03\\xf3  "),
        (frame(0x88, b""), NOT_CONNECTED, "88:"),
    ] {
        let (events, later, seen) = events_of(Server::Frames(vec![sent]), Duration::ZERO).await;
        assert_eq!(events, [format!("error {error}"), "closed".to_string()]);
        assert_eq!(later, NOT_CONNECTED);
        until(&seen, |lines| lines.len() == 3).await;
        assert_eq!(lines(&seen)[2], echoed);
    }
}

#[tokio::test]
async fn frames_wait_for_the_handler_and_come_before_the_end() {
    let burst: Vec<Vec<u8>> = (0..5).map(|index| frame(0x81, index.to_string().as_bytes())).collect();
    let texts = ["text 0", "text 1", "text 2", "text 3", "text 4"];
    let slow = Duration::from_millis(20);
    let with_close = [burst.clone(), vec![close_frame(1008, "bye")]].concat();
    let (events, _, _) = events_of(Server::Frames(with_close), slow).await;
    assert_eq!(events[..5], texts);
    assert_eq!(events[5..], ["error The server closed the connection (1008): bye", "closed"]);

    let (events, later, _) = events_of(Server::FramesThenDrop(burst), slow).await;
    assert_eq!(events[..5], texts);
    assert_eq!(events[5..], [format!("error {NOT_CONNECTED}"), "closed".to_string()]);
    assert_eq!(later, NOT_CONNECTED);
}

#[tokio::test]
async fn binary_and_fragmented_frames_and_broken_ones() {
    let frames = vec![
        frame(0x82, "καλά".as_bytes()),
        frame(0x82, b"\xFF\xFE"),
        frame(0x01, b"ab"),
        frame(0x89, b"q"),
        frame(0x80, b"cd"),
        frame(0x81, b""),
        frame(0x81, b"\xFF\xFE"),
    ];
    let (events, later, seen) = events_of(Server::Frames(frames), Duration::ZERO).await;
    assert_eq!(events, ["text καλά", "text abcd", "text ", &format!("error {PROTOCOL_ERROR}"), "closed"]);
    assert_eq!(later, PROTOCOL_ERROR);
    until(&seen, |lines| lines.last().is_some_and(|line| line == "88:\\x03\\xea")).await;

    for broken in [vec![0x81, 0x81, 1, 2, 3, 4, 5], vec![0xF1, 0x01, 0x41]] {
        let (events, _, _) = events_of(Server::Frames(vec![broken]), Duration::ZERO).await;
        assert_eq!(events, [format!("error {PROTOCOL_ERROR}"), "closed".to_string()]);
    }
}

#[tokio::test]
async fn a_message_may_have_one_mebibyte() {
    let frames = vec![frame(0x81, &vec![b'y'; 1 << 20]), frame(0x81, &vec![b'z'; (1 << 20) + 1])];
    let (events, later, seen) = events_of(Server::Frames(frames), Duration::ZERO).await;
    let too_long = "The operation couldn’t be completed. Message too long";
    assert_eq!(events, ["text 1048576 long", &format!("error {too_long}"), "closed"]);
    assert_eq!(later, too_long);
    until(&seen, |lines| lines.last().is_some_and(|line| line == "88:\\x03\\xf1")).await;
}

#[tokio::test]
async fn an_answer_that_is_not_an_upgrade_is_a_bad_response_whatever_its_status() {
    for answer in [
        "HTTP/1.1 401 X\r\nContent-Length: 2\r\n\r\nhi",
        "HTTP/1.1 403 X\r\nContent-Length: 2\r\n\r\nhi",
        "HTTP/1.1 500 X\r\nContent-Length: 2\r\n\r\nhi",
        "HTTP/1.1 200 X\r\nContent-Length: 2\r\n\r\nhi",
        "HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: AAAA\r\n\r\n",
    ] {
        let (events, later, _) = events_of(Server::Answer(answer), Duration::ZERO).await;
        assert_eq!(events, [format!("error {BAD_RESPONSE}"), "closed".to_string()], "{answer}");
        assert_eq!(later, BAD_RESPONSE);
    }
}

#[tokio::test]
async fn a_connection_lost_before_the_answer_is_tried_three_times() {
    let (events, later, seen) = events_of(Server::Hangup, Duration::ZERO).await;
    assert_eq!(events, [format!("error {LOST}"), "closed".to_string()]);
    assert_eq!(later, LOST);
    assert_eq!(lines(&seen).len(), 3);
}

#[tokio::test]
async fn failures_to_connect_carry_foundations_texts() {
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let hangs_up = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hangs_up_address = hangs_up.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = hangs_up.accept().await {
            drop(stream);
        }
    });
    for (url, text) in [
        (format!("ws://{unused}/"), "Could not connect to the server."),
        ("wss://nonexistent.invalid/".to_string(), "A server with the specified hostname could not be found."),
        (format!("wss://{hangs_up_address}/"), "A TLS error caused the secure connection to fail."),
        ("wss:x".to_string(), "bad URL"),
        ("wss:///p".to_string(), "Could not connect to the server."),
        ("wss://h:99999/x".to_string(), "A server with the specified hostname could not be found."),
    ] {
        let (client, log) = client(RealtimeWebSocketRequest::new(url.clone()), Duration::ZERO);
        client.connect().await.unwrap();
        assert_eq!(send(&client, "x").await, text, "{url}");
        until(&log, |lines| lines.len() == 2).await;
        assert_eq!(lines(&log), [format!("error {text}"), "closed".to_string()], "{url}");
    }
}

#[tokio::test]
async fn closing_while_opening_cancels_what_waits_and_the_client_can_connect_again() {
    let (address, seen) = start(Server::Slow(Duration::from_millis(200))).await;
    let (client, log) = client(RealtimeWebSocketRequest::new(format!("ws://{address}/x")), Duration::ZERO);
    let client = Arc::new(client);
    client.connect().await.unwrap();
    let pending = tokio::spawn({
        let client = client.clone();
        async move { send(&client, "pending").await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    client.close();
    assert_eq!(pending.await.unwrap(), "cancelled");
    assert!(lines(&log).is_empty());

    client.connect().await.unwrap();
    assert_eq!(send(&client, "again").await, "ok");
    client.close();
    until(&seen, |lines| lines.last().is_some_and(|line| line == "88:\\x03\\xe8")).await;
    assert!(lines(&log).is_empty());
}

#[tokio::test]
async fn the_balance_request_and_its_errors() {
    let (address, seen) = start(Server::Answer(
        "HTTP/1.1 200 OK\r\nContent-Length: 33\r\nConnection: close\r\n\r\n{\"available_balance_usd\":\"12.34\"}",
    ))
    .await;
    let balance = SonioxBalanceClient::fetch_from(&format!("http://{address}/v1/organization/balance"), "org").await;
    assert_eq!(balance, Ok(SonioxBalance::new(12.34, false)));
    let request = lines(&seen)[0].clone();
    assert!(request.starts_with("REQUEST GET /v1/organization/balance HTTP/1.1\r\n"));
    assert!(request.to_lowercase().contains("\r\nauthorization: bearer org\r\n"));

    for (answer, code, text) in [
        ("HTTP/1.1 403 X\r\nContent-Length: 0\r\n\r\n", "soniox_auth", "Soniox refused the organization key (HTTP 403). It must be an organization API key"),
        ("HTTP/1.1 500 X\r\nContent-Length: 0\r\n\r\n", "soniox_network", "Soniox balance request failed (HTTP 500)."),
    ] {
        let (address, _) = start(Server::Answer(answer)).await;
        let error = SonioxBalanceClient::fetch_from(&format!("http://{address}/"), "org").await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(error.message.starts_with(text), "{}", error.message);
    }
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let error = SonioxBalanceClient::fetch_from(&format!("http://{unused}/"), "org").await.unwrap_err();
    assert_eq!(error.message, "Soniox balance could not be read: Could not connect to the server.");
}
