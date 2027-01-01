#![cfg(feature = "log")]

use log::{LevelFilter, Log, Metadata, Record};
use mock_stream::MockStream;
use std::sync::Mutex;
use tii::{RequestContext, Response, ServerBuilder};

mod mock_stream;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Recorder;

impl Log for Recorder {
  fn enabled(&self, _: &Metadata<'_>) -> bool {
    true
  }

  fn log(&self, record: &Record<'_>) {
    LINES.lock().expect("lock").push(record.args().to_string());
  }

  fn flush(&self) {}
}

#[test]
fn authorization_is_masked_in_any_case() {
  log::set_logger(&Recorder).expect("logger");
  log::set_max_level(LevelFilter::Trace);
  let server = ServerBuilder::default()
    .router(|rt| rt.route_any("/", |_: &RequestContext| Response::no_content()))
    .expect("ERR")
    .build();

  for name in ["Authorization", "authorization", "AUTHORIZATION"] {
    LINES.lock().expect("lock").clear();
    let request = format!("GET / HTTP/1.1\r\n{name}: secret\r\nX-Token: visible\r\n\r\n");
    server.handle_connection(MockStream::with_str(&request).to_stream()).expect("ERR");

    let lines = LINES.lock().expect("lock").join("\n");
    assert!(lines.contains("Authorization: ***MASKED***"), "{name}: {lines}");
    assert!(lines.contains("X-Token: visible"), "{name}: {lines}");
    assert!(!lines.contains("secret"), "{name}: {lines}");
  }
}
