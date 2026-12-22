// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which request is being handled. Every line said meanwhile carries its id, so the viewer can show all of one request.
//!
//! The id is small enough to be copied, and which one is current is kept by the thread: there is no lock, and nothing
//! is put on the heap until a line is really kept. A task that works on several threads takes its id along ([`within`]).

use std::{
    cell::Cell,
    future::{Future, poll_fn},
    hash::{BuildHasher, Hasher, RandomState},
    marker::PhantomData,
    pin::pin,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// The longest id taken from a request.
pub const MAX: usize = 64;

/// The id of one request.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RequestId {
    len: u8,
    text: [u8; MAX],
}

impl RequestId {
    /// An id somebody else gave the request, when it is a plain one: letters, digits, `-`, `_`, `.` and `:`, and not
    /// long. Anything else could be used to write odd things in the log.
    pub fn given(id: &[u8]) -> Option<RequestId> {
        let plain = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':');
        if id.is_empty() || id.len() > MAX || !id.iter().all(plain) {
            return None;
        }
        let mut text = [0; MAX];
        text[..id.len()].copy_from_slice(id);
        Some(RequestId { len: u8::try_from(id.len()).ok()?, text })
    }

    /// A new id: 16 letters and digits. No two of one run are the same, and they don't tell how many there were.
    pub fn fresh() -> RequestId {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        static START: OnceLock<u64> = OnceLock::new();
        let start = *START.get_or_init(|| RandomState::new().build_hasher().finish());
        // Multiplying by an odd number gives every count a number of its own.
        let mut n = COUNT.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(start);
        let mut text = [0; MAX];
        for place in text[..16].iter_mut().rev() {
            *place = b"0123456789abcdef"[(n & 15) as usize];
            n >>= 4;
        }
        RequestId { len: 16, text }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.text[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl std::fmt::Debug for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

thread_local! {
    static NOW: Cell<Option<RequestId>> = const { Cell::new(None) };
}

/// Puts back what was current before, when it is dropped. It belongs to the thread that made it.
struct Entered(Option<RequestId>, PhantomData<*const ()>);

impl Drop for Entered {
    fn drop(&mut self) {
        let _ = NOW.try_with(|now| now.set(self.0));
    }
}

fn enter(id: RequestId) -> Entered {
    Entered(NOW.try_with(|now| now.replace(Some(id))).ok().flatten(), PhantomData)
}

/// The request this thread is handling, if it is handling one.
pub fn current() -> Option<RequestId> {
    NOW.try_with(Cell::get).ok().flatten()
}

/// Does `work` as part of the request `id`: what it says to the log carries the id, on whichever thread it goes on.
/// Tasks and threads it starts and doesn't wait for are work of their own, and carry none.
pub async fn within<F: Future>(id: RequestId, work: F) -> F::Output {
    let mut work = pin!(work);
    poll_fn(|cx| {
        let _entered = enter(id);
        work.as_mut().poll(cx)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};
    use tracing_subscriber::layer::SubscriberExt;

    fn id(text: &str) -> RequestId {
        RequestId::given(text.as_bytes()).expect("a plain id")
    }

    #[test]
    fn only_plain_ids_are_taken() {
        assert_eq!(id("a1-B_2.c:3").as_str(), "a1-B_2.c:3");
        assert_eq!(id(&"x".repeat(MAX)).as_str().len(), MAX);
        for bad in ["", "a b", "a\nb", "a\"b", "<b>", "é", &"x".repeat(MAX + 1)] {
            assert!(RequestId::given(bad.as_bytes()).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn new_ids_are_plain_and_differ() {
        let made: std::collections::BTreeSet<String> =
            (0..1000).map(|_| RequestId::fresh().as_str().to_owned()).collect();
        assert_eq!(made.len(), 1000);
        assert!(made.iter().all(|m| m.len() == 16 && RequestId::given(m.as_bytes()).is_some()));
    }

    #[test]
    fn two_requests_on_one_thread_keep_their_own_ids() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = crate::build(dir.path(), "info", false).expect("start");
        let work = |name: &'static str| async move {
            tracing::info!("{name} began");
            let mut waited = false;
            poll_fn(|_| if std::mem::replace(&mut waited, true) { Poll::Ready(()) } else { Poll::Pending }).await;
            tracing::info!("{name} ended");
        };
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            let (mut a, mut b) = (Box::pin(within(id("one"), work("a"))), Box::pin(within(id("two"), work("b"))));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(a.as_mut().poll(&mut cx).is_pending() && b.as_mut().poll(&mut cx).is_pending());
            tracing::info!("between");
            assert!(a.as_mut().poll(&mut cx).is_ready() && b.as_mut().poll(&mut cx).is_ready());
        });
        assert!(current().is_none());
        let recent = log.logger().recent();
        let got: Vec<_> = recent.iter().map(|r| (r.msg.as_str(), r.request.as_deref())).collect();
        assert_eq!(
            got,
            [
                ("a began", Some("one")),
                ("b began", Some("two")),
                ("between", None),
                ("a ended", Some("one")),
                ("b ended", Some("two"))
            ]
        );
        log.logger().flush();
        let q = crate::query::Query { request: Some("one".into()), ..Default::default() };
        assert_eq!(q.run(&recent).len(), 2);
        assert_eq!(q.run_files(dir.path()).len(), 2, "the id is in the files too");
    }

    #[test]
    fn a_line_that_names_a_request_keeps_that_one() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = crate::build(dir.path(), "info", false).expect("start");
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            let _entered = enter(id("report"));
            tracing::warn!(target: "clients", request = "failed", "an app said so");
            tracing::warn!(target: "clients", request = "", "an app didn't know");
        });
        let requests: Vec<_> = log.logger().recent().into_iter().map(|r| r.request).collect();
        assert_eq!(requests, [Some("failed".to_owned()), Some("report".to_owned())]);
    }
}
