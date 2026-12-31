use crate::stream::{ConnectionStream, ConnectionStreamRead, ConnectionStreamWrite};
use crate::util::unwrap_poison;
use rustls::split::{ReceiveTraffic, ReceiveTrafficState, SendTraffic};
use rustls::{Connection, ServerSide, Tcp, VecInput};
use std::fmt;
use std::fmt::{Debug, Formatter};
use std::io;
use std::io::{ErrorKind, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use unowned_buf::{UnownedReadBuffer, UnownedWriteBuffer};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// All connections that can be used to tunnel tls using Tii's default RustTls wrapper need to provide these functions.
/// This trait is implemented by default for TcpStream and UnixStream.
pub trait TlsCapableStream: Debug + Sync + Send {
  /// io::Read &T
  fn read(&self, buf: &mut [u8]) -> io::Result<usize>;

  /// io::Write &T
  fn write(&self, buf: &[u8]) -> io::Result<usize>;

  /// io::Write &T
  fn flush(&self) -> io::Result<()>;

  /// Sets the timeout for read. None means that read blocks until data is available.
  fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()>;

  /// Returns the timeout for read.
  fn read_timeout(&self) -> io::Result<Option<Duration>>;

  /// Sets the timeout for write. None means that write blocks until data can be written.
  fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()>;

  /// Returns the timeout for write.
  fn write_timeout(&self) -> io::Result<Option<Duration>>;

  /// This fn must cancel all concurrent read operations and prevent any new read+write operations from blocking.
  /// All ongoing and future operations are expected to return Err immediately after this fn was called.
  fn shutdown(&self);

  /// The address of the remote this stream.
  fn peer_addr(&self) -> io::Result<String>;

  /// The address we are listening to for receiving connections.
  fn local_addr(&self) -> io::Result<String>;
}

mod tcp {
  use crate::tls_stream::TlsCapableStream;
  use std::io;
  use std::net::{Shutdown, TcpStream};
  use std::time::Duration;

  impl TlsCapableStream for TcpStream {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
      io::Read::read(&mut &*self, buf)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
      io::Write::write(&mut &*self, buf)
    }

    fn flush(&self) -> io::Result<()> {
      io::Write::flush(&mut &*self)
    }

    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
      TcpStream::set_read_timeout(self, dur)
    }

    fn read_timeout(&self) -> io::Result<Option<Duration>> {
      TcpStream::read_timeout(self)
    }

    fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
      TcpStream::set_write_timeout(self, dur)
    }

    fn write_timeout(&self) -> io::Result<Option<Duration>> {
      TcpStream::write_timeout(self)
    }

    fn shutdown(&self) {
      _ = TcpStream::shutdown(self, Shutdown::Both);
    }

    fn peer_addr(&self) -> io::Result<String> {
      Ok(format!("{}", TcpStream::peer_addr(self)?))
    }

    fn local_addr(&self) -> io::Result<String> {
      Ok(format!("{}", TcpStream::local_addr(self)?))
    }
  }
}

#[cfg(unix)]
mod unix {
  use crate::tls_stream::TlsCapableStream;
  use std::io;
  use std::net::Shutdown;
  use std::os::unix::net::UnixStream;
  use std::time::Duration;

  impl TlsCapableStream for UnixStream {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
      io::Read::read(&mut &*self, buf)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
      io::Write::write(&mut &*self, buf)
    }

    fn flush(&self) -> io::Result<()> {
      io::Write::flush(&mut &*self)
    }

    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
      UnixStream::set_read_timeout(self, dur)
    }

    fn read_timeout(&self) -> io::Result<Option<Duration>> {
      UnixStream::read_timeout(self)
    }

    fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
      UnixStream::set_write_timeout(self, dur)
    }

    fn write_timeout(&self) -> io::Result<Option<Duration>> {
      UnixStream::write_timeout(self)
    }

    fn shutdown(&self) {
      _ = UnixStream::shutdown(self, Shutdown::Both);
    }

    fn peer_addr(&self) -> io::Result<String> {
      Ok("unix".to_string())
    }

    fn local_addr(&self) -> io::Result<String> {
      self
        .local_addr()
        .map(|a| a.as_pathname().map(|a| a.to_string_lossy().to_string()).unwrap_or_default())
    }
  }
}

impl Read for &(dyn TlsCapableStream + '_) {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    TlsCapableStream::read(*self, buf)
  }
}

