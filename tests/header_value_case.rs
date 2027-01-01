use mock_stream::MockStream;
use tii::{
  ByteRange, MimeCharset, MimeType, MimeTypeWithCharset, RequestContext, Response, ServerBuilder,
  TiiResult,
};

mod mock_stream;

fn exchange(endpoint: fn(&RequestContext) -> TiiResult<Response>, request: &[u8]) -> String {
  let server =
    ServerBuilder::default().router(|rt| rt.route_any("/", endpoint)).expect("ERR").build();
  let stream = MockStream::with_slice(request);
  server.handle_connection(stream.to_stream()).expect("ERR");
  stream.copy_written_data_to_string()
}

fn echo(ctx: &RequestContext) -> TiiResult<Response> {
  let body = ctx.request_body().map(|body| body.read_to_vec(usize::MAX)).transpose()?;
  Ok(Response::ok(body.unwrap_or_default(), MimeType::TextPlain))
}

#[test]
fn mime_types_are_matched_in_any_case() {
  let server = ServerBuilder::default()
    .router(|rt| {
      rt.begin_get("/", |route| {
        route
          .consumes(MimeType::ApplicationJson)
          .produces(MimeType::ApplicationJson)
          .endpoint(|_: &RequestContext| Response::ok("{}", MimeType::ApplicationJson))
      })
    })
    .expect("ERR")
    .build();

  for (header, status) in [
    ("Content-Type: Application/JSON", "200 OK"),
    ("Content-Type: Text/HTML", "415 Unsupported Media Type"),
    ("Accept: Application/JSON", "200 OK"),
    ("Accept: APPLICATION/*", "200 OK"),
    ("Accept: TEXT/HTML", "406 Not Acceptable"),
  ] {
    let stream = MockStream::with_str(&format!("GET / HTTP/1.1\r\n{header}\r\n\r\n"));
    server.handle_connection(stream.to_stream()).expect("ERR");
    let response = stream.copy_written_data_to_string();
    assert!(response.starts_with(&format!("HTTP/1.1 {status}\r\n")), "{header}: {response}");
  }
}

#[test]
fn encodings_are_matched_in_any_case() {
  let gzip = include_bytes!("./tc53.gz").as_slice();
  let chunked_gzip = [b"2b\r\n", gzip, b"\r\n0\r\n\r\n"].concat();
  let json = "{ \"mydummy\" : \"json\" }\n";

  for (headers, body, expected) in [
    ("Transfer-Encoding: Chunked", b"5\r\nhello\r\n0\r\n\r\n".as_slice(), "hello"),
    ("Transfer-Encoding: GZIP, Chunked", &chunked_gzip, json),
    ("Content-Encoding: GZIP\r\nContent-Length: 43", gzip, json),
    ("Content-Encoding: X-Gzip\r\nTransfer-Encoding: CHUNKED", &chunked_gzip, json),
  ] {
    let head = format!("POST / HTTP/1.1\r\n{headers}\r\n\r\n");
    let response = exchange(echo, &[head.as_bytes(), body].concat());
    assert!(response.ends_with(&format!("\r\n\r\n{expected}")), "{headers}: {response}");
  }
}

#[test]
fn accepts_gzip_in_any_case() {
  for value in ["gzip", "GZIP", "deflate, X-Gzip"] {
    let response = exchange(
      |ctx| Ok(Response::ok(ctx.accepts_gzip().to_string(), MimeType::TextPlain)),
      format!("GET / HTTP/1.1\r\nAccept-Encoding: {value}\r\n\r\n").as_bytes(),
    );
    assert!(response.ends_with("\r\n\r\ntrue"), "{value}: {response}");
  }
}

#[test]
fn connection_is_kept_alive_in_any_case() {
  for value in ["keep-alive", "Keep-Alive"] {
    let request = format!("GET / HTTP/1.1\r\nConnection: {value}\r\n\r\n");
    let response = exchange(echo, request.repeat(2).as_bytes());
    assert_eq!(response.matches("HTTP/1.1 200 OK\r\n").count(), 2, "{value}: {response}");
  }
}

#[test]
fn ranges_charsets_and_chunk_sizes_are_read_in_any_case() {
  let response = exchange(
    |ctx| {
      let range = ctx.get_byte_range();
      let content_type = ctx.get_content_type().cloned();
      let length = ctx.request_body().map(|body| body.read_to_vec(usize::MAX)).transpose()?;
      assert_eq!(range, Some(ByteRange::Range(0, 5)));
      assert_eq!(
        content_type,
        Some(MimeTypeWithCharset::new(MimeType::TextPlain, MimeCharset::Utf8))
      );
      Ok(Response::ok(format!("{:?}", length.map(|body| body.len())), MimeType::TextPlain))
    },
    b"POST / HTTP/1.1\r\nRange: BYTES=0-5\r\nContent-Type: text/plain; Charset=Utf-8\r\nTransfer-Encoding: chunked\r\n\r\nA\r\n0123456789\r\na\r\n0123456789\r\n0\r\n\r\n",
  );
  assert!(response.ends_with("\r\n\r\nSome(20)"), "{response}");
}

#[test]
fn paths_methods_cookies_and_versions_keep_their_case() {
  let server = ServerBuilder::default()
    .router(|rt| {
      rt.route_get("/Path", |ctx: &RequestContext| {
        assert!(ctx.get_cookie("Id").is_some());
        assert!(ctx.get_cookie("id").is_none());
        Response::no_content()
      })
    })
    .expect("ERR")
    .build();

  for (request_line, status) in [
    ("GET /Path HTTP/1.1", "HTTP/1.1 204 No Content"),
    ("GET /path HTTP/1.1", "HTTP/1.1 404 Not Found"),
    ("get /Path HTTP/1.1", "HTTP/1.1 405 Method Not Allowed"),
    ("GET /Path http/1.1", ""),
  ] {
    let stream = MockStream::with_str(&format!("{request_line}\r\nCookie: Id=1\r\n\r\n"));
    let result = server.handle_connection(stream.to_stream());
    let response = stream.copy_written_data_to_string();
    assert_eq!(response.split("\r\n").next(), Some(status), "{request_line}");
    assert_eq!(result.is_err(), status.is_empty(), "{request_line}");
  }
}
