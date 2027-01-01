use std::time::Duration;
use tii::ServerBuilder;

#[test]
fn test_builder_sets_each_timeout() {
  let [connection, read, keep_alive, request_body, write] =
    [1, 2, 3, 4, 5].map(|secs| Some(Duration::from_secs(secs)));
  let server = ServerBuilder::builder(|builder| {
    builder
      .with_connection_timeout(connection)?
      .with_read_timeout(read)?
      .with_keep_alive_timeout(keep_alive)?
      .with_request_body_timeout(request_body)?
      .with_write_timeout(write)
  })
  .expect("server with timeouts");

  assert_eq!(server.connection_timeout(), connection);
  assert_eq!(server.read_timeout(), read);
  assert_eq!(server.keep_alive_timeout(), keep_alive);
  assert_eq!(server.request_body_io_timeout(), request_body);
  assert_eq!(server.write_timeout(), write);
}
