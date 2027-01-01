//! Provides functionality for working with a WebSocket stream.

use crate::stream::ConnectionStream;
use crate::tii_error::WebsocketError::{
  InvalidFrame, MessageTooBig, TextMessageIsNotUtf8, UnexpectedOpcode,
};
use crate::tii_error::{TiiError, TiiResult};
use crate::util::{unwrap_poison, unwrap_some};
use crate::websocket::frame::{Frame, Opcode};
use crate::websocket::message::WebsocketMessage;
use crate::{error_log, trace_log, warn_log, WebsocketCloseCode};
use std::collections::VecDeque;
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(feature = "websocket_client")]
use std::time::Instant;

pub(crate) const DEFAULT_MAX_WEBSOCKET_MESSAGE_SIZE: usize = 16 * 1024 * 1024;

// https://www.rfc-editor.org/rfc/rfc6455#section-7.1.1
// The client should wait `a reasonable amount of time` for the server to close TCP first.
// Chromium also waits 2 seconds, because some servers never do.
#[cfg(feature = "websocket_client")]
const SERVER_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
  Server,
  #[cfg(feature = "websocket_client")]
  Client,
}

#[derive(Debug, PartialEq, Eq)]
enum CloseState {
  Open,
  CloseSent,
  Closed,
}

#[derive(Debug, PartialEq, Eq)]
enum WriteOutcome {
  Written,
  Closing,
}

#[derive(Debug)]
struct WebSocketGuard {
  role: Role,
  closed: AtomicBool,
  closing: AtomicBool,
  write_mutex: Mutex<CloseState>,
  stream: Box<dyn ConnectionStream>,
}

impl WebSocketGuard {
  fn is_closed(&self) -> bool {
    self.closed.load(SeqCst) || self.closing.load(SeqCst)
  }

  fn write_frame(&self, opcode: Opcode, payload: &[u8]) -> TiiResult<WriteOutcome> {
    let state = unwrap_poison(self.write_mutex.lock())?;
    let can_write =
      *state == CloseState::Open || (*state == CloseState::CloseSent && opcode == Opcode::Pong);
    if self.closed.load(SeqCst) || !can_write {
      return Ok(WriteOutcome::Closing);
    }
    self.write_locked(opcode, payload).inspect_err(|e| {
      self.closed.store(true, SeqCst);
      error_log!("WebSocketGuard::write_frame error: {}", e);
    })?;
    Ok(WriteOutcome::Written)
  }

  fn write_locked(&self, opcode: Opcode, payload: &[u8]) -> TiiResult<()> {
    let masking_key = match self.role {
      Role::Server => None,
      #[cfg(feature = "websocket_client")]
      Role::Client => Some(crate::util::random_bytes()?),
    };
    Frame::write_unowned_payload_frame(self.stream.as_stream_write(), opcode, payload, masking_key)
  }

  fn close(&self, reply: Option<&[u8]>) -> TiiResult<()> {
    let mut state = unwrap_poison(self.write_mutex.lock())?;
    if self.closed.load(SeqCst) {
      return Ok(());
    }
    let send = *state == CloseState::Open;
    self.closing.store(true, SeqCst);
    if reply.is_some() {
      *state = CloseState::Closed;
      self.closed.store(true, SeqCst);
    } else if send {
      *state = CloseState::CloseSent;
    } else {
      return Ok(());
    }
    if send {
      self
        .write_locked(Opcode::Close, reply.unwrap_or_default())
        .inspect_err(|_| self.closed.store(true, SeqCst))?;
    }
    #[cfg(feature = "websocket_client")]
    if reply.is_some() && self.role == Role::Client {
      drop(state);
      let stream = self.stream.as_stream_read();
      let start = Instant::now();
      let mut discarded = [0; 4096];
      while let Some(timeout) = SERVER_CLOSE_TIMEOUT.checked_sub(start.elapsed()) {
        if timeout.is_zero()
          || stream.set_read_timeout(Some(timeout)).is_err()
          || !matches!(stream.get_read_timeout(), Ok(Some(_)))
          || !matches!(stream.read(&mut discarded), Ok(1..))
        {
          break;
        }
      }
    }
    Ok(())
  }
}

/// Sending side of a web socket
#[derive(Debug, Clone)]
#[repr(transparent)]
pub struct WebsocketSender(Arc<WebSocketGuard>);

