// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The HTTPS port: the owner's own certificate, a bad certificate, renewal picked up without a
//! restart, and the Let's Encrypt flow against a fake that issues certificates locally.

#![allow(clippy::unwrap_used)]

use std::{
    net::SocketAddr,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use rcgen::{CertificateParams, KeyPair};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Notify,
};
use tokio_rustls::TlsConnector;
use wms_remote::{
    connlimit::ConnLimit,
    https::{Accepted, BoxFuture, Handler, Https, HttpsConfig, HttpsMode, IssueRequest, Issued, Issuer},
};

struct Made {
    cert_pem: String,
    key_pem: String,
    der: Vec<u8>,
}

fn make(names: &[&str], days: i64) -> Made {
    let key = KeyPair::generate().unwrap();
    let mut p = CertificateParams::new(names.iter().map(ToString::to_string).collect::<Vec<_>>()).unwrap();
    // Whole days are all a certificate here needs: it starts yesterday and ends `days` from now.
    let day = |d: jiff::civil::Date| {
        rcgen::date_time_ymd(i32::from(d.year()), u8::try_from(d.month()).unwrap(), u8::try_from(d.day()).unwrap())
    };
    let today = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    p.not_before = day(today.yesterday().unwrap());
    p.not_after = day(today.checked_add(jiff::ToSpan::days(days)).unwrap());
    let cert = p.self_signed(&key).unwrap();
    Made { cert_pem: cert.pem(), key_pem: key.serialize_pem(), der: cert.der().to_vec() }
}

fn client(trust: &[&Made], alpn: &[&[u8]]) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    for m in trust {
        roots.add(CertificateDer::from(m.der.clone())).unwrap();
    }
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let mut c = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.alpn_protocols = alpn.iter().map(|a| a.to_vec()).collect();
    TlsConnector::from(Arc::new(c))
}

/// Connects, and says what certificate was served and what the server wrote.
async fn visit(addr: SocketAddr, sni: &str, trust: &[&Made], alpn: &[&[u8]]) -> Result<(Vec<u8>, String), String> {
    let tcp = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
    let mut tls = client(trust, alpn)
        .connect(ServerName::try_from(sni.to_string()).unwrap(), tcp)
        .await
        .map_err(|e| e.to_string())?;
    let der =
        tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| c.as_ref().to_vec()).unwrap_or_default();
    let mut said = String::new();
    let _ = tokio::time::timeout(Duration::from_millis(500), tls.read_to_string(&mut said)).await;
    Ok((der, said))
}

fn hello_handler(count: Arc<AtomicUsize>) -> Handler {
    Arc::new(move |mut a: Accepted| {
        count.fetch_add(1, Ordering::SeqCst);
        tokio::spawn(async move {
            let _keep = a.guard.take();
            let _ = a.stream.write_all(b"hello").await;
            let _ = a.stream.shutdown().await;
        });
    })
}

fn write(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn touch(p: &Path, later_by: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(later_by)).unwrap();
}

async fn until<F: FnMut() -> bool>(what: &str, mut f: F) {
    for _ in 0..250 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("gave up waiting for {what}");
}

fn cert_cfg(cert: &Path, key: &Path) -> HttpsConfig {
    HttpsConfig {
        mode: HttpsMode::Cert,
        host: "127.0.0.1".into(),
        port: 0,
        cert_file: cert.into(),
        key_file: key.into(),
        ..HttpsConfig::default()
    }
}

#[tokio::test]
async fn https_with_own_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let m = make(&["localhost"], 90);
    let (c, k) = (write(dir.path(), "c.pem", &m.cert_pem), write(dir.path(), "k.pem", &m.key_pem));
    let count = Arc::new(AtomicUsize::new(0));
    let conns = ConnLimit::new(10, 10);
    let https = Https::new(hello_handler(count.clone()), dir.path()).with_connections(conns.clone());
    assert!(!https.running().await);
    assert_eq!(https.status().await.mode, "off");
    https.apply(cert_cfg(&c, &k)).await.unwrap();
    let st = https.status().await;
    assert!(st.running && st.port != 0 && st.error.is_empty() && !st.obtaining && st.mode == "cert");
    let cert = st.cert.expect("the certificate's details");
    assert!(
        cert.names.contains(&"localhost".to_string())
            && cert.self_signed
            && cert.days_left >= 88
            && cert.days_left <= 90,
        "{cert:?}"
    );
    let addr = https.addr().await.unwrap();
    let (der, said) = visit(addr, "localhost", &[&m], &[b"http/1.1"]).await.unwrap();
    assert_eq!((der, said.as_str()), (m.der.clone(), "hello"));
    assert_eq!(count.load(Ordering::SeqCst), 1);
    // Unchanged settings leave the port running.
    https.apply(cert_cfg(&c, &k)).await.unwrap();
    assert_eq!(https.addr().await, Some(addr));
    // A visitor who doesn't trust the certificate gets nothing.
    assert!(visit(addr, "localhost", &[], &[]).await.is_err());
    // Turned off, it closes.
    https.apply(HttpsConfig::default()).await.unwrap();
    assert!(!https.running().await && https.addr().await.is_none());
    // The listener goes when its task is dropped, which can take a moment (Windows keeps
    // accepting into the queue until then), so give it a short while.
    let mut closed = false;
    for _ in 0..50 {
        if TcpStream::connect(addr).await.is_err() {
            closed = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(closed, "the port is still open after HTTPS was turned off");
    https.shutdown().await;
}

#[tokio::test]
async fn https_refuses_a_bad_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (make(&["localhost"], 90), make(&["localhost"], 90));
    let good_c = write(dir.path(), "a.pem", &a.cert_pem);
    let other_k = write(dir.path(), "b.key", &b.key_pem);
    let junk = write(dir.path(), "junk", "this is not a certificate");
    let https = Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path());
    for (name, cfg, says) in [
        ("key of another certificate", cert_cfg(&good_c, &other_k), "can't be used together"),
        ("junk certificate", cert_cfg(&junk, &other_k), "no certificate"),
        ("junk key", cert_cfg(&good_c, &junk), "no private key"),
        ("missing files", cert_cfg(&dir.path().join("nope.pem"), &dir.path().join("nope.key")), "can't be read"),
    ] {
        let err = https.apply(cfg).await.expect_err(name).to_string();
        assert!(err.contains(says), "{name}: {err}");
        let st = https.status().await;
        assert!(!st.running && st.error == err, "{name}: the port stays closed and says why");
    }
}

