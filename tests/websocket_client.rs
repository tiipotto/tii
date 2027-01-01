#![cfg(feature = "websocket_client")]

use base64::prelude::BASE64_STANDARD;
use base64::Engine;
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tii::{
  new_web_socket_client, ReadMessageTimeoutResult, RequestContext, RequestHeadParsingError,
  ServerBuilder, TiiError, TiiResult, WebsocketEndpoint, WebsocketError, WebsocketMessage,
  WebsocketReceiver, WebsocketSender,
};

const TIMEOUT: Duration = Duration::from_secs(10);
const HOST: &str = "localhost:1234";
const PATH: &str = "/ws?room=1";

fn spawn_server<T: Send + 'static>(
  serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (TcpStream, JoinHandle<T>) {
  let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
  let client = TcpStream::connect(listener.local_addr().expect("test server address"))
    .expect("connect to test server");
  client.set_read_timeout(Some(TIMEOUT)).expect("set read timeout");
  let server = thread::spawn(move || {
    let (stream, _) = listener.accept().expect("accept client");
    stream.set_read_timeout(Some(TIMEOUT)).expect("set read timeout");
    serve(stream)
  });
  (client, server)
}

fn tii_server(
  handler: impl WebsocketEndpoint + 'static,
) -> (WebsocketSender, WebsocketReceiver, JoinHandle<TiiResult<()>>) {
  let server = ServerBuilder::default()
    .router(|rt| rt.ws_route_get("/ws", handler))
    .expect("register WebSocket route")
    .build();
  let (stream, server) = spawn_server(move |stream| server.handle_connection(stream));
  let (sender, receiver) = new_web_socket_client(stream, HOST, PATH).expect("upgrade to WebSocket");
  (sender, receiver, server)
}

fn accept_upgrade(stream: &mut TcpStream) -> String {
  let mut head = Vec::new();
  while !head.ends_with(b"\r\n\r\n") {
    let mut byte = [0];
    stream.read_exact(&mut byte).expect("read request head");
    head.extend(byte);
  }
  let head = String::from_utf8(head).expect("UTF-8 request head");
  assert!(head.starts_with("GET /ws?room=1 HTTP/1.1\r\nHost: localhost:1234\r\n"), "{head}");
  let key = head
    .lines()
    .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
    .expect("Sec-WebSocket-Key header");
  assert_eq!(BASE64_STANDARD.decode(key).expect("base64 handshake key").len(), 16);
  BASE64_STANDARD.encode(
    Sha1::new().chain_update(key).chain_update("258EAFA5-E914-47DA-95CA-C5AB0DC85B11").finalize(),
  )
}

fn raw_server<T: Send + 'static>(
  first_frames: &'static [u8],
  serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (WebsocketSender, WebsocketReceiver, JoinHandle<T>) {
  let (stream, server) = spawn_server(move |mut stream| {
    let accept = accept_upgrade(&mut stream);
    let mut response = format!(
      "HTTP/1.1 101 Switching Protocols\r\nupgrade: WebSocket\r\n\
      connection: keep-alive, upgrade\r\nsec-websocket-accept: {accept}\r\n\r\n"
    )
    .into_bytes();
    response.extend_from_slice(first_frames);
    stream.write_all(&response).expect("send upgrade response");
    serve(stream)
  });
  let (sender, receiver) = new_web_socket_client(stream, HOST, PATH).expect("upgrade to WebSocket");
  (sender, receiver, server)
}

fn read_frame(stream: &mut TcpStream) -> (u8, [u8; 4], Vec<u8>) {
  let mut head = [0; 2];
  stream.read_exact(&mut head).expect("read frame header");
  assert_eq!(head[1] & 0x80, 0x80, "client frame is not masked");
  assert!(head[1] & 0x7F < 126);
  let mut key = [0; 4];
  stream.read_exact(&mut key).expect("read masking key");
  let mut payload = vec![0; usize::from(head[1] & 0x7F)];
  stream.read_exact(&mut payload).expect("read frame payload");
  payload.iter_mut().zip(key.iter().cycle()).for_each(|(byte, mask)| *byte ^= mask);
  (head[0], key, payload)
}

fn assert_client_waits_for_the_server_to_close(stream: &mut TcpStream) {
  stream.set_read_timeout(Some(Duration::from_millis(300))).expect("set close timeout");
  let err = stream.read(&mut [0]).expect_err("client closed the connection first");
  assert!(matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "{err}");
}

