// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The email channel: a small SMTP client. One message per connection, which is all a notification needs, so there is
//! no library for it. STARTTLS on 587, TLS on 465, no encryption only to this machine, PLAIN login.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use base64::Engine as _;
use time::{OffsetDateTime, format_description::well_known::Rfc2822};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf},
    net::TcpStream,
};
use wms_net::tls::{self, TlsConnector, TlsStream};

use crate::{
    Error, Note, Smtp,
    address::{Address, one_line, q_encode},
};

const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
/// How long one message may take, all told.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 4096;
const MAX_REPLY_LINES: usize = 100;

/// A connection that may be made secure part way through.
enum Stream {
    Plain(TcpStream),
    Secure(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Secure(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Secure(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_flush(cx),
            Stream::Secure(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Secure(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

fn trouble(e: io::Error) -> Error {
    Error::Delivery(format!("the mail server: {e}"))
}

/// One reply: its code and its lines' text.
struct Reply {
    code: u16,
    lines: Vec<String>,
}

struct Client {
    io: BufReader<Stream>,
}

impl Client {
    async fn reply(&mut self) -> Result<Reply, Error> {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let n = (&mut self.io).take(MAX_LINE as u64).read_line(&mut line).await.map_err(trouble)?;
            if n == 0 {
                return Err(Error::Delivery("the mail server closed the connection".into()));
            }
            let line = line.trim_end_matches(['\r', '\n']);
            let code = line.get(..3).and_then(|c| c.parse::<u16>().ok());
            let Some(code) = code else {
                return Err(Error::Delivery("the mail server sent something that is not an answer".into()));
            };
            lines.push(line.get(4..).unwrap_or("").to_string());
            if line.as_bytes().get(3) != Some(&b'-') || lines.len() > MAX_REPLY_LINES {
                return Ok(Reply { code, lines });
            }
        }
    }

    async fn say(&mut self, text: &str) -> Result<(), Error> {
        self.io.get_mut().write_all(text.as_bytes()).await.map_err(trouble)?;
        self.io.get_mut().write_all(b"\r\n").await.map_err(trouble)
    }

    /// Sends a command and wants an answer starting with `ok`.
    async fn command(&mut self, text: &str, ok: u16) -> Result<Reply, Error> {
        self.say(text).await?;
        let reply = self.reply().await?;
        if reply.code == ok {
            Ok(reply)
        } else {
            Err(Error::Delivery(format!("the mail server answered {} {}", reply.code, reply.lines.join(" ").trim())))
        }
    }

    async fn hello(&mut self) -> Result<Vec<String>, Error> {
        Ok(self.command("EHLO localhost", 250).await?.lines)
    }
}

fn offers(extensions: &[String], name: &str) -> bool {
    extensions.iter().any(|e| e.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(name)))
}

fn offers_plain(extensions: &[String]) -> bool {
    extensions.iter().any(|e| {
        let mut words = e.split_whitespace();
        words.next().is_some_and(|w| w.eq_ignore_ascii_case("AUTH")) && words.any(|m| m.eq_ignore_ascii_case("PLAIN"))
    })
}

/// Sends one message through the mail server.
pub(crate) async fn send(cfg: &Smtp, from: &str, to: &str, message: &[u8], tls: &TlsConnector) -> Result<(), Error> {
    tokio::time::timeout(TIMEOUT, send_inner(cfg, from, to, message, tls))
        .await
        .map_err(|_| Error::Delivery("the mail server took too long".into()))?
}

async fn send_inner(cfg: &Smtp, from: &str, to: &str, message: &[u8], connector: &TlsConnector) -> Result<(), Error> {
    let port = u16::try_from(cfg.port).map_err(|_| Error::bad("the port must be between 1 and 65535"))?;
    let dial = TcpStream::connect((cfg.host.trim_start_matches('[').trim_end_matches(']'), port));
    let tcp = tokio::time::timeout(DIAL_TIMEOUT, dial)
        .await
        .map_err(|_| Error::Delivery("the mail server could not be reached in time".into()))?
        .map_err(|e| Error::Delivery(format!("could not reach the mail server: {e}")))?;
    let name = tls::server_name(&cfg.host).map_err(|_| Error::Delivery("the host name can't be used".into()))?;
    let secure_at_once = cfg.security == "tls";
    let stream = if secure_at_once {
        let secured = connector
            .connect(name.clone(), tcp)
            .await
            .map_err(|e| Error::Delivery(format!("the mail server's secure connection failed: {e}")))?;
        Stream::Secure(Box::new(secured))
    } else {
        Stream::Plain(tcp)
    };
    let mut c = Client { io: BufReader::new(stream) };
    let greeting = c.reply().await?;
    if greeting.code != 220 {
        return Err(Error::Delivery(format!("the mail server answered {}", greeting.code)));
    }
    let mut extensions = c.hello().await?;
    if cfg.security == "starttls" {
        if !offers(&extensions, "STARTTLS") {
            return Err(Error::Delivery("the mail server doesn't offer STARTTLS; choose TLS or another server".into()));
        }
        c.command("STARTTLS", 220).await?;
        let Stream::Plain(tcp) = c.io.into_inner() else {
            return Err(Error::Delivery("the connection was already secure".into()));
        };
        let secured = connector
            .connect(name, tcp)
            .await
            .map_err(|e| Error::Delivery(format!("the mail server's secure connection failed: {e}")))?;
        c = Client { io: BufReader::new(Stream::Secure(Box::new(secured))) };
        // What the server offers may change once the line is secure.
        extensions = c.hello().await?;
    }
    if !cfg.user.is_empty() {
        // Only ever reached over TLS, or to this machine: CheckSmtp refuses the rest.
        if !offers_plain(&extensions) {
            return Err(Error::Delivery("the mail server doesn't take a login by user name and password".into()));
        }
        let login = format!("\0{}\0{}", cfg.user, cfg.password.expose());
        let token = base64::engine::general_purpose::STANDARD.encode(login);
        c.command(&format!("AUTH PLAIN {token}"), 235).await.map_err(|e| match e {
            // The server's words never hold the password, but the caller's logs are no place to guess.
            Error::Delivery(words) => Error::Delivery(format!("the mail server refused the login: {words}")),
            other => other,
        })?;
    }
    c.command(&format!("MAIL FROM:<{from}>"), 250).await?;
    c.command(&format!("RCPT TO:<{to}>"), 250).await?;
    c.command("DATA", 354).await?;
    let mut data = Vec::with_capacity(message.len() + 16);
    for line in message.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.first() == Some(&b'.') {
            data.push(b'.');
        }
        data.extend_from_slice(line);
        data.extend_from_slice(b"\r\n");
    }
    data.extend_from_slice(b".\r\n");
    c.io.get_mut().write_all(&data).await.map_err(trouble)?;
    let done = c.reply().await?;
    if done.code != 250 {
        return Err(Error::Delivery(format!("the mail server answered {} {}", done.code, done.lines.join(" ").trim())));
    }
    // The message is taken. A server that drops the line instead of saying goodbye has still taken it.
    let _ = c.command("QUIT", 221).await;
    Ok(())
}

/// Writes the message for a notification.
pub(crate) fn compose(server_name: &str, from: &Address, to: &Address, note: &Note) -> Vec<u8> {
    let from = Address { name: server_name.to_string(), address: from.address.clone() };
    let date = OffsetDateTime::now_utc().format(&Rfc2822).unwrap_or_default();
    let mut text = format!("{}\n", note.title);
    if !note.body.is_empty() {
        text.push_str(&format!("\n{}\n", note.body));
    }
    text.push_str(&format!("\n— {server_name}\n"));
    let mut message = String::new();
    message.push_str(&format!("From: {}\r\n", one_line(&from.header())));
    message.push_str(&format!("To: {}\r\n", one_line(&to.header())));
    message.push_str(&format!("Subject: {}\r\n", one_line(&q_encode(&note.title))));
    message.push_str(&format!("Date: {date}\r\n"));
    message.push_str("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\nAuto-Submitted: auto-generated\r\n\r\n");
    message.push_str(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    message.into_bytes()
}
