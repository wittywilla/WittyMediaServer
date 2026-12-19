// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Getting a certificate from Let's Encrypt with `instant-acme`, in every build. The domain is
//! proved over the HTTPS port itself (TLS-ALPN-01, RFC 8737), so no other port needs opening.
//! The account is made once and kept in the certificates folder.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use instant_acme::{
    Account, AccountCredentials, BodyWrapper, BytesResponse, ChallengeType, HttpClient, Identifier,
    LetsEncrypt as Directory, NewAccount, NewOrder, OrderStatus, RetryPolicy,
};
use rcgen::{CertificateParams, CustomExtension, KeyPair};

use crate::https::{BoxFuture, IssueRequest, Issued, Issuer};

/// The most an ACME server's answer may hold. Real answers are a few kilobytes; a certificate chain is under 10 KiB.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;

/// Lets `instant-acme` talk through the program's one outgoing client, [`wms_net::Client`]. No redirects are
/// followed: the ACME protocol never needs one.
pub struct NetHttp {
    client: wms_net::Client,
}

impl NetHttp {
    /// An adapter over `client`.
    pub fn new(client: wms_net::Client) -> NetHttp {
        NetHttp { client }
    }

    /// An adapter over a fresh client that trusts the computer's certificates and follows the proxy settings.
    pub fn system() -> Result<NetHttp, wms_net::Error> {
        let mut options = wms_net::Options::new(concat!("WittyMediaServer/", env!("CARGO_PKG_VERSION")));
        options.connect_timeout = Duration::from_secs(20);
        options.read_timeout = Duration::from_secs(30);
        Ok(NetHttp::new(wms_net::Client::new(options)?))
    }
}

impl HttpClient for NetHttp {
    fn request(
        &self,
        req: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let client = self.client.clone();
        Box::pin(async move {
            let (parts, body) = req.into_parts();
            // The body is already in memory; collecting it cannot fail.
            let body = body.collect().await.map_err(|e| instant_acme::Error::Other(Box::new(e)))?.to_bytes();
            let uri = parts.uri.clone();
            let mut request = wms_net::Request::new(parts.method, uri).body(body.to_vec());
            for (name, value) in &parts.headers {
                if let Ok(value) = value.to_str() {
                    request = request.header(name.as_str(), value);
                }
            }
            let response = client.send(request).await.map_err(|e| instant_acme::Error::Other(Box::new(e)))?;
            let (status, headers) = (response.status(), response.headers().clone());
            let bytes = response.read_all(MAX_ANSWER).await.map_err(|e| instant_acme::Error::Other(Box::new(e)))?;
            let mut out = http::Response::new(Full::new(Bytes::from(bytes)));
            *out.status_mut() = status;
            *out.headers_mut() = headers;
            Ok(BytesResponse::from(out))
        })
    }
}

/// Let's Encrypt, or another ACME server at `directory`.
pub struct LetsEncrypt {
    directory: String,
    http: Option<wms_net::Client>,
}

impl LetsEncrypt {
    /// The real service.
    pub fn production() -> LetsEncrypt {
        LetsEncrypt { directory: Directory::Production.url().to_owned(), http: None }
    }

    /// The practice service, which issues certificates nobody trusts and has gentler limits.
    pub fn staging() -> LetsEncrypt {
        LetsEncrypt { directory: Directory::Staging.url().to_owned(), http: None }
    }

    /// Any ACME server.
    pub fn at(directory: &str) -> LetsEncrypt {
        LetsEncrypt { directory: directory.to_string(), http: None }
    }

    /// Talks through `client` instead of a new one that trusts the computer's certificates (for tests).
    #[must_use]
    pub fn with_client(mut self, client: wms_net::Client) -> LetsEncrypt {
        self.http = Some(client);
        self
    }

    async fn account(&self, req: &IssueRequest<'_>) -> Result<Account, String> {
        let file = req.cache_dir.join("account.json");
        let http = match &self.http {
            Some(client) => NetHttp::new(client.clone()),
            None => NetHttp::system().map_err(|e| format!("can't start a Let's Encrypt account: {e}"))?,
        };
        let http = Arc::new(http);
        let builder = || Account::builder_with_http(Box::new(Shared(http.clone())));
        if let Ok(raw) = std::fs::read(&file)
            && let Ok(creds) = serde_json::from_slice::<AccountCredentials>(&raw)
            && let Ok(a) = builder().from_credentials(creds).await
        {
            return Ok(a);
        }
        let contact = (!req.email.is_empty()).then(|| format!("mailto:{}", req.email));
        let contacts: Vec<&str> = contact.iter().map(String::as_str).collect();
        let (account, creds) = builder()
            .create(
                &NewAccount { contact: &contacts, terms_of_service_agreed: true, only_return_existing: false },
                self.directory.clone(),
                None,
            )
            .await
            .map_err(|e| format!("Let's Encrypt wouldn't make an account: {e}"))?;
        if let Ok(json) = serde_json::to_vec(&creds) {
            // The account key is a secret: private to the server's own account where the system allows.
            let _ = write_private(&file, &json);
        }
        Ok(account)
    }
}

