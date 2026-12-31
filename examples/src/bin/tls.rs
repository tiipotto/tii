use log::info;
use rustls::ServerConfig;
use rustls::crypto::Identity;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use tii::MimeType;
use tii::RequestContext;
use tii::Response;
use tii::ServerBuilder;
use tii::TiiResult;
use tii::extras;
use tii::extras::{Connector, ConnectorMeta};

fn load_certs() -> Vec<CertificateDer<'static>> {
  //Use a real cert!
  CertificateDer::pem_slice_iter(include_bytes!("ssl/cert.pem")).map(|e| e.unwrap()).collect()
}

fn load_private_key() -> PrivateKeyDer<'static> {
  //Use a real key!
  PrivateKeyDer::from_pem_slice(include_bytes!("ssl/key.pem"))
    .expect("Cannot read private key file")
}

fn create_rust_tls_server_config() -> Arc<ServerConfig> {
  let identity = Identity::from_cert_chain(load_certs()).expect("Error");
  let key = load_private_key();

  // Use a different tls provider if you so desire at your convenience.
  // This one needs a C compiler. Other providers may have different requirements.
  let config = ServerConfig::builder(Arc::new(rustls_aws_lc_rs::DEFAULT_PROVIDER))
    .with_no_client_auth()
    .with_single_cert(Arc::new(identity), key)
    .expect("Error");
  Arc::new(config)
}

fn main() -> TiiResult<()> {
  trivial_log::init_std(log::LevelFilter::Debug).unwrap();

  let app =
    ServerBuilder::builder_arc(|builder| builder.router(|r| r.route_any("/tls", tls_route)))?;
  let config = create_rust_tls_server_config();

  //Non Tls connectors

  //curl -v http://localhost:8080/tls
  let _tcp = extras::TcpConnector::start_unpooled("0.0.0.0:8080", app.clone())?;

  //curl -v --unix-socket /tmp/tii.sock http://localhost:8080/tls
  #[cfg(unix)]
  let _unix = extras::UnixConnector::start_unpooled("/tmp/tii.sock", app.clone())?;

  // TLS connectors

  //curl -k -v --unix-socket /tmp/tiitls.sock https://localhost:8443/tls
  //
  //Unless you change the last boolean parameter to false:
  //curl -k -v --unix-socket /tmp/tiitls.sock http://localhost:8443/tls
  #[cfg(unix)]
  let _unix_tls = extras::TlsUnixConnector::start_unpooled(
    "/tmp/tiitls.sock",
    config.clone(),
    app.clone(),
    true,
  )?;

  //curl -k -v https://localhost:8443/tls
  //
  //Unless you change the last boolean parameter to false:
  //curl -k -v http://localhost:8443/tls
  extras::TlsTcpConnector::start_unpooled("0.0.0.0:8443", config, app, true)?.join(None);

  Ok(())
}

fn tls_route(ctx: &RequestContext) -> Response {
  info!("/tls route called");

  match ctx.get_stream_meta::<ConnectorMeta>() {
    Some(meta) => match meta {
      ConnectorMeta::TlsTcp => Response::ok("Tls Connection via Tcp socket", MimeType::TextPlain),
      #[cfg(unix)]
      ConnectorMeta::TlsUnix => Response::ok("Tls Connection via Unix socket", MimeType::TextPlain),
      ConnectorMeta::Tcp => {
        Response::forbidden("Plain text Connection via Tcp socket", MimeType::TextPlain)
      }

      #[cfg(unix)]
      ConnectorMeta::Unix => {
        Response::forbidden("Plain text Connection via Unix socket", MimeType::TextPlain)
      }

      _ => Response::forbidden(format!("Connection type {meta} is not known"), MimeType::TextPlain),
    },
    None => Response::forbidden("Connection type not known", MimeType::TextPlain),
  }
}
