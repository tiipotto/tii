use crate::mock_stream::MockStream;
use tii::{RequestContext, RequestHeadParsingError, Response, ServerBuilder, TiiError, TiiResult};

mod mock_stream;

fn count_route(ctx: &RequestContext) -> TiiResult<Response> {
  Ok(Response::no_content().with_header("X-Count", ctx.iter_headers().count().to_string())?)
}

fn send(header_lines: usize) -> (TiiResult<()>, String) {
  let server =
    ServerBuilder::default().router(|rt| rt.route_any("/*", count_route)).expect("ERR").build();
  let request = format!("GET / HTTP/1.1\r\n{}\r\n", "X-A: b\r\n".repeat(header_lines));
  let stream = MockStream::with_str(request.as_str());
  let result = server.handle_connection(stream.to_stream());
  (result, stream.copy_written_data_to_string())
}

#[test]
pub fn tc72_accepts_2048_header_lines() {
  let (_, response) = send(2048);
  assert!(response.starts_with("HTTP/1.1 204"), "{response}");
  assert!(response.contains("X-Count: 2048\r\n"), "{response}");
}

#[test]
pub fn tc72_rejects_2049_header_lines() {
  let (result, _) = send(2049);
  match result.unwrap_err() {
    TiiError::RequestHeadParsing(RequestHeadParsingError::TooManyHeaderLines) => (),
    e => panic!("Unexpected error {e}"),
  }
}