/// Wrapper struct that wraps a TLS Engine from RustTLS together with a read and write buffers.
#[derive(Debug, Clone)]
pub struct TlsStream(Arc<TlsStreamInner>);
impl TlsStream {
  /// Create a new TlsStream using the given stream.
  /// The TLS handshake is done by the first read or write.
  pub fn create<S: TlsCapableStream + 'static>(
    stream: S,
    tls: Connection<ServerSide, Tcp>,
  ) -> io::Result<Box<dyn ConnectionStream>> {
    Self::create_with_initial_data(stream, &[], tls)
  }

  /// Create a new TlsStream using the given stream.
  /// The TLS handshake is done by the first read or write.
  ///
  /// The initial_data parameter contains data already read from the stream.
  /// This should be the TLS client hello message or the start of it.
  pub fn create_with_initial_data<S: TlsCapableStream + 'static>(
    stream: S,
    mut initial_data: &[u8],
    tls: Connection<ServerSide, Tcp>,
  ) -> io::Result<Box<dyn ConnectionStream>> {
    let peer = stream.peer_addr()?;
    let local = stream.local_addr()?;
    let stream = Arc::new(stream) as Arc<dyn TlsCapableStream>;

    let mut input = VecInput::default();
    while !initial_data.is_empty() {
      input.read(&mut initial_data)?;
    }

    Ok(Box::new(Self(Arc::new(TlsStreamInner {
      handshake: Mutex::new(Some(Box::new(tls))),
      read: Mutex::new((
        UnownedReadBuffer::new(),
        TlsReader {
          stream: stream.clone(),
          traffic: None,
          closed: false,
          input,
          plain: Vec::new(),
        },
      )),
      write: Mutex::new((
        UnownedWriteBuffer::new(),
        TlsWriter { stream: stream.clone(), traffic: None, tls: Vec::new(), sent: 0 },
      )),
      stream,
      peer,
      local,
    }))) as Box<dyn ConnectionStream>)
  }
}

struct TlsReader {
  stream: Arc<dyn TlsCapableStream>,
  traffic: Option<ReceiveTraffic<ServerSide>>,
  closed: bool,
  input: VecInput,
  plain: Vec<u8>,
}

impl Read for TlsReader {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() {
      return Ok(0);
    }

    loop {
      if !self.plain.is_empty() {
        let count = self.plain.as_slice().read(buf)?;
        self.plain.drain(..count);
        return Ok(count);
      }

      if self.closed {
        return Ok(0);
      }

      let traffic = self.traffic.take().ok_or(ErrorKind::BrokenPipe)?;
      let next = match traffic.read(&mut self.input) {
        Ok(ReceiveTrafficState::ReadMore(traffic)) => {
          self.traffic = Some(traffic);
          if self.input.read(&mut &*self.stream)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
          }
          continue;
        }
        Ok(ReceiveTrafficState::Available(mut data)) => {
          self.plain.extend_from_slice(data.data());
          data.into_next()
        }
        Ok(ReceiveTrafficState::FlushSender(flush)) => flush.into_next(),
        Ok(ReceiveTrafficState::CloseNotify) => ReceiveTrafficState::CloseNotify,
        Err(err) => return Err(io::Error::new(ErrorKind::InvalidData, err)),
      };

      let next = match next {
        ReceiveTrafficState::FlushSender(flush) => flush.into_next(),
        next => next,
      };

      match next {
        ReceiveTrafficState::ReadMore(traffic) => self.traffic = Some(traffic),
        ReceiveTrafficState::CloseNotify => self.closed = true,
        _ => (),
      }
    }
  }
}

struct TlsWriter {
  stream: Arc<dyn TlsCapableStream>,
  traffic: Option<SendTraffic>,
  tls: Vec<u8>,
  sent: usize,
}

impl TlsWriter {
  fn send_tls(&mut self) -> io::Result<()> {
    while let Some(pending) = self.tls.get(self.sent..).filter(|pending| !pending.is_empty()) {
      match self.stream.write(pending) {
        Ok(0) => return Err(ErrorKind::WriteZero.into()),
        Ok(count) => self.sent += count,
        Err(err) if err.kind() == ErrorKind::Interrupted => (),
        Err(err) => return Err(err),
      }
    }

    self.tls.clear();
    self.sent = 0;
    Ok(())
  }
}

impl Write for TlsWriter {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    self.send_tls()?;

    let traffic = self.traffic.as_mut().ok_or(ErrorKind::BrokenPipe)?;
    traffic
      .write(buf.into(), &mut self.tls)
      .map_err(|err| io::Error::new(ErrorKind::InvalidData, err))?;
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    self.send_tls()?;
    self.stream.flush()
  }
}

struct TlsStreamInner {
  handshake: Mutex<Option<Box<Connection<ServerSide, Tcp>>>>,
  stream: Arc<dyn TlsCapableStream>,
  read: Mutex<(UnownedReadBuffer<0x4000>, TlsReader)>,
  write: Mutex<(UnownedWriteBuffer<0x4000>, TlsWriter)>,
  peer: String,
  local: String,
}

impl TlsStreamInner {
  fn reader(&self) -> io::Result<MutexGuard<'_, (UnownedReadBuffer<0x4000>, TlsReader)>> {
    self.complete_handshake()?;
    unwrap_poison(self.read.lock())
  }

  fn writer(&self) -> io::Result<MutexGuard<'_, (UnownedWriteBuffer<0x4000>, TlsWriter)>> {
    self.complete_handshake()?;
    unwrap_poison(self.write.lock())
  }

  fn complete_handshake(&self) -> io::Result<()> {
    let mut handshake = unwrap_poison(self.handshake.lock())?;
    let Some(connection) = handshake.as_mut() else {
      return Ok(());
    };

    let (_, reader) = &mut *unwrap_poison(self.read.lock())?;
    let (_, writer) = &mut *unwrap_poison(self.write.lock())?;
    loop {
      let result =
        connection.read_tls(&mut reader.input, &mut writer.tls).handle_all(&mut reader.plain);
      if let Err(err) = result {
        *handshake = None;
        _ = writer.send_tls();
        return Err(io::Error::new(ErrorKind::InvalidData, err));
      }

      writer.send_tls()?;
      if !connection.is_handshaking() {
        break;
      }

      if reader.input.read(&mut &*self.stream)? == 0 {
        return Err(ErrorKind::UnexpectedEof.into());
      }
    }

    if let Some(connection) = handshake.take() {
      let split = connection.split().map_err(|err| io::Error::new(ErrorKind::InvalidData, err))?;
      reader.traffic = Some(split.receive);
      writer.traffic = Some(split.send);
    }

    Ok(())
  }
}

