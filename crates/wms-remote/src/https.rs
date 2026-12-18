// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's encrypted port, beside the plain one the home network uses. It stays closed until
//! the owner turns it on, with a certificate from Let's Encrypt or one they supply, and can be
//! changed without a restart.
//!
//! This crate accepts the connections and finishes the TLS handshake; what is served over them is
//! the HTTP layer's business. It gives each finished handshake to the [`Handler`] it was built with.
//!
//! Nothing here polls. A certificate in the owner's own files is looked at again when a visitor
//! arrives and the last look was more than a minute ago; a Let's Encrypt certificate is renewed by
//! a task that sleeps until the renewal is due.

use std::{
    collections::HashMap,
    fmt,
    future::Future,
    io,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant, SystemTime},
};

use rustls::{
    ServerConfig,
    crypto::ring,
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use serde::Serialize;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, watch},
    task::JoinHandle,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

use crate::{
    certs::{self, CertError, CertInfo},
    connlimit::{ConnGuard, ConnLimit},
};

/// The name an ACME server's validation connection offers (TLS-ALPN-01, RFC 8737).
pub const ACME_ALPN: &[u8] = b"acme-tls/1";

/// Renew a certificate once it has this long left.
pub const RENEW_BEFORE: Duration = Duration::from_secs(30 * 86_400);

/// After a failed attempt, a visitor doesn't start another for this long (asking outright does).
pub const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// How long a handshake may take before it is dropped.
const HANDSHAKE: Duration = Duration::from_secs(15);

/// How the HTTPS port gets its certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HttpsMode {
    /// The port is closed.
    #[default]
    Off,
    /// A certificate from Let's Encrypt for a domain.
    Acme,
    /// The owner's own certificate and key files.
    Cert,
}

impl HttpsMode {
    /// The word for it in settings.
    pub fn as_str(self) -> &'static str {
        match self {
            HttpsMode::Off => "off",
            HttpsMode::Acme => "acme",
            HttpsMode::Cert => "cert",
        }
    }
}

/// What the HTTPS port should be doing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpsConfig {
    /// off, acme or cert.
    pub mode: HttpsMode,
    /// The address to listen on; empty means every network card.
    pub host: String,
    /// The port; 0 picks a free one (tests only).
    pub port: u16,
    /// The domain, for acme.
    pub domain: String,
    /// Where Let's Encrypt writes about the certificate, for acme; optional.
    pub email: String,
    /// The certificate file, for cert.
    pub cert_file: PathBuf,
    /// The key file, for cert.
    pub key_file: PathBuf,
}

/// The HTTPS port could not be set up. The message says what to change.
#[derive(Debug, thiserror::Error)]
pub enum HttpsError {
    /// The certificate or key can't be used.
    #[error(transparent)]
    Cert(#[from] CertError),
    /// The port can't be opened.
    #[error("port {port} can't be opened: {why}")]
    Bind {
        /// The port.
        port: u16,
        /// What went wrong.
        why: String,
    },
    /// The listen address is not an address.
    #[error("\"{0}\" is not an address the HTTPS port can listen on")]
    Host(String),
    /// The folder for Let's Encrypt's files can't be made.
    #[error("the folder for certificates can't be made: {0}")]
    Cache(String),
    /// The domain is not one Let's Encrypt could issue for.
    #[error("Let's Encrypt needs a domain name, such as media.example.com")]
    Domain,
    /// No certificate is being awaited.
    #[error("there is no Let's Encrypt certificate to get: the HTTPS port isn't set to use one")]
    NotAcme,
}

/// Checks a name Let's Encrypt could issue for.
pub fn valid_domain(d: &str) -> bool {
    if d.len() > 253 || !d.contains('.') || d.parse::<IpAddr>().is_ok() {
        return false;
    }
    d.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    })
}

/// What Settings shows.
#[derive(Debug, Clone, Serialize)]
pub struct HttpsStatus {
    /// off, acme or cert.
    pub mode: &'static str,
    /// The port is open.
    pub running: bool,
    /// The port it is on (or will be).
    pub port: u16,
    /// What is wrong, if something is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// A certificate is being asked for right now.
    pub obtaining: bool,
    /// The certificate in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cert: Option<CertInfo>,
}

