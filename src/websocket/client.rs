use crate::stream::IntoConnectionStream;
use crate::tii_error::{RequestHeadParsingError, TiiError, TiiResult};
use crate::util::{random_bytes, websocket_accept_key};
use crate::websocket::ws_stream::{
  new_pair, Role, WebsocketReceiver, WebsocketSender, DEFAULT_MAX_WEBSOCKET_MESSAGE_SIZE,
};
use base64::prelude::BASE64_STANDARD;
use base64::Engine;
use std::io::ErrorKind;

const MAX_RESPONSE_HEAD_SIZE: usize = 16 * 1024;
const OWS: [char; 2] = [' ', '\t'];

/// Opens a WebSocket as the client side of an already connected stream.
/// `host` is the value of the Host header and `path` may contain a query.
pub fn new_web_socket_client(
  stream: impl IntoConnectionStream,
  host: impl AsRef<str>,
  path: impl AsRef<str>,
) -> TiiResult<(WebsocketSender, WebsocketReceiver)> {
  let (host, path) = (host.as_ref(), path.as_ref());
  if host.is_empty()
    || !path.starts_with('/')
    || path.contains('#')
    || !host.bytes().chain(path.bytes()).all(|byte| byte.is_ascii_graphic())
  {
    return Err(TiiError::new_io(ErrorKind::InvalidInput, "Invalid host or path for a WebSocket"));
  }

  let stream = stream.into_connection_stream();
  let key = BASE64_STANDARD.encode(random_bytes::<16>()?);
  let request = format!(
    "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
    Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
  );
  stream.write_all(request.as_bytes())?;
  stream.flush()?;

  let invalid = |part: &str| {
    TiiError::from(RequestHeadParsingError::InvalidWebSocketUpgradeResponse(part.to_string()))
  };
  let valid_text = |text: &str| text.bytes().all(|b| b == b'\t' || !b.is_ascii_control());
  let mut head = Vec::new();
  let mut remaining = MAX_RESPONSE_HEAD_SIZE;
  loop {
    if remaining == 0 {
      return Err(RequestHeadParsingError::WebSocketUpgradeResponseTooLong.into());
    }
    let count = stream.read_until(b'\n', remaining, &mut head)?;
    if count == 0 {
      return Err(TiiError::from_io_kind(ErrorKind::UnexpectedEof));
    }
    remaining -= count;
    let Some(bytes) = head.strip_suffix(b"\r\n\r\n") else {
      continue;
    };

    let response = String::from_utf8_lossy(bytes);
    let mut lines = response.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
      .strip_prefix("HTTP/1.1 ")
      .and_then(|rest| rest.split_once(' '))
      .filter(|(code, reason)| {
        code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()) && valid_text(reason)
      })
      .and_then(|(code, _)| code.parse().ok())
      .ok_or_else(|| invalid(status_line))?;
    if !(100..200).contains(&status) {
      return Err(RequestHeadParsingError::WebSocketUpgradeRejected(status).into());
    }

    let mut headers = Vec::new();
    for line in lines {
      let (name, value) = line.split_once(':').ok_or_else(|| invalid(line))?;
      if name.is_empty()
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        || !valid_text(value)
      {
        return Err(invalid(line));
      }
      headers.push((name, value.trim_matches(OWS)));
    }
    if status != 101 {
      head.clear();
      continue;
    }

    let values = |name: &str| -> Vec<&str> {
      headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
        .collect()
    };

    let upgrade = values("Upgrade");
    let connection = values("Connection").join(",");
    let checks = [
      ("Upgrade", matches!(upgrade[..], [value] if value.eq_ignore_ascii_case("websocket"))),
      (
        "Connection",
        connection.split(',').any(|v| v.trim_matches(OWS).eq_ignore_ascii_case("upgrade")),
      ),
      ("Sec-WebSocket-Accept", values("Sec-WebSocket-Accept") == [websocket_accept_key(&key)]),
      ("Sec-WebSocket-Extensions", values("Sec-WebSocket-Extensions").is_empty()),
      ("Sec-WebSocket-Protocol", values("Sec-WebSocket-Protocol").is_empty()),
    ];
    if let Some((name, _)) = checks.iter().find(|(_, valid)| !valid) {
      return Err(invalid(name));
    }

    return Ok(new_pair(stream, Role::Client, DEFAULT_MAX_WEBSOCKET_MESSAGE_SIZE));
  }
}
