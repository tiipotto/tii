use std::net::TcpStream;
use std::time::Duration;

use tii::{TiiResult, WebsocketMessage, WebsocketReceiver, WebsocketSender, new_web_socket_client};

fn connect(address: &str, path: &str) -> TiiResult<(WebsocketSender, WebsocketReceiver)> {
  let stream = TcpStream::connect(address)?;
  stream.set_nodelay(true)?;
  stream.set_read_timeout(Some(Duration::from_secs(10)))?;
  new_web_socket_client(stream, address, path)
}

fn echo(address: &str, path: &str) -> TiiResult<()> {
  let (sender, mut receiver) = connect(address, path)?;
  while let Some(message) = receiver.read_message()? {
    if matches!(message, WebsocketMessage::Text(_) | WebsocketMessage::Binary(_)) {
      sender.send(message)?;
    }
  }
  Ok(())
}

fn main() -> TiiResult<()> {
  let address = std::env::args().nth(1).unwrap_or("127.0.0.1:9001".to_string());

  let (_sender, mut receiver) = connect(&address, "/getCaseCount")?;
  let count = receiver.read_message()?;
  let count = count.as_ref().and_then(|message| message.text()).unwrap_or_default();
  let count: usize = count.parse()?;
  receiver.read_message()?;

  for case in 1..=count {
    // Many cases violate the protocol on purpose, the report tells if the error is the right one.
    match echo(&address, &format!("/runCase?case={case}&agent=tii")) {
      Ok(()) => println!("{case}/{count} closed"),
      Err(err) => println!("{case}/{count} failed: {err}"),
    }
  }

  echo(&address, "/updateReports?agent=tii")
}