/// A finished handshake, ready to be served.
pub struct Accepted {
    /// The encrypted stream.
    pub stream: TlsStream<TcpStream>,
    /// Who connected.
    pub peer: SocketAddr,
    /// Holds the connection's place in the connection limits; keep it as long as the connection.
    pub guard: Option<ConnGuard>,
    /// Changes when the port is closed or changed, so connections can wind down.
    pub closing: watch::Receiver<bool>,
}

impl fmt::Debug for Accepted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accepted").field("peer", &self.peer).finish_non_exhaustive()
    }
}

/// What to do with a connection once its handshake is done.
pub type Handler = Arc<dyn Fn(Accepted) + Send + Sync>;

/// A boxed future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What Let's Encrypt validation connections are answered with, while an order is open.
#[derive(Clone)]
pub struct Challenges(Arc<Resolver>);

impl Challenges {
    /// Answers validation connections for `domain` with `cert`.
    pub fn set(&self, domain: &str, cert: Arc<CertifiedKey>) {
        self.0.challenges.lock().unwrap_or_else(PoisonError::into_inner).insert(domain.to_ascii_lowercase(), cert);
    }

    /// Stops answering for `domain`.
    pub fn clear(&self, domain: &str) {
        self.0.challenges.lock().unwrap_or_else(PoisonError::into_inner).remove(&domain.to_ascii_lowercase());
    }
}

/// One request for a certificate.
pub struct IssueRequest<'a> {
    /// The domain.
    pub domain: &'a str,
    /// The owner's email, possibly empty.
    pub email: &'a str,
    /// Where the account's files live.
    pub cache_dir: &'a Path,
    /// Where to put the answer to the validation.
    pub challenges: Challenges,
}

/// A certificate chain and its key, as PEM text.
pub struct Issued {
    /// The certificate and its chain.
    pub chain_pem: String,
    /// The private key.
    pub key_pem: String,
}

/// Something that can get a certificate for a domain: Let's Encrypt, or a stand-in in tests.
pub trait Issuer: Send + Sync {
    /// Gets a certificate for the request's domain, or says in words why not.
    fn issue<'a>(&'a self, req: IssueRequest<'a>) -> BoxFuture<'a, Result<Issued, String>>;
}

/// Used when this build has no Let's Encrypt client.
#[cfg(not(feature = "acme"))]
struct NoIssuer;

#[cfg(not(feature = "acme"))]
impl Issuer for NoIssuer {
    fn issue<'a>(&'a self, _: IssueRequest<'a>) -> BoxFuture<'a, Result<Issued, String>> {
        Box::pin(async {
            Err("this build of the server can't get Let's Encrypt certificates. Use your own certificate instead."
                .to_string())
        })
    }
}

/// The issuer to use when none is given: Let's Encrypt if this build has it.
fn default_issuer() -> Arc<dyn Issuer> {
    #[cfg(feature = "acme")]
    {
        Arc::new(crate::acme::LetsEncrypt::production())
    }
    #[cfg(not(feature = "acme"))]
    {
        Arc::new(NoIssuer)
    }
}

// ---------------------------------------------------------------- choosing the certificate

/// Files the owner looks after, such as those a renewal tool on the same machine rewrites.
struct Watch {
    cert: PathBuf,
    key: PathBuf,
    stamp: Option<SystemTime>,
    checked: Instant,
}

impl Watch {
    fn newest(&self) -> Option<SystemTime> {
        let a = std::fs::metadata(&self.cert).and_then(|m| m.modified()).ok()?;
        let b = std::fs::metadata(&self.key).and_then(|m| m.modified()).ok()?;
        Some(a.max(b))
    }
}

/// Picks the certificate for a handshake. The certificate can be swapped while connections run.
struct Resolver {
    current: RwLock<Option<Arc<CertifiedKey>>>,
    challenges: Mutex<HashMap<String, Arc<CertifiedKey>>>,
    watch: Mutex<Option<Watch>>,
    reload_every: Duration,
    /// Asked for when a handshake finds no certificate yet.
    wanted: Notify,
}