fn echo(
  _: &RequestContext,
  mut receiver: WebsocketReceiver,
  sender: WebsocketSender,
) -> TiiResult<()> {
  while let Some(message) = receiver.read_message()? {
    if matches!(message, WebsocketMessage::Text(_) | WebsocketMessage::Binary(_)) {
      sender.send(message)?;
    }
  }
  Ok(())
}

#[test]
fn test_echo() -> TiiResult<()> {
  let (sender, mut receiver, server) = tii_server(echo);
  sender.text("hällo")?;
  assert_eq!(receiver.read_message()?.expect("expected a message").text(), Some("hällo"));

  for size in [0, 1, 125, 126, 65535, 65536, 1024 * 1024 + 3] {
    let data: Vec<u8> = (0..size).map(|i| i as u8).collect();
    sender.binary(data.clone())?;
    assert_eq!(
      receiver.read_message()?.expect("expected a message").bytes(),
      Some(data.as_slice())
    );
  }

  sender.ping()?;
  assert!(matches!(receiver.read_message()?, Some(WebsocketMessage::Pong)));

  let timeout = receiver.read_message_timeout(Some(Duration::from_millis(50)))?;
  assert!(matches!(timeout, ReadMessageTimeoutResult::Timeout));

  sender.close()?;
  assert!(sender.text("late").is_err());
  assert!(receiver.read_message()?.is_none());
  server.join().expect("server panicked")?;
  Ok(())
}

#[test]
fn test_send_while_another_thread_is_blocked_reading() -> TiiResult<()> {
  let (sender, mut receiver, server) =
    tii_server(|_: &RequestContext, mut receiver: WebsocketReceiver, sender: WebsocketSender| {
      for expected in 0..100 {
        assert_eq!(
          receiver.read_message()?.expect("expected a message").text(),
          Some(expected.to_string().as_str())
        );
      }
      sender.text("got all")?;
      assert!(receiver.read_message()?.is_none());
      TiiResult::Ok(())
    });

  let (events, received) = mpsc::channel();
  let reader = thread::spawn(move || {
    events.send(None).expect("signal reader ready");
    while let Some(message) = receiver.read_message().expect("read server confirmation") {
      events.send(Some(message)).expect("forward server confirmation");
    }
  });
  assert!(received.recv_timeout(TIMEOUT)?.is_none());
  assert!(received.recv_timeout(Duration::from_millis(100)).is_err());

  for number in 0..100 {
    sender.text(number)?;
  }
  assert_eq!(
    received.recv_timeout(TIMEOUT)?.expect("expected server confirmation").text(),
    Some("got all")
  );

  sender.close()?;
  reader.join().expect("reader panicked");
  server.join().expect("server panicked")?;
  Ok(())
}

#[test]
fn test_fragments_ping_and_pong() -> TiiResult<()> {
  let frames = b"\x01\x02ab\x89\x02hi\x00\x02cd\x8a\x00\x80\x01e\x82\x01f";
  let (sender, mut receiver, server) = raw_server(frames, |mut stream| {
    let frames: Vec<_> = (0..5).map(|_| read_frame(&mut stream)).collect();
    stream.write_all(b"\x88\x02\x03\xe8").expect("send close");
    frames
  });

  assert!(matches!(receiver.read_message()?, Some(WebsocketMessage::Ping)));
  assert!(matches!(receiver.read_message()?, Some(WebsocketMessage::Pong)));
  assert_eq!(receiver.read_message()?.expect("expected a message").text(), Some("abcde"));
  assert_eq!(receiver.read_message()?.expect("expected a message").bytes(), Some(b"f".as_slice()));
  sender.text("text")?;
  sender.ping()?;
  sender.pong()?;
  sender.close()?;
  assert!(receiver.read_message()?.is_none());

  let frames = server.join().expect("server panicked");
  let sent: Vec<_> = frames.iter().map(|(head, _, data)| (*head, data.as_slice())).collect();
  let expected: [(u8, &[u8]); 5] =
    [(0x8A, b"hi"), (0x81, b"text"), (0x89, b""), (0x8A, b""), (0x88, b"")];
  assert_eq!(sent, expected);
  let keys: HashSet<_> = frames.iter().map(|(_, key, _)| *key).collect();
  assert_eq!(keys.len(), frames.len(), "masking keys are reused");
  Ok(())
}

