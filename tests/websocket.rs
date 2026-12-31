use crate::mock_stream::MockStream;
use std::io::ErrorKind;
use tii::{
  RequestContext, Server, ServerBuilder, TiiError, TiiResult, WebsocketError, WebsocketMessage,
  WebsocketReceiver, WebsocketSender,
};

mod mock_stream;

const MASK: [u8; 4] = [0x11, 0x22, 0x33, 0x44];

fn frame_head(first_byte: u8, length: u64) -> Vec<u8> {
  let mut head = vec![first_byte, 0xFF];
  head.extend_from_slice(&length.to_be_bytes());
  head.extend_from_slice(&MASK);
  head
}

fn frame(first_byte: u8, payload: &[u8]) -> Vec<u8> {
  let mut frame = if payload.len() < 126 {
    let len = u8::try_from(payload.len()).expect("short frame length");
    let mut head = vec![first_byte, 0x80 | len];
    head.extend_from_slice(&MASK);
    head
  } else {
    frame_head(first_byte, u64::try_from(payload.len()).expect("frame length"))
  };
  frame.extend(payload.iter().zip(MASK.iter().cycle()).map(|(byte, mask)| byte ^ mask));
  frame
}

fn close_frame(code: u16) -> Vec<u8> {
  let [hi, lo] = code.to_be_bytes();
  vec![0x88, 2, hi, lo]
}

fn echo_server() -> ServerBuilder {
  ServerBuilder::default().router(|rt| rt.ws_route_get("/ws", echo)).expect("WebSocket route")
}
fn echo_server_limited(max_size: usize) -> ServerBuilder {
  ServerBuilder::default()
    .router(|rt| rt.with_max_websocket_message_size(max_size).ws_route_get("/ws", echo))
    .expect("WebSocket route")
}

/// Sends the client frames after the handshake.
/// Returns the result of the connection and everything the server sent after the handshake.
fn exchange(server: &Server, client_frames: &[Vec<u8>]) -> (TiiResult<()>, Vec<u8>) {
  let mut data = b"GET /ws HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
    Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    .to_vec();
  data.extend(client_frames.concat());

  let stream = MockStream::with_slice(&data);
  let result = server.handle_connection(stream.to_stream());
  let written = stream.copy_written_data();
  let head_end = written.windows(4).position(|w| w == b"\r\n\r\n").expect("end of headers");
  (result, written.split_at(head_end + 4).1.to_vec())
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

fn echo_max_4_bytes(
  request: &RequestContext,
  mut receiver: WebsocketReceiver,
  sender: WebsocketSender,
) -> TiiResult<()> {
  receiver.set_max_message_size(4);
  echo(request, receiver, sender)
}

#[test]
fn test_huge_frame_length_is_rejected() {
  let (result, sent) = exchange(&echo_server().build(), &[frame_head(0x82, 1 << 40)]);
  assert_eq!(sent, close_frame(1009));
  assert!(matches!(result, Err(TiiError::Websocket(WebsocketError::MessageTooBig))));
}

#[test]
fn test_frame_length_with_top_bit_is_rejected() {
  let (result, sent) = exchange(&echo_server().build(), &[frame_head(0x82, 1 << 63)]);
  assert_eq!(sent, close_frame(1002));
  assert!(matches!(result, Err(TiiError::Websocket(WebsocketError::InvalidFrame))));
}

#[test]
fn test_fragments_exceeding_the_default_limit_are_rejected() {
  let frames = [frame(0x02, &vec![0; 1024 * 1024]), frame_head(0x00, 16 * 1024 * 1024)];
  let (result, sent) = exchange(&echo_server().build(), &frames);
  assert_eq!(sent, close_frame(1009));
  assert_eq!(result.expect_err("oversized message").kind(), ErrorKind::InvalidData);
}

#[test]
fn test_configured_limit() {
  let server = echo_server_limited(4).build();
  // The limit is inclusive, applies per message and does not count control frames.
  let (result, sent) = exchange(
    &server,
    &[
      frame(0x82, b"1234"),
      frame(0x02, b"12"),
      frame(0x00, b"34"),
      frame(0x89, b"ping!"),
      frame(0x80, b""),
      frame(0x88, b"\x03\xe8goodbye"),
    ],
  );
  result.expect("messages at the limit");
  assert_eq!(sent, b"\x82\x041234\x8a\x05ping!\x82\x041234\x88\x09\x03\xe8goodbye");

  let (result, sent) = exchange(&server, &[frame(0x82, b"12345")]);
  assert_eq!(sent, close_frame(1009));
  assert_eq!(result.expect_err("server limit").kind(), ErrorKind::InvalidData);

  let server = ServerBuilder::builder(|builder| {
    builder.router(|rt| rt.with_max_websocket_message_size(5).ws_route_get("/ws", echo_max_4_bytes))
  })
  .expect("server with receiver override");
  let (result, sent) = exchange(&server, &[frame(0x02, b"1234"), frame(0x80, b"5")]);
  assert_eq!(sent, close_frame(1009));
  assert_eq!(result.expect_err("receiver limit").kind(), ErrorKind::InvalidData);
}