impl fmt::Debug for Resolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Resolver")
    }
}

impl Resolver {
    fn new(reload_every: Duration) -> Resolver {
        Resolver {
            current: RwLock::new(None),
            challenges: Mutex::new(HashMap::new()),
            watch: Mutex::new(None),
            reload_every,
            wanted: Notify::new(),
        }
    }

    fn set(&self, ck: Arc<CertifiedKey>) {
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Some(ck);
    }

    fn get(&self) -> Option<Arc<CertifiedKey>> {
        self.current.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Looks at the owner's files again if the last look was a while ago. A half-written pair keeps
    /// the old certificate.
    fn refresh(&self) {
        let mut guard = self.watch.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(w) = guard.as_mut() else { return };
        if w.checked.elapsed() < self.reload_every {
            return;
        }
        w.checked = Instant::now();
        let Some(stamp) = w.newest() else { return };
        if Some(stamp) == w.stamp {
            return;
        }
        match certs::load_files(&w.cert, &w.key) {
            Ok(ck) => {
                w.stamp = Some(stamp);
                self.set(Arc::new(ck));
                tracing::info!(target: "remote", "the certificate files changed; using the new certificate");
            }
            Err(e) => {
                tracing::warn!(target: "remote", err = %e, "could not read the new certificate files; keeping the old ones")
            }
        }
    }
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        if hello.alpn().is_some_and(|mut p| p.any(|x| x == ACME_ALPN)) {
            let name = hello.server_name()?.to_ascii_lowercase();
            return self.challenges.lock().unwrap_or_else(PoisonError::into_inner).get(&name).cloned();
        }
        self.refresh();
        let cert = self.get();
        if cert.is_none() {
            self.wanted.notify_one();
        }
        cert
    }
}

// ---------------------------------------------------------------- the port

#[derive(Default)]
struct Running {
    cfg: HttpsConfig,
    resolver: Option<Arc<Resolver>>,
    accept: Option<JoinHandle<()>>,
    keeper: Option<JoinHandle<()>>,
    addr: Option<SocketAddr>,
    close: Option<watch::Sender<bool>>,
    now: Option<Arc<Notify>>,
}

#[derive(Default)]
struct Shared {
    error: String,
    obtaining: bool,
}

/// Owns the HTTPS listener and its certificates.
pub struct Https {
    handler: Handler,
    cache_dir: PathBuf,
    conns: Option<ConnLimit>,
    issuer: Arc<dyn Issuer>,
    reload_every: Duration,
    run: tokio::sync::Mutex<Running>,
    shared: Arc<Mutex<Shared>>,
}

impl fmt::Debug for Https {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Https").field("cache_dir", &self.cache_dir).finish_non_exhaustive()
    }
}

impl Https {
    /// Prepares an HTTPS port that hands finished connections to `handler`. Let's Encrypt's account
    /// and certificates are kept under `data_dir/certs/acme`. Nothing opens until [`Https::apply`].
    pub fn new(handler: Handler, data_dir: &Path) -> Https {
        Https {
            handler,
            cache_dir: data_dir.join("certs").join("acme"),
            conns: None,
            issuer: default_issuer(),
            reload_every: Duration::from_secs(60),
            run: tokio::sync::Mutex::new(Running::default()),
            shared: Arc::new(Mutex::new(Shared::default())),
        }
    }

    /// Counts this port's connections with the home port's.
    pub fn with_connections(mut self, conns: ConnLimit) -> Https {
        self.conns = Some(conns);
        self
    }

    /// Uses another way of getting certificates (a stand-in in tests).
    pub fn with_issuer(mut self, issuer: Arc<dyn Issuer>) -> Https {
        self.issuer = issuer;
        self
    }

    /// How often the owner's own certificate files are looked at again, at most.
    pub fn with_reload_every(mut self, every: Duration) -> Https {
        self.reload_every = every;
        self
    }