#[test]
fn test_close_by_the_client() -> TiiResult<()> {
  let (sender, mut receiver, server) = raw_server(b"", |mut stream| {
    assert_eq!(read_frame(&mut stream).0, 0x88);
    stream.write_all(b"\x88\x00").expect("reply to close");
    assert_client_waits_for_the_server_to_close(&mut stream);
  });
  sender.close()?;
  assert!(receiver.read_message()?.is_none());
  assert!(receiver.read_message()?.is_none());
  drop((sender, receiver));
  server.join().expect("server panicked");
  Ok(())
}

#[test]
fn test_close_by_the_server() -> TiiResult<()> {
  let (sender, mut receiver, server) = raw_server(b"\x88\x05\x03\xe8bye", |mut stream| {
    let (head, _, payload) = read_frame(&mut stream);
    assert_eq!((head, payload.as_slice()), (0x88, b"\x03\xe8bye".as_slice()));
    assert_client_waits_for_the_server_to_close(&mut stream);
  });
  assert!(receiver.read_message()?.is_none());
  assert!(sender.is_closed());
  assert!(sender.text("late").is_err());
  drop((sender, receiver));
  server.join().expect("server panicked");

  let (_sender, mut receiver, server) =
    tii_server(|_: &RequestContext, mut receiver: WebsocketReceiver, sender: WebsocketSender| {
      sender.text("last")?;
      sender.close()?;
      assert!(receiver.read_message()?.is_none());
      TiiResult::Ok(())
    });
  assert_eq!(receiver.read_message()?.expect("expected a message").text(), Some("last"));
  assert!(receiver.read_message()?.is_none());
  server.join().expect("server panicked")?;
  Ok(())
}

