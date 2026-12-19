// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A real certificate through the real ACME client, from Pebble: the Let's Encrypt project's own test server
//! (github.com/letsencrypt/pebble), with its DNS helper `pebble-challtestsrv` saying every name is 127.0.0.1.
//! Everything stays on loopback; no real certificate authority is asked.
//!
//! The test runs when `WMS_PEBBLE` names a folder holding `bin/pebble`, `bin/pebble-challtestsrv` and Pebble's
//! `test/certs` (a checkout of the Pebble repository with its release programs in `bin`). Without it, the test says
//! so and passes.

#![allow(clippy::unwrap_used)]

use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use tokio_rustls::TlsConnector;
use wms_remote::{
    acme::LetsEncrypt,
    https::{Handler, Https, HttpsConfig, HttpsMode},
};

const DOMAIN: &str = "media.pebble.test";

/// A program that is stopped when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_ports<const N: usize>() -> [u16; N] {
    let held: Vec<TcpListener> = (0..N).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
    std::array::from_fn(|i| held[i].local_addr().unwrap().port())
}

fn start(program: &Path, args: &[&str], cwd: &Path, log: &Path) -> Running {
    let out = std::fs::File::create(log).unwrap();
    let child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("PEBBLE_VA_NOSLEEP", "1")
        .env("PEBBLE_WFE_NONCEREJECT", "0")
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap_or_else(|e| panic!("{} wouldn't start: {e}", program.display()));
    Running(child)
}

async fn until_listening(port: u16, log: &Path) {
    let start = Instant::now();
    while tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "nothing listens on {port}: {}",
            std::fs::read_to_string(log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn der_of(pem: &[u8]) -> Vec<u8> {
    CertificateDer::pem_slice_iter(pem).next().unwrap().unwrap().as_ref().to_vec()
}

#[tokio::test]
async fn a_certificate_from_pebble() {
    let Some(pebble) = std::env::var_os("WMS_PEBBLE").map(PathBuf::from) else {
        eprintln!(
            "SKIPPED a_certificate_from_pebble: WMS_PEBBLE is not set. Set it to a Pebble checkout with bin/pebble and \
             bin/pebble-challtestsrv to get a real certificate from Pebble."
        );
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let [acme, management, http01, tls_port, dns, dns_management] = free_ports::<6>();
    let certs = pebble.join("test").join("certs");
    let config = serde_json::json!({
        "pebble": {
            "listenAddress": format!("127.0.0.1:{acme}"),
            "managementListenAddress": format!("127.0.0.1:{management}"),
            "certificate": certs.join("localhost").join("cert.pem"),
            "privateKey": certs.join("localhost").join("key.pem"),
            "httpPort": http01,
            // Pebble proves the domain on the HTTPS port itself (TLS-ALPN-01), as Let's Encrypt does.
            "tlsPort": tls_port,
            "ocspResponderURL": "",
            "externalAccountBindingRequired": false,
            "retryAfter": { "authz": 1, "order": 1 },
            "keyAlgorithm": "ecdsa",
            "profiles": { "default": { "description": "The test profile", "validityPeriod": 7_776_000 } }
        }
    });
    let config_file = folder.path().join("pebble.json");
    std::fs::write(&config_file, config.to_string()).unwrap();
    let (dns_log, pebble_log) = (folder.path().join("dns.log"), folder.path().join("pebble.log"));
    let dns_address = format!("127.0.0.1:{dns}");
    let _dns = start(
        &pebble.join("bin").join("pebble-challtestsrv"),
        &[
            "-dnsserver",
            &dns_address,
            "-management",
            &format!("127.0.0.1:{dns_management}"),
            "-defaultIPv4",
            "127.0.0.1",
            "-defaultIPv6",
            "",
            "-http01",
            "",
            "-https01",
            "",
            "-tlsalpn01",
            "",
            "-doh",
            "",
        ],
        &pebble,
        &dns_log,
    );
    let _pebble = start(
        &pebble.join("bin").join("pebble"),
        &["-config", config_file.to_str().unwrap(), "-dnsserver", &dns_address],
        &pebble,
        &pebble_log,
    );
    until_listening(dns_management, &dns_log).await;
    until_listening(acme, &pebble_log).await;

    // The client trusts only Pebble's own test authority, which signed Pebble's address.
    let mut options = wms_net::Options::new("WittyMediaServer/test");
    options.proxy = wms_net::ProxyMode::Off;
    options.extra_roots = vec![der_of(&std::fs::read(certs.join("pebble.minica.pem")).unwrap())];
    let client = wms_net::Client::new(options).unwrap();
    let issuer = LetsEncrypt::at(&format!("https://localhost:{acme}/dir")).with_client(client.clone());

    let handler: Handler = Arc::new(|_| {});
    let data = folder.path().join("data");
    let https = Https::new(handler, &data).with_issuer(Arc::new(issuer));
    https
        .apply(HttpsConfig {
            mode: HttpsMode::Acme,
            host: "127.0.0.1".into(),
            port: tls_port,
            domain: DOMAIN.into(),
            ..HttpsConfig::default()
        })
        .await
        .unwrap();
    https.obtain().await.unwrap();
    let started = Instant::now();
    let cert = loop {
        let status = https.status().await;
        if let Some(cert) = status.cert.filter(|_| !status.obtaining) {
            assert!(status.error.is_empty(), "{}", status.error);
            break cert;
        }
        assert!(
            status.error.is_empty() || status.obtaining,
            "Pebble refused: {}\n{}",
            status.error,
            std::fs::read_to_string(&pebble_log).unwrap_or_default()
        );
        assert!(
            started.elapsed() < Duration::from_secs(90),
            "no certificate yet: {}",
            std::fs::read_to_string(&pebble_log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(cert.names, [DOMAIN]);
    assert!(cert.issuer.contains("Pebble") && !cert.self_signed, "{cert:?}");
    assert!(cert.days_left > 30, "{cert:?}");

    // What was kept: the account, and the certificate with its key, for the next start.
    let kept = data.join("certs").join("acme");
    for file in ["account.json", "media.pebble.test.crt.pem", "media.pebble.test.key.pem"] {
        assert!(kept.join(file).is_file(), "{file} is kept");
    }

    // A visitor who trusts Pebble's root, as a browser trusts Let's Encrypt's, gets the new certificate.
    let root = client
        .send(wms_net::Request::get(format!("https://localhost:{management}/roots/0").parse().unwrap()))
        .await
        .unwrap()
        .read_all(1 << 20)
        .await
        .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(der_of(&root))).unwrap();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let mut tls = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", tls_port)).await.unwrap();
    let connected = TlsConnector::from(Arc::new(tls)).connect(ServerName::try_from(DOMAIN).unwrap(), tcp).await;
    if let Err(error) = connected {
        panic!("the handshake with Pebble's certificate failed: {error}");
    }
    https.shutdown().await;
}
