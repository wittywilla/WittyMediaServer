// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::Arc;

use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};
use rustls_platform_verifier::Verifier;

use crate::error::Error;

/// The TLS setup: the ring crypto and HTTP/1.1 only. The system's certificate store decides who is trusted, unless
/// the caller named its own roots (tests against a local server), which then are the only ones.
pub(crate) fn config(extra_roots: &[Vec<u8>]) -> Result<Arc<ClientConfig>, Error> {
    // The ring provider has no post-quantum key exchange yet; the servers this talks to do not need one.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = |e: rustls::Error| Error::Tls(e.to_string());
    let builder =
        ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(tls)?;
    let config = if extra_roots.is_empty() {
        let verifier = Verifier::new(provider).map_err(tls)?;
        builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth()
    } else {
        let mut roots = RootCertStore::empty();
        for der in extra_roots {
            roots.add(CertificateDer::from(der.clone())).map_err(tls)?;
        }
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    Ok(Arc::new(config))
}
