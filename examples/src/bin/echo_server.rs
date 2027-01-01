use std::error::Error;
use std::thread::spawn;
use std::time::Duration;

use tii::extras::{Connector, TcpConnector, WSBAppBuilder};
use tii::{HttpMethod, MimeType, RequestContext, Response, ServerBuilder, TiiResult};

fn main() -> Result<(), Box<dyn Error>> {
  trivial_log::init_std(log::LevelFilter::Debug).unwrap();

  let websocket_linker =
    WSBAppBuilder::default().with_message_handler(|handle, message| handle.send(message));

  let tii_server = ServerBuilder::builder_arc(|builder| {
    builder
      .router(|router| {
        router
          .ws_route_any("/ws", websocket_linker.endpoint())?
          .route_any("/", |ctx: &RequestContext| -> TiiResult<Response> {
            if ctx.get_method() != HttpMethod::Post {
              return Ok(Response::ok("OK", MimeType::TextPlain));
            }
            let body = ctx.request_body().map(|body| body.read_to_vec(1024 * 1024)).transpose()?;
            Ok(Response::ok(body.unwrap_or_default(), MimeType::TextPlain))
          })?
          .route_any("/echo", |ctx: &RequestContext| {
            let headers: String = ctx
              .iter_headers()
              .map(|header| format!("{}: {}\n", header.name, header.value))
              .collect();
            Response::ok(headers, MimeType::TextPlain)
          })?
          .route_any("/cookie", |ctx: &RequestContext| {
            let cookies: String = ctx
              .get_cookies()
              .iter()
              .map(|cookie| format!("{}={}\n", cookie.name, cookie.value))
              .collect();
            Response::ok(cookies, MimeType::TextPlain)
          })
      })?
      .with_connection_timeout(Some(Duration::from_secs(8)))
  })
  .unwrap();

  let _websocket_thread = spawn(|| {
    websocket_linker.finalize().run().unwrap();
  });

  let app = TcpConnector::start_unpooled("127.0.0.1:8080", tii_server).unwrap();

  // we never exit, autobahn takes a long time
  app.join(None);
  trivial_log::free();
  Ok(())
}
