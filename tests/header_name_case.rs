use mock_stream::MockStream;
use std::collections::{BTreeSet, HashSet};
use tii::{
  HttpHeaderName, MimeType, RequestContext, Response, ServerBuilder, StatusCode, TiiResult,
  WebsocketReceiver, WebsocketSender,
};

mod mock_stream;

fn strip_user(ctx: &mut RequestContext) -> TiiResult<Option<Response>> {
  ctx.remove_headers("X-User")?;
  Ok(None)
}

fn headers_route(ctx: &RequestContext) -> Response {
  for name in ["X-Token", "x-token", "X-TOKEN"] {
    assert_eq!(ctx.get_header(name), Some("a"), "{name}");
    assert_eq!(ctx.get_headers(name), ["a", "b"], "{name}");
  }
  let names = ctx.iter_headers().map(|header| format!("{}\n", header.name)).collect::<String>();
  Response::ok(names, MimeType::TextPlain)
}

fn websocket_route(_: &RequestContext, _: WebsocketReceiver, _: WebsocketSender) -> TiiResult<()> {
  Ok(())
}

fn exchange(request: &str) -> String {
  let server = ServerBuilder::default()
    .router(|rt| {
      rt.with_pre_routing_request_filter(strip_user)?
        .route_any("/headers", headers_route)?
        .ws_route_get("/ws", websocket_route)
    })
    .expect("ERR")
    .build();
  let stream = MockStream::with_str(request);
  server.handle_connection(stream.to_stream()).expect("ERR");
  stream.copy_written_data_to_string()
}

#[test]
fn custom_names_are_equal_in_any_case() {
  let names = ["X-Token", "x-token", "X-TOKEN"].map(HttpHeaderName::from);
  assert!(names.iter().all(|name| *name == names[0]));
  assert_eq!(names.iter().collect::<HashSet<_>>().len(), 1);
  assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), 1);
  assert_ne!(names[0], HttpHeaderName::from("X-Tokens"));
}

#[test]
fn request_headers_are_found_and_removed_in_any_case() {
  let response =
    exchange("GET /headers HTTP/1.1\r\nx-token: a\r\nX-Token: b\r\nx-user: c\r\nX-USER: d\r\n\r\n");
  assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
  assert!(response.ends_with("\r\n\r\nx-token\nX-Token\n"), "{response}");
}

#[test]
fn response_headers_are_replaced_in_any_case() {
  let mut response = Response::new(StatusCode::OK).with_header("X-Token", "a").expect("ERR");
  response.set_header("x-token", "b").expect("ERR");
  assert_eq!(response.get_header("X-TOKEN"), Some("b"));
  response.remove_header("X-tOKEN");
  assert_eq!(response.get_header("x-token"), None);
}

#[test]
fn websocket_handshake_accepts_lowercase_names() {
  let request = "GET /ws HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ";
  for request in [request.to_string(), request.replace("Sec-WebSocket", "sec-websocket")] {
    let response = exchange(&format!("{request}dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"));
    assert!(response.starts_with("HTTP/1.1 101 Switching Protocols\r\n"), "{response}");
    assert!(response.contains("\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
  }
}