/// Creates a WebSocket pair for the server side of a connection with a byte limit per incoming message.
pub fn new_web_socket_stream(
  connection: &dyn ConnectionStream,
  max_message_size: usize,
) -> (WebsocketSender, WebsocketReceiver) {
  new_pair(connection.new_ref(), Role::Server, max_message_size)
}

pub(super) fn new_pair(
  stream: Box<dyn ConnectionStream>,
  role: Role,
  max_message_size: usize,
) -> (WebsocketSender, WebsocketReceiver) {
  let guard = Arc::new(WebSocketGuard {
    role,
    closed: AtomicBool::new(false),
    closing: AtomicBool::new(false),
    write_mutex: Mutex::new(CloseState::Open),
    stream,
  });

  let sender = WebsocketSender(guard.clone());

  let receiver = WebsocketReceiver {
    guard,
    state: None,
    max_message_size: WebsocketReceiver::clamp_message_size(max_message_size),
    cursor: Default::default(),
    unhandled_messages: Default::default(),
  };

  (sender, receiver)
}

impl WebsocketSender {
  fn write_frame(&self, opcode: Opcode, payload: &[u8]) -> TiiResult<()> {
    match self.0.write_frame(opcode, payload)? {
      WriteOutcome::Written => Ok(()),
      WriteOutcome::Closing => Err(io::Error::from(ErrorKind::ConnectionReset).into()),
    }
  }

  /// returns true once closing has started or the connection has failed
  #[must_use]
  pub fn is_closed(&self) -> bool {
    self.0.is_closed()
  }

  /// Sends a message to the peer.
  pub fn send(&self, message: WebsocketMessage) -> TiiResult<()> {
    match message {
      WebsocketMessage::Text(txt) => self.text(txt),
      WebsocketMessage::Binary(bin) => self.binary(bin),
      WebsocketMessage::Ping => self.ping(),
      WebsocketMessage::Pong => self.pong(),
    }
  }

  /// initiates a close, stopping further application writes.
  pub fn close(&self) -> TiiResult<()> {
    self.0.close(None)
  }

  /// Sends a binary message to the peer
  pub fn binary(&self, message: impl Into<Vec<u8>>) -> TiiResult<()> {
    self.write_frame(Opcode::Binary, &message.into())
  }

  /// Sends a text message to the peer
  pub fn text(&self, message: impl ToString) -> TiiResult<()> {
    self.write_frame(Opcode::Text, message.to_string().as_bytes())
  }

  /// Sends a ping to the peer.
  pub fn ping(&self) -> TiiResult<()> {
    self.write_frame(Opcode::Ping, &[])
  }

  /// Sends an empty pong message to the peer.
  pub fn pong(&self) -> TiiResult<()> {
    self.write_frame(Opcode::Pong, &[])
  }

  /// Attempts to get the peer address of this stream.
  pub fn peer_addr(&self) -> TiiResult<String> {
    Ok(self.0.stream.peer_addr()?)
  }
}

/// Receiving side of a web socket
#[derive(Debug)]
pub struct WebsocketReceiver {
  guard: Arc<WebSocketGuard>,
  /// First frame of an unfinished message, holding the payload of all fragments received so far.
  state: Option<Frame>,
  max_message_size: usize,
  cursor: Cursor<Vec<u8>>,
  unhandled_messages: VecDeque<WebsocketMessage>,
}

/// Return enum for the fn WebsocketReceiver::read_message_timeout
#[derive(Debug)]
pub enum ReadMessageTimeoutResult {
  /// We got a message without running into any timeout
  Message(WebsocketMessage),
  /// We got a timeout before the first byte of the next message was received.
  Timeout,
  /// We received the Close 'Message' without running into any timeout
  Closed,
}

impl WebsocketReceiver {
  fn clamp_message_size(size: usize) -> usize {
    size.min(isize::MAX.cast_unsigned())
  }

  #[cfg(feature = "extras")]
  pub(crate) fn read_timeout(&self) -> TiiResult<Option<Duration>> {
    Ok(self.guard.stream.get_read_timeout()?)
  }

  /// Overrides the byte limit per incoming message, including all fragments.
  /// The limit applies to the current message. Exceeding it triggers Close 1009.
  pub fn set_max_message_size(&mut self, size: usize) {
    self.max_message_size = Self::clamp_message_size(size);
  }

