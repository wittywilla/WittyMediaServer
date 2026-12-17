// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Getting a certificate from Let's Encrypt with `instant-acme` (feature `acme`). The domain is
//! proved over the HTTPS port itself (TLS-ALPN-01, RFC 8737), so no other port needs opening.
//! The account is made once and kept in the certificates folder.

use std::sync::Arc;

use instant_acme::{
    Account, AccountCredentials, ChallengeType, Identifier, LetsEncrypt as Directory, NewAccount, NewOrder,
    OrderStatus, RetryPolicy,
};
use rcgen::{CertificateParams, CustomExtension, KeyPair};

use crate::{
    certs,
    https::{BoxFuture, IssueRequest, Issued, Issuer},
};

/// Let's Encrypt, or another ACME server at `directory`.
pub struct LetsEncrypt {
    directory: String,
}

impl LetsEncrypt {
    /// The real service.
    pub fn production() -> LetsEncrypt {
        LetsEncrypt { directory: Directory::Production.url().to_owned() }
    }

    /// The practice service, which issues certificates nobody trusts and has gentler limits.
    pub fn staging() -> LetsEncrypt {
        LetsEncrypt { directory: Directory::Staging.url().to_owned() }
    }

    /// Any ACME server.
    pub fn at(directory: &str) -> LetsEncrypt {
        LetsEncrypt { directory: directory.to_string() }
    }

    async fn account(&self, req: &IssueRequest<'_>) -> Result<Account, String> {
        let file = req.cache_dir.join("account.json");
        let builder = || Account::builder().map_err(|e| format!("can't start a Let's Encrypt account: {e}"));
        if let Ok(raw) = std::fs::read(&file)
            && let Ok(creds) = serde_json::from_slice::<AccountCredentials>(&raw)
            && let Ok(a) = builder()?.from_credentials(creds).await
        {
            return Ok(a);
        }
        let contact = (!req.email.is_empty()).then(|| format!("mailto:{}", req.email));
        let contacts: Vec<&str> = contact.iter().map(String::as_str).collect();
        let (account, creds) = builder()?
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
    certs::certified_key(cert.pem().as_bytes(), key.serialize_pem().as_bytes()).map_err(|e| e.to_string())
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