/// One adapter shared by the two builders `account` may need.
struct Shared(Arc<NetHttp>);

impl HttpClient for Shared {
    fn request(
        &self,
        req: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        self.0.request(req)
    }
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    let mut f = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?
    };
    #[cfg(not(unix))]
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)
}

/// The certificate a validation connection is answered with: for `domain`, carrying the digest.
fn challenge_cert(domain: &str, digest: &[u8]) -> Result<rustls::sign::CertifiedKey, String> {
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let mut params = CertificateParams::new(vec![domain.to_string()]).map_err(|e| e.to_string())?;
    params.custom_extensions.push(CustomExtension::new_acme_identifier(digest));
    let cert = params.self_signed(&key).map_err(|e| e.to_string())?;
    // Made here with its own key, so the usual check that key and certificate belong together is not needed, and
    // can't be done: it reads the certificate as a web certificate, which refuses the critical extension the proof
    // must carry (RFC 8737). Found by the test against Pebble.
    let der = rustls::pki_types::PrivateKeyDer::from(rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()));
    let signer = rustls::crypto::ring::sign::any_supported_type(&der).map_err(|e| e.to_string())?;
    Ok(rustls::sign::CertifiedKey::new(vec![cert.der().clone()], signer))
}

impl Issuer for LetsEncrypt {
    fn issue<'a>(&'a self, req: IssueRequest<'a>) -> BoxFuture<'a, Result<Issued, String>> {
        Box::pin(async move {
            let account = self.account(&req).await?;
            let ids = [Identifier::Dns(req.domain.to_string())];
            let mut order = account
                .new_order(&NewOrder::new(&ids))
                .await
                .map_err(|e| format!("Let's Encrypt wouldn't take the order: {e}"))?;
            {
                let mut authzs = order.authorizations();
                while let Some(authz) = authzs.next().await {
                    let mut authz = authz.map_err(|e| e.to_string())?;
                    if !matches!(authz.status, instant_acme::AuthorizationStatus::Pending) {
                        continue;
                    }
                    let mut challenge = authz
                        .challenge(ChallengeType::TlsAlpn01)
                        .ok_or("Let's Encrypt offered no way to prove the domain over HTTPS")?;
                    let digest = challenge.key_authorization().digest();
                    req.challenges.set(req.domain, Arc::new(challenge_cert(req.domain, digest.as_ref())?));
                    challenge.set_ready().await.map_err(|e| e.to_string())?;
                }
            }
            let status = order.poll_ready(&RetryPolicy::default()).await;
            req.challenges.clear(req.domain);
            let status = status.map_err(|e| format!("Let's Encrypt couldn't check the domain: {e}"))?;
            if status != OrderStatus::Ready {
                return Err(format!(
                    "Let's Encrypt could not confirm {} reaches this server on the HTTPS port (order {status:?}). Check the domain's address and that the outside port forwards here.",
                    req.domain
                ));
            }
            let key_pem = order.finalize().await.map_err(|e| e.to_string())?;
            let chain_pem = order.poll_certificate(&RetryPolicy::default()).await.map_err(|e| e.to_string())?;
            Ok(Issued { chain_pem, key_pem })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use hyper::{body::Incoming, service::service_fn};
    use hyper_util::rt::TokioIo;

    use super::*;

    async fn serve(req: http::Request<Incoming>) -> Result<http::Response<Full<Bytes>>, Infallible> {
        let method = req.method().to_string();
        let agent = req.headers().get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let ctype = req.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
        let text =
            format!("{method} {ctype} {} {}", String::from_utf8_lossy(&body), agent.starts_with("WittyMediaServer/"));
        let mut res = http::Response::new(Full::new(Bytes::from(text)));
        *res.status_mut() = http::StatusCode::CREATED;
        res.headers_mut().insert("replay-nonce", http::HeaderValue::from_static("abc123"));
        Ok(res)
    }

    #[tokio::test]
    async fn adapter_sends_a_request_and_returns_status_headers_and_body() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service_fn(serve))
                .await;
        });
        let mut options = wms_net::Options::new("WittyMediaServer/test");
        options.proxy = wms_net::ProxyMode::Off;
        let http = NetHttp::new(wms_net::Client::new(options).unwrap());
        let body = BodyWrapper::from(b"{\"hello\":1}".to_vec());
        let req = http::Request::post(format!("http://{addr}/acme/new-order"))
            .header("content-type", "application/jose+json")
            .body(body)
            .unwrap();
        let res = http.request(req).await.unwrap();
        assert_eq!(res.parts.status, http::StatusCode::CREATED);
        assert_eq!(res.parts.headers.get("replay-nonce").unwrap(), "abc123");
        let mut inner = res.body;
        let bytes = inner.into_bytes().await.unwrap();
        assert_eq!(bytes.as_ref(), b"POST application/jose+json {\"hello\":1} true");
    }
}
