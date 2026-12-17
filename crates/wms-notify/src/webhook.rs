// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The webhook channel: one signed POST, no redirects followed, 15 seconds at most.

use std::time::Duration;

use bytes::Bytes;
use hmac::{Hmac, KeyInit, Mac};
use http::{Request, Uri, header};
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use sha2::Sha256;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};
use tokio_rustls::TlsConnector;

use crate::{Error, address::no_crlf, tls};

/// The header that carries the signature.
pub(crate) const SIGNATURE_HEADER: &str = "X-WittyMediaServer-Signature";
/// How long a delivery may take, all told.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(15);
/// How much of an answer is read before the rest is ignored.
const MAX_ANSWER: usize = 64 << 10;

/// Says what's wrong with a webhook's address, if anything.
pub(crate) fn check_url(raw: &str) -> Result<Uri, Error> {
    if raw.len() > 500 || !no_crlf(raw) {
        return Err(Error::bad("the webhook's address is too long"));
    }
    let must = || Error::bad("the webhook's address must start with https:// or http://");
    let uri: Uri = raw.parse().map_err(|_| must())?;
    if !matches!(uri.scheme_str(), Some("https" | "http")) || uri.host().is_none_or(str::is_empty) {
        return Err(must());
    }
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        // It would sit in the settings and the log in plain sight. The secret signs instead.
        return Err(Error::bad("put no name or password in the webhook's address; use the secret instead"));
    }
    Ok(uri)
}

/// `sha256=` and the hex of the body's HMAC-SHA256 under `secret`.
pub(crate) fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(body);
    format!("sha256={}", data_encoding::HEXLOWER.encode(&mac.finalize().into_bytes()))
}

/// Posts `body` to `url`, signed if there's a secret. A redirect is an answer like any other, and a failure.
pub(crate) async fn post(url: &str, secret: &str, body: Vec<u8>, tls: &TlsConnector) -> Result<(), Error> {
    let uri = check_url(url)?;
    match tokio::time::timeout(TIMEOUT, post_inner(&uri, secret, body, tls)).await {
        Ok(result) => result,
        Err(_) => Err(Error::Delivery("the webhook took too long to answer".into())),
    }
}

async fn post_inner(uri: &Uri, secret: &str, body: Vec<u8>, tls: &TlsConnector) -> Result<(), Error> {
    // The errors below never carry the address, which may hold a token in its path.
    let https = uri.scheme_str() == Some("https");
    let host = uri.host().unwrap_or_default();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
    let tcp = TcpStream::connect((bare, port))
        .await
        .map_err(|e| Error::Delivery(format!("could not reach the webhook: {e}")))?;
    if https {
        let stream = tls
            .connect(tls::server_name(host)?, tcp)
            .await
            .map_err(|e| Error::Delivery(format!("the webhook's secure connection failed: {e}")))?;
        exchange(stream, uri, secret, body).await
    } else {
        exchange(tcp, uri, secret, body).await
    }
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: S,
    uri: &Uri,
    secret: &str,
    body: Vec<u8>,
) -> Result<(), Error> {
    let broken = |e: hyper::Error| Error::Delivery(format!("the webhook didn't answer properly: {e}"));
    let (mut sender, connection) = http1::handshake::<_, Full<Bytes>>(TokioIo::new(stream)).await.map_err(broken)?;
    let driver = tokio::spawn(async move {
        let _ = connection.await;
    });
    let target = uri.path_and_query().map_or("/", |p| p.as_str());
    let mut request = Request::post(target)
        .header(header::HOST, uri.authority().map_or("", |a| a.as_str()))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::USER_AGENT, "WittyMediaServer-notify");
    if !secret.is_empty() {
        request = request.header(SIGNATURE_HEADER, sign(secret, &body));
    }
    let request =
        request.body(Full::new(Bytes::from(body))).map_err(|_| Error::bad("the webhook's address can't be used"))?;
    let result = async {
        let mut response = sender.send_request(request).await.map_err(broken)?;
        let status = response.status();
        // Read some of the answer, so the sender isn't cut off mid-word, and no more than that.
        let mut read = 0;
        while let Some(frame) = response.body_mut().frame().await {
            match frame {
                Ok(frame) => read += frame.data_ref().map_or(0, Bytes::len),
                Err(_) => break,
            }
            if read > MAX_ANSWER {
                break;
            }
        }
        if status.is_success() {
            Ok(())
        } else {
            Err(Error::Delivery(format!("the webhook answered {}", status.as_u16())))
        }
    }
    .await;
    driver.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_addresses() {
        assert!(check_url("https://hooks.example/x").is_ok());
        assert!(check_url("http://192.168.1.5:8123/api/webhook/x").is_ok());
        assert!(check_url("http://[::1]:8123/x").is_ok());
        for bad in [
            "ftp://x/y",
            "https://user:pw@hooks.example/x",
            "https://user@hooks.example/",
            "hooks.example",
            "https:///x",
            "https://a/\r\nX: y",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?} was allowed");
        }
    }

    #[test]
    fn signs_like_the_standard_says() {
        // RFC 4231 test case 2.
        assert_eq!(
            sign("Jefe", b"what do ya want for nothing?"),
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }
}