  fn remaining_message_size(&mut self) -> TiiResult<usize> {
    let buffered = self.state.as_ref().map_or(0, |message| message.payload.len());
    self
      .max_message_size
      .checked_sub(buffered)
      .ok_or(TiiError::Websocket(MessageTooBig))
      .inspect_err(|err| self.on_read_error(err))
  }

  /// initializes close, stopping further application writes.
  pub fn close(&self) -> TiiResult<()> {
    self.guard.close(None)
  }

  /// If the WebsocketReceiver is used with the "io::Read" trait then
  /// any ping/pong messages received are not handled. They are instead queued.
  /// This fn pop_front's the head of the queue.
  pub fn unhandled(&mut self) -> Option<WebsocketMessage> {
    self.unhandled_messages.pop_front()
  }

  /// receive the next complete message.
  /// Ok(None) indicates that the web socket is closed.
  pub fn read_message(&mut self) -> TiiResult<Option<WebsocketMessage>> {
    if let Some(message) = self.unhandled_messages.pop_front() {
      return Ok(Some(message));
    }

    self.read_next_frame()
  }

  /// This fn waits until timeout expires before the first byte of the next Message is received.
  ///
  /// The specified timeout is completely independent of the read timeout of the TiiServer.
  /// Values where timeout.is_zero() returns true may cause Err to be returned depending on how the
  /// underlying connection treats this value.
  ///
  /// The actual reading of the Message is still subject to the normal timeout mechanics.
  /// Should the client pause in the middle of a frame before sending the rest of it then
  /// this fn will return the fatal error Err(TimedOut).
  ///
  /// Passing None for timeout means Infinite timeout until either the client closes the connection
  /// sends a byte or the OS reset the connection;
  ///
  pub fn read_message_timeout(
    &mut self,
    timeout: Option<Duration>,
  ) -> TiiResult<ReadMessageTimeoutResult> {
    if let Some(message) = self.unhandled_messages.pop_front() {
      return Ok(ReadMessageTimeoutResult::Message(message));
    }

    if self.guard.stream.available() == 0 {
      if self.guard.closed.load(SeqCst) {
        return Ok(ReadMessageTimeoutResult::Closed);
      }

      self.remaining_message_size()?;
      let old_timeout = self.guard.stream.get_read_timeout()?.as_ref().cloned();
      if let Err(err) = self.guard.stream.set_read_timeout(timeout) {
        let err = TiiError::from(err);
        self.guard.closed.store(true, SeqCst);
        error_log!("WebsocketReceiver::read_message_timeout error setting timeout for 1st byte of next frame {}", &err);
        return Err(err);
      }
      let res = self.guard.stream.ensure_readable();
      let res2 = self.guard.stream.set_read_timeout(old_timeout);

      if let Err(err) = res2 {
        let err = TiiError::from(err);
        self.guard.closed.store(true, SeqCst);
        error_log!("WebsocketReceiver::read_message_timeout error setting timeout back to read timeout after waiting for 1st byte of next frame {}", &err);
        return Err(err);
      }

      if let Err(err) = res {
        if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
          return Ok(ReadMessageTimeoutResult::Timeout);
        }
        self.guard.closed.store(true, SeqCst);
        error_log!("WebsocketReceiver::read_message_timeout error while waiting for 1st byte of next frame {}", &err);
        return Err(TiiError::from(err));
      }
    }