    fn set_error(&self, e: &str) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).error = e.to_string();
    }

    /// Brings the port in line with `cfg`. Unchanged settings leave it running. A certificate that
    /// can't be used is reported, and the port stays closed.
    pub async fn apply(&self, cfg: HttpsConfig) -> Result<(), HttpsError> {
        let mut run = self.run.lock().await;
        if cfg == run.cfg && (run.accept.is_some() || cfg.mode == HttpsMode::Off) {
            return Ok(());
        }
        Self::stop(&mut run);
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = Shared::default();
        run.cfg = cfg.clone();
        if cfg.mode == HttpsMode::Off {
            return Ok(());
        }
        self.start(&mut run, cfg).await.inspect_err(|e| {
            self.set_error(&e.to_string());
            tracing::warn!(target: "remote", err = %e, "HTTPS is not available");
        })
    }

    async fn start(&self, run: &mut Running, cfg: HttpsConfig) -> Result<(), HttpsError> {
        let resolver = Arc::new(Resolver::new(self.reload_every));
        let mut alpn: Vec<Vec<u8>> = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        match cfg.mode {
            HttpsMode::Cert => {
                let ck = certs::load_files(&cfg.cert_file, &cfg.key_file)?;
                let mut w = Watch {
                    cert: cfg.cert_file.clone(),
                    key: cfg.key_file.clone(),
                    stamp: None,
                    checked: Instant::now(),
                };
                w.stamp = w.newest();
                *resolver.watch.lock().unwrap_or_else(PoisonError::into_inner) = Some(w);
                resolver.set(Arc::new(ck));
            }
            HttpsMode::Acme => {
                if !valid_domain(&cfg.domain) {
                    return Err(HttpsError::Domain);
                }
                std::fs::create_dir_all(&self.cache_dir).map_err(|e| HttpsError::Cache(e.to_string()))?;
                restrict(&self.cache_dir);
                // Let's Encrypt proves the domain over this same port (TLS-ALPN-01).
                alpn.push(ACME_ALPN.to_vec());
                if let Some(ck) = self.cached(&cfg.domain) {
                    resolver.set(Arc::new(ck));
                }
            }
            HttpsMode::Off => return Ok(()),
        }
        #[allow(deprecated)] // the plain provider: no post-quantum key exchange, which an old machine need not carry
        let provider = ring::default_provider();
        let mut tls = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| HttpsError::Cache(e.to_string()))?
            .with_no_client_auth()
            .with_cert_resolver(resolver.clone());
        tls.alpn_protocols = alpn;
        let listener = bind_tcp(&cfg.host, cfg.port).map_err(|e| match e {
            BindError::Host => HttpsError::Host(cfg.host.clone()),
            BindError::Io(e) => HttpsError::Bind { port: cfg.port, why: e.to_string() },
        })?;
        let addr = listener.local_addr().map_err(|e| HttpsError::Bind { port: cfg.port, why: e.to_string() })?;
        let (close_tx, close_rx) = watch::channel(false);
        let acceptor = TlsAcceptor::from(Arc::new(tls));
        let conns = self.conns.clone();
        let handler = self.handler.clone();
        run.accept = Some(tokio::spawn(accept_loop(listener, acceptor, conns, handler, close_rx)));
        let now = Arc::new(Notify::new());
        if cfg.mode == HttpsMode::Acme {
            run.keeper = Some(tokio::spawn(keeper(Keep {
                resolver: resolver.clone(),
                issuer: self.issuer.clone(),
                domain: cfg.domain.clone(),
                email: cfg.email.clone(),
                cache_dir: self.cache_dir.clone(),
                shared: self.shared.clone(),
                now: now.clone(),
            })));
        }
        run.resolver = Some(resolver);
        run.addr = Some(addr);
        run.close = Some(close_tx);
        run.now = Some(now);
        tracing::info!(target: "remote", port = addr.port(), mode = cfg.mode.as_str(), "HTTPS port open");
        Ok(())
    }

    /// The certificate Let's Encrypt gave earlier, if it is still in the cache and still good.
    fn cached(&self, domain: &str) -> Option<CertifiedKey> {
        let (c, k) = cache_paths(&self.cache_dir, domain);
        certs::load_files(&c, &k).ok()
    }

    fn stop(run: &mut Running) {
        if let Some(c) = run.close.take() {
            let _ = c.send(true);
        }
        for t in [run.accept.take(), run.keeper.take()].into_iter().flatten() {
            t.abort();
        }
        run.resolver = None;
        run.addr = None;
        run.now = None;
    }

    /// Asks Let's Encrypt for the certificate now, instead of waiting for the first visitor, so
    /// that Settings can report how it went. It runs in the background; [`Https::status`] follows it.
    pub async fn obtain(&self) -> Result<(), HttpsError> {
        let run = self.run.lock().await;
        match (&run.now, run.cfg.mode) {
            (Some(now), HttpsMode::Acme) => {
                now.notify_one();
                Ok(())
            }
            _ => Err(HttpsError::NotAcme),
        }
    }

    /// The port's address, when open.
    pub async fn addr(&self) -> Option<SocketAddr> {
        self.run.lock().await.addr
    }

    /// The port is open.
    pub async fn running(&self) -> bool {
        self.run.lock().await.accept.is_some()
    }

    /// Reports the port and its certificate. It never starts getting one.
    pub async fn status(&self) -> HttpsStatus {
        let run = self.run.lock().await;
        let shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        HttpsStatus {
            mode: run.cfg.mode.as_str(),
            running: run.accept.is_some(),
            port: run.addr.map_or(run.cfg.port, |a| a.port()),
            error: shared.error.clone(),
            obtaining: shared.obtaining,
            cert: run.resolver.as_ref().and_then(|r| r.get()).and_then(|ck| certs::info_of(&ck)),
        }
    }

    /// Closes the port.
    pub async fn shutdown(&self) {
        let mut run = self.run.lock().await;
        Self::stop(&mut run);
        run.cfg = HttpsConfig::default();
    }
}