#[test]
fn test_server_that_never_closes_the_connection() -> TiiResult<()> {
  let (stop, stopped) = mpsc::channel::<()>();
  let (_sender, mut receiver, server) = raw_server(b"\x88\x00", move |mut stream| {
    assert_eq!(read_frame(&mut stream).0, 0x88);
    while stopped.recv_timeout(Duration::from_millis(1)).is_err() {
      stream.write_all(b"\x81\x04late").expect("send late frame");
    }
  });
  let start = Instant::now();
  assert!(receiver.read_message()?.is_none());
  assert!((2..5).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
  stop.send(())?;
  server.join().expect("server panicked");
  Ok(())
}

#[test]
fn test_drop_sends_close() {
  let (sender, receiver, server) = raw_server(b"", |mut stream| {
    let frame = read_frame(&mut stream);
    assert_eq!(stream.read(&mut [0]).expect("read until disconnect"), 0);
    frame
  });
  drop((sender, receiver));
  let (head, _, payload) = server.join().expect("server panicked");
  assert_eq!((head, payload.len()), (0x88, 0));
}

#[test]
fn test_oversized_messages() -> TiiResult<()> {
  let (_sender, mut receiver, server) =
    raw_server(b"\x82\x041234\x02\x03123\x80\x0245", |mut stream| read_frame(&mut stream));
  receiver.set_max_message_size(4);
  assert_eq!(
    receiver.read_message()?.expect("expected a message").bytes(),
    Some(b"1234".as_slice())
  );
  let err = receiver.read_message().expect_err("invalid message");
  assert!(matches!(err, TiiError::Websocket(WebsocketError::MessageTooBig)), "{err}");
  let (head, _, payload) = server.join().expect("server panicked");
  assert_eq!((head, payload), (0x88, 1009u16.to_be_bytes().to_vec()));

  let (sender, mut receiver, server) = tii_server(
    |request: &RequestContext, mut receiver: WebsocketReceiver, sender: WebsocketSender| {
      receiver.set_max_message_size(4);
      echo(request, receiver, sender)
    },
  );
  sender.text("12345")?;
  assert!(receiver.read_message()?.is_none());
  assert_eq!(
    server.join().expect("server panicked").expect_err("oversized message").kind(),
    ErrorKind::InvalidData
  );
  Ok(())
}

#[test]
fn test_invalid_frames_from_the_server() {
  for frame in
    [b"\x81\x82\x01\x02\x03\x04ik".as_slice(), b"\x89\x80\x01\x02\x03\x04", b"\xc1\x02hi"]
  {
    let (sender, mut receiver, server) = raw_server(frame, |mut stream| read_frame(&mut stream));
    let err = receiver.read_message().expect_err("invalid message");
    assert!(matches!(err, TiiError::Websocket(WebsocketError::InvalidFrame)), "{err}");
    assert!(sender.is_closed());
    let (head, _, payload) = server.join().expect("server panicked");
    assert_eq!((head, payload), (0x88, 1002u16.to_be_bytes().to_vec()));
  }
}

#[test]
fn test_bad_handshake_replies() {
  use RequestHeadParsingError::{
    InvalidWebSocketUpgradeResponse, WebSocketUpgradeRejected, WebSocketUpgradeResponseTooLong,
  };
  let invalid = |part: &str| InvalidWebSocketUpgradeResponse(part.to_string());
  let ok = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n";
  let accept = "Sec-WebSocket-Accept: {accept}\r\n";
  let oversized = format!("{ok}{accept}X: {}\r\n\r\n", "x".repeat(16 * 1024));
  let many_headers = format!("{ok}{}", "X: 1\r\n".repeat(4 * 1024));
  let cases = [
    ("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into(), WebSocketUpgradeRejected(404)),
    ("HTTP/1.1 200 OK\r\n\r\n".into(), WebSocketUpgradeRejected(200)),
    ("HTTP/1.0 101 Hi\r\n\r\n".into(), invalid("HTTP/1.0 101 Hi")),
    ("nonsense\r\n\r\n".into(), invalid("nonsense")),
    ("\r\n\r\n".into(), invalid("")),
    (format!("{ok}\r\n"), invalid("Sec-WebSocket-Accept")),
    (
      format!("{ok}Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"),
      invalid("Sec-WebSocket-Accept"),
    ),
    (format!("{ok}{accept}{accept}\r\n"), invalid("Sec-WebSocket-Accept")),
    (format!("{ok}{accept}no colon\r\n\r\n"), invalid("no colon")),
    (format!("HTTP/1.1 101 Hi\r\nConnection: Upgrade\r\n{accept}\r\n"), invalid("Upgrade")),
    (
      format!("HTTP/1.1 101 Hi\r\nUpgrade: h2c\r\nConnection: Upgrade\r\n{accept}\r\n"),
      invalid("Upgrade"),
    ),
    (
      format!("HTTP/1.1 101 Hi\r\nUpgrade: websocket\r\nConnection: close\r\n{accept}\r\n"),
      invalid("Connection"),
    ),
    (
      format!("{ok}{accept}sec-websocket-extensions: permessage-deflate\r\n\r\n"),
      invalid("Sec-WebSocket-Extensions"),
    ),
    (
      format!("{ok}{accept}Sec-WebSocket-Protocol: chat\r\n\r\n"),
      invalid("Sec-WebSocket-Protocol"),
    ),
    (oversized, WebSocketUpgradeResponseTooLong),
    (many_headers, WebSocketUpgradeResponseTooLong),
  ];

  for (response, expected) in cases {
    let name = response.chars().take(160).collect::<String>();
    let (stream, server) = spawn_server(move |mut stream| {
      let accept = accept_upgrade(&mut stream);
      _ = stream.write_all(response.replace("{accept}", &accept).as_bytes());
    });
    let err = new_web_socket_client(stream, HOST, PATH).expect_err("invalid upgrade response");
    assert_eq!(err.downcast_ref::<RequestHeadParsingError>(), Some(&expected), "{name}");
    server.join().expect("server panicked");
  }
}

#[test]
fn test_disconnect_during_the_handshake() {
  let (stream, server) = spawn_server(|mut stream| {
    accept_upgrade(&mut stream);
    stream.write_all(b"HTTP/1.1 101 Switching").expect("send partial status line");
  });
  let err = new_web_socket_client(stream, HOST, PATH).expect_err("invalid upgrade response");
  assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
  server.join().expect("server panicked");
}

#[test]
fn test_invalid_host_or_path_is_not_sent() {
  for (host, path) in [
    ("", "/"),
    ("a b", "/"),
    ("a\r\nX: 1", "/"),
    ("a", ""),
    ("a", "ws"),
    ("a", "/ws HTTP/1.1\r\n"),
    ("a", "/ä"),
    ("a", "/ws#top"),
  ] {
    let (stream, server) =
      spawn_server(|mut stream| stream.read(&mut [0]).expect("read until disconnect"));
    let err = new_web_socket_client(stream, host, path).expect_err("invalid host or path");
    assert!(matches!(&err, TiiError::IO(err) if err.kind() == ErrorKind::InvalidInput), "{err}");
    assert_eq!(server.join().expect("server panicked"), 0);
  }
}