#[tokio::test]
async fn a_renewed_certificate_is_picked_up() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (make(&["localhost"], 5), make(&["localhost"], 90));
    let c = write(dir.path(), "c.pem", &old.cert_pem);
    let k = write(dir.path(), "k.pem", &old.key_pem);
    let https = Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_reload_every(Duration::ZERO);
    https.apply(cert_cfg(&c, &k)).await.unwrap();
    let addr = https.addr().await.unwrap();
    assert_eq!(visit(addr, "localhost", &[&old, &new], &[]).await.unwrap().0, old.der);
    // The renewal tool writes the new files.
    std::fs::write(&c, &new.cert_pem).unwrap();
    std::fs::write(&k, &new.key_pem).unwrap();
    touch(&c, 10);
    touch(&k, 10);
    assert_eq!(visit(addr, "localhost", &[&old, &new], &[]).await.unwrap().0, new.der, "no restart needed");
    // Half-written files during the next renewal keep the certificate that works.
    std::fs::write(&c, "-----BEGIN CERT").unwrap();
    touch(&c, 20);
    assert_eq!(visit(addr, "localhost", &[&old, &new], &[]).await.unwrap().0, new.der);
}

// ---------------------------------------------------------------- Let's Encrypt, against a fake

/// Issues certificates locally, and records how it was asked.
struct Fake {
    made: Made,
    calls: AtomicUsize,
    fail: std::sync::atomic::AtomicBool,
    /// When set, the issuer puts a validation answer up, says so, and waits to be let go.
    gate: Option<(Made, Arc<Notify>, Arc<Notify>)>,
    emails: std::sync::Mutex<Vec<String>>,
}

impl Issuer for Fake {
    fn issue<'a>(&'a self, req: IssueRequest<'a>) -> BoxFuture<'a, Result<Issued, String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.emails.lock().unwrap().push(req.email.to_string());
            if self.fail.load(Ordering::SeqCst) {
                return Err("the fake certificate authority said no".into());
            }
            if let Some((challenge, ready, go)) = &self.gate {
                let ck = wms_remote::certs::certified_key(challenge.cert_pem.as_bytes(), challenge.key_pem.as_bytes())
                    .unwrap();
                req.challenges.set(req.domain, Arc::new(ck));
                ready.notify_one();
                go.notified().await;
                req.challenges.clear(req.domain);
            }
            Ok(Issued { chain_pem: self.made.cert_pem.clone(), key_pem: self.made.key_pem.clone() })
        })
    }
}

fn fake(days: i64) -> Arc<Fake> {
    Arc::new(Fake {
        made: make(&["media.example.com"], days),
        calls: AtomicUsize::new(0),
        fail: false.into(),
        gate: None,
        emails: Default::default(),
    })
}

fn acme_cfg() -> HttpsConfig {
    HttpsConfig {
        mode: HttpsMode::Acme,
        host: "127.0.0.1".into(),
        port: 0,
        domain: "media.example.com".into(),
        email: "me@example.com".into(),
        ..HttpsConfig::default()
    }
}

struct Shared(Arc<Fake>);
impl Issuer for Shared {
    fn issue<'a>(&'a self, req: IssueRequest<'a>) -> BoxFuture<'a, Result<Issued, String>> {
        self.0.issue(req)
    }
}