    match self.read_next_frame() {
      Ok(Some(message)) => Ok(ReadMessageTimeoutResult::Message(message)),
      Ok(None) => Ok(ReadMessageTimeoutResult::Closed),
      Err(err) => Err(err),
    }
  }

  /// Attempts to read a message from the given stream.
  ///
  /// Silently responds to pings with pongs, as specified in [RFC 6455 Section 5.5.2](https://datatracker.ietf.org/doc/html/rfc6455#section-5.5.2).
  fn read_next_frame(&mut self) -> TiiResult<Option<WebsocketMessage>> {
    // Keep reading frames until we get the finish frame
    let message = loop {
      if self.guard.closed.load(SeqCst) {
        self.state = None;
        return Ok(None);
      }
      let remaining = self.remaining_message_size()?;
      let expect_mask = self.guard.role == Role::Server;
      let frame = Frame::from_stream(self.guard.stream.as_stream_read(), remaining, expect_mask)
        .inspect_err(|err| self.on_read_error(err))?;

      if self.guard.closed.load(SeqCst) {
        self.state = None;
        return Ok(None);
      }

      if frame.opcode == Opcode::Close {
        self.state = None;
        frame.validate_close_payload().inspect_err(|_| {
          self.guard.closed.store(true, SeqCst);
        })?;
        self.guard.close(Some(&frame.payload))?;
        return Ok(None);
      }

      if frame.opcode == Opcode::Ping {
        if self.guard.write_frame(Opcode::Pong, &frame.payload)? == WriteOutcome::Written {
          return Ok(Some(WebsocketMessage::Ping));
        }
        continue;
      }

      if self.guard.closing.load(SeqCst) {
        self.state = None;
        continue;
      }

      if frame.opcode == Opcode::Pong {
        return Ok(Some(WebsocketMessage::Pong));
      }

      let fin = frame.fin;
      let message = match (self.state.take(), frame.opcode) {
        (None, Opcode::Text | Opcode::Binary) => frame,
        (Some(mut message), Opcode::Continuation) => {
          message
            .payload
            .try_reserve(frame.payload.len())
            .map_err(|_| TiiError::Websocket(MessageTooBig))
            .inspect_err(|err| self.on_read_error(err))?;
          message.payload.extend_from_slice(&frame.payload);
          message
        }
        (Some(_), _) => return Err(TiiError::Websocket(UnexpectedOpcode)),
        (None, _) => {
          self.guard.closed.store(true, SeqCst);
          return Err(TiiError::Websocket(UnexpectedOpcode));
        }
      };
      if fin {
        break message;
      }
      self.state = Some(message);
    };

    if message.opcode == Opcode::Binary {
      return Ok(Some(WebsocketMessage::Binary(message.payload)));
    }

    let payload = String::from_utf8(message.payload).map_err(|e| {
      self.guard.closed.store(true, SeqCst);
      TiiError::Websocket(TextMessageIsNotUtf8(e.into_bytes()))
    })?;
    Ok(Some(WebsocketMessage::Text(payload)))
  }

  fn on_read_error(&mut self, err: &TiiError) {
    self.state = None;
    error_log!("WebsocketReceiver::read_next_frame error: {}", err);
    let status = match err {
      TiiError::Websocket(InvalidFrame) => Some(WebsocketCloseCode::ProtocolError),
      TiiError::Websocket(MessageTooBig) => Some(WebsocketCloseCode::MessageTooBig),
      _ => None,
    };
    if let Some(status) = status {
      if let Err(e) = self.guard.close(Some(&status.code().to_be_bytes())) {
        warn_log!("WebsocketReceiver::read_next_frame error sending Close: {}", e);
      }
    }
    self.guard.closed.store(true, SeqCst);
  }
}

impl Read for WebsocketReceiver {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    loop {
      let cnt = self.cursor.read(buf)?;
      if cnt != 0 {
        return Ok(cnt);
      }

      return match self.read_next_frame() {
        Ok(Some(message)) => {
          let bytes = match message {
            WebsocketMessage::Text(text) => text.into_bytes(),
            WebsocketMessage::Binary(bytes) => bytes,
            WebsocketMessage::Ping | WebsocketMessage::Pong => {
              self.unhandled_messages.push_back(message);
              continue;
            }
          };
          if bytes.len() > buf.len() {
            self.cursor = Cursor::new(bytes);
            continue;
          }
          unwrap_some(buf.get_mut(..bytes.len())).copy_from_slice(&bytes);
          Ok(bytes.len())
        }
        Ok(None) => Ok(0),
        Err(err) => {
          return Err(err.into());
        }
      };
    }
  }
}

impl Write for WebsocketSender {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    self.write_frame(Opcode::Binary, buf)?;
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

impl Drop for WebSocketGuard {
  fn drop(&mut self) {
    trace_log!("WebsocketReceiver::drop");
    if self.closed.load(SeqCst) {
      trace_log!("WebsocketReceiver::drop already closed");
      return;
    }

    trace_log!("WebsocketReceiver::drop closing...");
    if let Err(err) = self.close(None) {
      warn_log!("WebsocketSender::drop error: {}", err);
    }
    trace_log!("WebsocketReceiver::drop closed.");
  }
}