impl Debug for TlsStreamInner {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.debug_struct("TlsStreamInner")
      .field("stream", &self.stream)
      .field("peer", &self.peer)
      .field("local", &self.local)
      .finish_non_exhaustive()
  }
}

impl Drop for TlsStreamInner {
  fn drop(&mut self) {
    if let Ok((_, writer)) = self.write.get_mut() {
      if let Some(traffic) = writer.traffic.take() {
        _ = traffic.close(&mut writer.tls);
      }

      if self.stream.set_write_timeout(Some(CLOSE_TIMEOUT)).is_ok() {
        _ = writer.send_tls();
      }
    }

    self.stream.shutdown()
  }
}

impl ConnectionStreamRead for TlsStream {
  fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
    let mut guard = self.0.reader()?;
    let (buffer, reader) = &mut *guard;
    buffer.read(reader, buf)
  }

  fn ensure_readable(&self) -> io::Result<bool> {
    let mut guard = self.0.reader()?;
    let (buffer, reader) = &mut *guard;
    buffer.ensure_readable(reader)
  }

  fn available(&self) -> usize {
    unwrap_poison(self.0.read.lock()).map(|g| g.0.available()).unwrap_or_default()
  }

  fn read_until(&self, end: u8, limit: usize, buf: &mut Vec<u8>) -> io::Result<usize> {
    let mut guard = self.0.reader()?;
    let (buffer, reader) = &mut *guard;
    buffer.read_until_limit(reader, end, limit, buf)
  }

  fn read_exact(&self, buf: &mut [u8]) -> io::Result<()> {
    let mut guard = self.0.reader()?;
    let (buffer, reader) = &mut *guard;
    buffer.read_exact(reader, buf)
  }

  fn new_ref_read(&self) -> Box<dyn Read + Send + Sync> {
    Box::new(self.clone()) as Box<dyn Read + Send + Sync>
  }

  fn as_stream_read(&self) -> &dyn ConnectionStreamRead {
    self
  }

  fn new_ref_stream_read(&self) -> Box<dyn ConnectionStreamRead> {
    Box::new(self.clone()) as Box<dyn ConnectionStreamRead>
  }

  fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
    self.0.stream.set_read_timeout(dur)
  }

  fn get_read_timeout(&self) -> io::Result<Option<Duration>> {
    self.0.stream.read_timeout()
  }
}

impl Read for TlsStream {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    ConnectionStreamRead::read(self, buf)
  }
}

impl ConnectionStreamWrite for TlsStream {
  fn write(&self, buf: &[u8]) -> io::Result<usize> {
    let mut guard = self.0.writer()?;
    let (buffer, writer) = &mut *guard;
    buffer.write(writer, buf)
  }

  fn write_all(&self, buf: &[u8]) -> io::Result<()> {
    let mut guard = self.0.writer()?;
    let (buffer, writer) = &mut *guard;
    buffer.write_all(writer, buf)
  }

  fn flush(&self) -> io::Result<()> {
    let mut guard = self.0.writer()?;
    let (buffer, writer) = &mut *guard;
    buffer.flush(writer)
  }

  fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
    self.0.stream.set_write_timeout(dur)
  }

  fn get_write_timeout(&self) -> io::Result<Option<Duration>> {
    self.0.stream.write_timeout()
  }

  fn new_ref_write(&self) -> Box<dyn Write + Send + Sync> {
    Box::new(self.clone()) as Box<dyn Write + Send + Sync>
  }

  fn new_ref_stream_write(&self) -> Box<dyn ConnectionStreamWrite> {
    Box::new(self.clone()) as Box<dyn ConnectionStreamWrite>
  }

  fn as_stream_write(&self) -> &dyn ConnectionStreamWrite {
    self
  }
}

impl Write for TlsStream {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    ConnectionStreamWrite::write(self, buf)
  }

  fn flush(&mut self) -> io::Result<()> {
    ConnectionStreamWrite::flush(self)
  }
}

impl ConnectionStream for TlsStream {
  fn new_ref(&self) -> Box<dyn ConnectionStream> {
    Box::new(self.clone()) as Box<dyn ConnectionStream>
  }

  fn peer_addr(&self) -> io::Result<String> {
    Ok(self.0.peer.clone())
  }

  fn local_addr(&self) -> io::Result<String> {
    Ok(self.0.local.clone())
  }
}