impl Drop for Https {
    fn drop(&mut self) {
        let run = self.run.get_mut();
        Self::stop(run);
    }
}

enum BindError {
    Host,
    Io(io::Error),
}

/// Opens a listening socket. An empty host, `::` or `0.0.0.0` means every network card, on both
/// IPv4 and IPv6 where the machine has both.
fn bind_tcp(host: &str, port: u16) -> Result<TcpListener, BindError> {
    use socket2::{Domain, Protocol, Socket, Type};
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let any = host.is_empty() || host == "::" || host == "0.0.0.0";
    let ip: IpAddr = if host.is_empty() {
        IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)
    } else {
        host.parse().map_err(|_| BindError::Host)?
    };
    let try_bind = |ip: IpAddr| -> io::Result<TcpListener> {
        let sock = Socket::new(Domain::for_address(SocketAddr::new(ip, port)), Type::STREAM, Some(Protocol::TCP))?;
        #[cfg(not(windows))]
        sock.set_reuse_address(true)?;
        if ip.is_ipv6() && any {
            sock.set_only_v6(false)?;
        }
        sock.bind(&SocketAddr::new(ip, port).into())?;
        sock.listen(1024)?;
        sock.set_nonblocking(true)?;
        TcpListener::from_std(sock.into())
    };
    match try_bind(ip) {
        Ok(l) => Ok(l),
        // A machine with no IPv6 still has IPv4.
        Err(_) if any && ip.is_ipv6() => try_bind(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)).map_err(BindError::Io),
        Err(e) => Err(BindError::Io(e)),
    }
}

