// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::Arc;

use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};
use rustls_platform_verifier::Verifier;

use crate::error::Error;

pub use rustls::pki_types::ServerName;
pub use tokio_rustls::{TlsConnector, client::TlsStream};

/// Makes a connector for the program's secure connections, for the HTTP client and for anything else that speaks TLS
/// itself (mail, for one). The ring crypto, TLS 1.2 or newer, and the system's certificate store deciding who is
/// trusted, unless `extra_roots` (DER encoded) names roots of its own, which then are the only ones: meant for tests
/// against a local server, never for real use.
pub fn connector(extra_roots: &[Vec<u8>]) -> Result<TlsConnector, Error> {
    Ok(TlsConnector::from(config(extra_roots)?))
}

/// The name a certificate must be for: a host name, or an address with or without its square brackets.
pub fn server_name(host: &str) -> Result<ServerName<'static>, Error> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    ServerName::try_from(bare.to_owned()).map_err(|_| Error::BadAddress(host.to_owned()))
}

/// The TLS setup: the ring crypto and HTTP/1.1 only. The system's certificate store decides who is trusted, unless
/// the caller named its own roots (tests against a local server), which then are the only ones.
fn config(extra_roots: &[Vec<u8>]) -> Result<Arc<ClientConfig>, Error> {
    // The ring provider has no post-quantum key exchange yet; the servers this talks to do not need one.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = |e: rustls::Error| Error::Tls(e.to_string());
    let builder =
        ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(tls)?;
    let config = if extra_roots.is_empty() {
        match Verifier::new(provider) {
            Ok(verifier) => {
                builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth()
            }
            // A small Linux may come with no certificates at all.
            Err(error) if cfg!(not(any(windows, target_vendor = "apple"))) => {
                tracing::info!(%error, "this system has no root certificates: the server's own are used");
                builder.with_root_certificates(built_in()).with_no_client_auth()
            }
            Err(error) => return Err(tls(error)),
        }
    } else {
        let mut roots = RootCertStore::empty();
        for der in extra_roots {
            roots.add(CertificateDer::from(der.clone())).map_err(tls)?;
        }
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    Ok(Arc::new(config))
}

/// The public web's roots that come with the program, for a system that has none.
fn built_in() -> RootCertStore {
    webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use rcgen::{CertificateParams, DnType, IsCa, KeyPair};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    use super::*;

    /// A root and a server certificate for 127.0.0.1 that it signed.
    fn pair() -> (CertificateDer<'static>, CertificateDer<'static>, PrivateKeyDer<'static>) {
        let mut ca_params = CertificateParams::new(Vec::new()).expect("params");
        ca_params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params.distinguished_name.push(DnType::CommonName, "test root");
        let ca_key = KeyPair::generate().expect("key");
        let ca = ca_params.self_signed(&ca_key).expect("root");
        let leaf_key = KeyPair::generate().expect("key");
        let leaf = CertificateParams::new(vec!["127.0.0.1".to_owned()])
            .expect("params")
            .signed_by(&leaf_key, &rcgen::Issuer::new(ca_params, ca_key))
            .expect("leaf");
        (ca.der().clone(), leaf.der().clone(), PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())))
    }

    async fn serve(leaf: CertificateDer<'static>, key: PrivateKeyDer<'static>) -> u16 {
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf], key)
            .expect("config");
        let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acceptor.accept(tcp).await {
                        let _ = tls.write_all(b"hello").await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });
        port
    }

    async fn read_from(port: u16, roots: &[Vec<u8>]) -> std::io::Result<String> {
        let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
        let name = server_name("127.0.0.1").expect("name");
        let mut tls = connector(roots).expect("connector").connect(name, tcp).await?;
        let mut text = String::new();
        tls.read_to_string(&mut text).await?;
        Ok(text)
    }

    #[tokio::test]
    async fn trusts_the_given_roots_and_nothing_else() {
        let (root, leaf, key) = pair();
        let port = serve(leaf, key).await;
        assert_eq!(read_from(port, &[root.to_vec()]).await.expect("trusted"), "hello");
        // Another authority's root does not vouch for this server.
        let (other, _, _) = pair();
        assert!(read_from(port, &[other.to_vec()]).await.is_err(), "an unknown root was trusted");
    }

    /// On a system with no certificates the program's own take over, and those vouch for no stranger either.
    #[test]
    fn the_programs_own_roots_are_there() {
        assert!(super::built_in().len() > 50);
    }

    #[test]
    fn names_hosts_and_bracketed_addresses() {
        assert!(server_name("example.test").is_ok());
        assert!(server_name("[::1]").is_ok());
        assert!(server_name("not a name").is_err());
    }
}