#[tokio::test]
async fn getting_a_certificate_now() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake(90);
    let https =
        Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    assert!(https.obtain().await.is_err(), "nothing to get while the port isn't set to use Let's Encrypt");
    https.apply(acme_cfg()).await.unwrap();
    // Status never starts getting a certificate.
    let st = https.status().await;
    assert!(st.running && st.cert.is_none() && !st.obtaining);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.calls.load(Ordering::SeqCst), 0, "asking for the status asked for nothing");
    https.obtain().await.unwrap();
    until("the certificate", || f.calls.load(Ordering::SeqCst) == 1).await;
    let mut cert = None;
    for _ in 0..100 {
        cert = https.status().await.cert;
        if cert.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(cert.unwrap().names.contains(&"media.example.com".to_string()));
    assert_eq!(f.emails.lock().unwrap()[0], "me@example.com");
    let addr = https.addr().await.unwrap();
    assert_eq!(visit(addr, "media.example.com", &[&f.made], &[]).await.unwrap().0, f.made.der);
    // Kept for the next start: a new port reads it back and asks for nothing.
    let again =
        Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    again.apply(acme_cfg()).await.unwrap();
    assert!(again.status().await.cert.is_some());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_visitor_with_no_certificate_yet_starts_getting_one() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake(90);
    let https =
        Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    https.apply(acme_cfg()).await.unwrap();
    let addr = https.addr().await.unwrap();
    assert!(visit(addr, "media.example.com", &[&f.made], &[]).await.is_err(), "no certificate to show yet");
    until("the visitor to start it", || f.calls.load(Ordering::SeqCst) == 1).await;
    for _ in 0..100 {
        if visit(addr, "media.example.com", &[&f.made], &[]).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the certificate never arrived");
}

#[tokio::test]
async fn a_refusal_is_reported_and_not_hammered() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake(90);
    f.fail.store(true, Ordering::SeqCst);
    let https =
        Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    https.apply(acme_cfg()).await.unwrap();
    https.obtain().await.unwrap();
    until("the report", || f.calls.load(Ordering::SeqCst) == 1).await;
    let mut st = https.status().await;
    for _ in 0..100 {
        if st.error.contains("said no") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        st = https.status().await;
    }
    assert!(st.error.contains("said no") && !st.obtaining, "{st:?}");
    // Visitors arriving in the next minutes don't start more tries; asking outright does.
    let addr = https.addr().await.unwrap();
    for _ in 0..3 {
        let _ = visit(addr, "media.example.com", &[&f.made], &[]).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    f.fail.store(false, Ordering::SeqCst);
    https.obtain().await.unwrap();
    until("the second try", || f.calls.load(Ordering::SeqCst) == 2).await;
}

#[tokio::test]
async fn a_certificate_near_its_end_is_renewed_without_a_visitor() {
    let dir = tempfile::tempdir().unwrap();
    let old = make(&["media.example.com"], 10);
    let acme = dir.path().join("certs").join("acme");
    std::fs::create_dir_all(&acme).unwrap();
    write(&acme, "media.example.com.crt.pem", &old.cert_pem);
    write(&acme, "media.example.com.key.pem", &old.key_pem);
    let f = fake(90);
    let https =
        Https::new(hello_handler(Arc::new(AtomicUsize::new(0))), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    https.apply(acme_cfg()).await.unwrap();
    until("the renewal", || f.calls.load(Ordering::SeqCst) == 1).await;
    for _ in 0..100 {
        if https.status().await.cert.is_some_and(|c| c.days_left > 60) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the renewed certificate was never used");
}

#[tokio::test]
async fn the_validation_connection_is_answered_on_the_same_port() {
    let dir = tempfile::tempdir().unwrap();
    let (ready, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let challenge = make(&["media.example.com"], 7);
    let f = Arc::new(Fake {
        made: make(&["media.example.com"], 90),
        calls: AtomicUsize::new(0),
        fail: false.into(),
        gate: Some((make(&["media.example.com"], 7), ready.clone(), go.clone())),
        emails: Default::default(),
    });
    let _ = challenge;
    let served = Arc::new(AtomicUsize::new(0));
    let https = Https::new(hello_handler(served.clone()), dir.path()).with_issuer(Arc::new(Shared(f.clone())));
    https.apply(acme_cfg()).await.unwrap();
    https.obtain().await.unwrap();
    ready.notified().await;
    let addr = https.addr().await.unwrap();
    let want = f.gate.as_ref().unwrap().0.der.clone();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(want.clone())).unwrap();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let mut cc = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    cc.alpn_protocols = vec![b"acme-tls/1".to_vec()];
    let tls = TlsConnector::from(Arc::new(cc))
        .connect(ServerName::try_from("media.example.com").unwrap(), tcp)
        .await
        .unwrap();
    assert_eq!(tls.get_ref().1.peer_certificates().unwrap()[0].as_ref(), want.as_slice());
    assert_eq!(tls.get_ref().1.alpn_protocol(), Some(&b"acme-tls/1"[..]));
    drop(tls);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(served.load(Ordering::SeqCst), 0, "a validation connection never reaches the web server");
    go.notify_one();
    until("the certificate", || f.calls.load(Ordering::SeqCst) == 1).await;
}