async fn accept_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    conns: Option<ConnLimit>,
    handler: Handler,
    closing: watch::Receiver<bool>,
) {
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(x) => x,
            Err(e) => {
                // Out of descriptors and the like: don't spin.
                tracing::warn!(target: "remote", err = %e, "the HTTPS port could not accept a connection");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let guard = match &conns {
            Some(c) => match c.enter(peer.ip()) {
                Some(g) => Some(g),
                None => {
                    // A reset, not a goodbye: refusing someone shouldn't leave anything waiting here.
                    let _ = socket2::SockRef::from(&stream).set_linger(Some(Duration::ZERO));
                    continue;
                }
            },
            None => None,
        };
        let (acceptor, handler, closing) = (acceptor.clone(), handler.clone(), closing.clone());
        tokio::spawn(async move {
            let Ok(Ok(tls)) = tokio::time::timeout(HANDSHAKE, acceptor.accept(stream)).await else { return };
            // A validation connection from the certificate authority only needs the handshake.
            if tls.get_ref().1.alpn_protocol() == Some(ACME_ALPN) {
                return;
            }
            handler(Accepted { stream: tls, peer, guard, closing });
        });
    }
}

struct Keep {
    resolver: Arc<Resolver>,
    issuer: Arc<dyn Issuer>,
    domain: String,
    email: String,
    cache_dir: PathBuf,
    shared: Arc<Mutex<Shared>>,
    now: Arc<Notify>,
}

fn cache_paths(dir: &Path, domain: &str) -> (PathBuf, PathBuf) {
    (dir.join(format!("{domain}.crt.pem")), dir.join(format!("{domain}.key.pem")))
}

/// Makes a folder private to the server's own account where the system allows.
fn restrict(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Writes a file in one piece, private on systems that have such a thing.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    #[cfg(unix)]
    let mut f = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?
    };
    #[cfg(not(unix))]
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// Gets the certificate when it is wanted, and again when it is due to be renewed. It sleeps in
/// between: a visitor who finds no certificate, or the owner asking outright, wakes it.
async fn keeper(k: Keep) {
    let mut retry_not_before: Option<Instant> = None;
    loop {
        let renew_in = k.resolver.get().and_then(|ck| certs::info_of(&ck)).map(|i| {
            let left = i.not_after - certs::now_unix();
            Duration::from_secs(u64::try_from(left).unwrap_or(0)).saturating_sub(RENEW_BEFORE)
        });
        let have = renew_in.is_some();
        let asked = tokio::select! {
            () = k.now.notified() => true,
            () = k.resolver.wanted.notified(), if !have => false,
            () = tokio::time::sleep(renew_in.unwrap_or(Duration::MAX)), if have => false,
        };
        if !asked && retry_not_before.is_some_and(|t| Instant::now() < t) {
            continue;
        }
        k.shared.lock().unwrap_or_else(PoisonError::into_inner).obtaining = true;
        let result = k
            .issuer
            .issue(IssueRequest { domain: &k.domain, email: &k.email, cache_dir: &k.cache_dir, challenges: Challenges(k.resolver.clone()) })
            .await
            .and_then(|issued| {
                let ck = certs::certified_key(issued.chain_pem.as_bytes(), issued.key_pem.as_bytes()).map_err(|e| e.to_string())?;
                let (c, key) = cache_paths(&k.cache_dir, &k.domain);
                if let Err(e) = write_private(&key, issued.key_pem.as_bytes()).and_then(|()| write_private(&c, issued.chain_pem.as_bytes())) {
                    tracing::warn!(target: "remote", err = %e, "the new certificate could not be saved; it works until the server stops");
                }
                Ok(ck)
            });
        let outcome = {
            let mut shared = k.shared.lock().unwrap_or_else(PoisonError::into_inner);
            shared.obtaining = false;
            match &result {
                Ok(_) => shared.error.clear(),
                Err(e) => shared.error = e.clone(),
            }
            result
        };
        match outcome {
            Ok(ck) => {
                retry_not_before = None;
                k.resolver.set(Arc::new(ck));
                tracing::info!(target: "remote", domain = %k.domain, "Let's Encrypt certificate ready");
            }
            Err(e) => {
                tracing::warn!(target: "remote", domain = %k.domain, err = %e, "Let's Encrypt certificate");
                retry_not_before = Some(Instant::now() + RETRY_AFTER);
                // With a certificate still good, the next try is the next wake-up, not a loop.
                if have {
                    tokio::select! {
                        () = k.now.notified() => {}
                        () = tokio::time::sleep(RETRY_AFTER) => {}
                    }
                }
            }
        }
    }
}
