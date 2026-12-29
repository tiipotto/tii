use std::io::Write;
use tii::{RequestContext, Response, ServerBuilder, TiiResult};

mod mock_stream;

const LIMIT: usize = 64 * 1024;

fn echo_len(ctx: &RequestContext) -> TiiResult<Response> {
  let body = ctx.request_body().unwrap().read_to_vec()?;
  Ok(Response::no_content().with_header("X-Len", body.len().to_string())?)
}

fn gzip(len: usize) -> Vec<u8> {
  let mut encoder = libflate::gzip::Encoder::new(Vec::new()).unwrap();
  encoder.write_all(&vec![b'X'; len]).unwrap();
  encoder.finish().into_result().unwrap()
}

fn send(headers: &str, body: &[u8], limit: Option<u64>) -> String {
  let mut builder =
    ServerBuilder::default().router(|rt| rt.route_any("/upload", echo_len)).unwrap();
  if let Some(limit) = limit {
    builder = builder.with_max_decompressed_body_size(limit);
  }
  let mut request =
    format!("POST /upload HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{headers}\r\n\r\n")
      .into_bytes();
  request.extend_from_slice(body);
  let stream = mock_stream::MockStream::with_slice(&request);
  _ = builder.build().handle_connection(stream.to_stream());
  stream.copy_written_data_to_string()
}

fn chunked(body: &[u8]) -> Vec<u8> {
  let mut out = format!("{:x}\r\n", body.len()).into_bytes();
  out.extend_from_slice(body);
  out.extend_from_slice(b"\r\n0\r\n\r\n");
  out
}

fn send_all(len: usize, limit: Option<u64>) -> [String; 3] {
  let body = gzip(len);
  [
    send(&format!("Transfer-Encoding: gzip\r\nContent-Length: {len}"), &body, limit),
    send(&format!("Content-Encoding: gzip\r\nContent-Length: {}", body.len()), &body, limit),
    send("Content-Encoding: gzip\r\nTransfer-Encoding: chunked", &chunked(&body), limit),
  ]
}

#[test]
fn accepts_gzip_body_up_to_the_limit() {
  for response in send_all(LIMIT, Some(LIMIT as u64)) {
    assert!(response.starts_with("HTTP/1.1 204"), "{response}");
    assert!(response.contains(&format!("X-Len: {LIMIT}\r\n")), "{response}");
  }
}

#[test]
fn rejects_gzip_body_over_the_limit() {
  for response in send_all(LIMIT + 1, Some(LIMIT as u64)) {
    assert!(response.starts_with("HTTP/1.1 500"), "{response}");
  }
}

#[test]
fn default_limit_is_16_mib() {
  for response in send_all(16 * 1024 * 1024 + 1, None) {
    assert!(response.starts_with("HTTP/1.1 500"), "{response}");
  }
}

#[test]
fn does_not_limit_uncompressed_body() {
  let len = LIMIT + 1;
  let response = send(&format!("Content-Length: {len}"), &vec![b'X'; len], Some(LIMIT as u64));
  assert!(response.contains(&format!("X-Len: {len}\r\n")), "{response}");
}
