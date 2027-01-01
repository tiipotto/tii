//! Tii WebSocket is a crate which extends Tii Core with WebSocket support by hooking into the latter's `WebsocketHandler` trait. It handles the WebSocket handshake and framing protocol and provides a simple and flexible API for sending and receiving messages. Using Tii's generic `Stream` type, it supports drop-in TLS. It also has no dependencies in accordance with Tii's goals of being dependency-free.
//!
//! It provides both synchronous and asynchronous WebSocket functionality.

#![warn(missing_docs)]

mod message;
pub use message::*;
mod ws_stream;
pub use ws_stream::*;

#[cfg(feature = "websocket_client")]
mod client;
#[cfg(feature = "websocket_client")]
pub use client::*;

mod frame;

/// Close frame status codes defined by [RFC 6455 §7.4.1](https://www.rfc-editor.org/rfc/rfc6455.html#section-7.4.1), excluding reserved values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum WebsocketCloseCode {
  /// 1000
  NormalClosure,
  /// 1001
  GoingAway,
  /// 1002
  ProtocolError,
  /// 1003
  UnsupportedData,
  /// 1007
  InvalidPayloadData,
  /// 1008
  PolicyViolation,
  /// 1009
  MessageTooBig,
  /// 1010 (client only)
  MandatoryExtension,
  /// 1011
  InternalError,
}

impl WebsocketCloseCode {
  /// Returns the numeric Close status code.
  pub const fn code(self) -> u16 {
    match self {
      Self::NormalClosure => 1000,
      Self::GoingAway => 1001,
      Self::ProtocolError => 1002,
      Self::UnsupportedData => 1003,
      Self::InvalidPayloadData => 1007,
      Self::PolicyViolation => 1008,
      Self::MessageTooBig => 1009,
      Self::MandatoryExtension => 1010,
      Self::InternalError => 1011,
    }
  }
}
