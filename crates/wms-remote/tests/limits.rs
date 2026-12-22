// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Connection limits and the bandwidth limit, on any body and on files.

#![allow(clippy::unwrap_used, clippy::type_complexity, clippy::assertions_on_constants)]

use std::{net::IpAddr, pin::Pin, sync::Arc, task::Poll, time::Duration};

use bytes::Bytes;
use http_body::{Body, Frame};
use wms_remote::{
    connlimit::{ConnLimit, DEFAULT_PER_ADDRESS, HOME_RESERVE},
    net::{Net, Policy},
    throttle::{BURST, CHUNK, FileBody, Throttle, ThrottledBody},
};

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn one_address_cant_take_all_the_connections() {
    let l = ConnLimit::new(100, 5);
    let mut held: Vec<_> = (0..5).map(|_| l.enter(ip("203.0.113.1")).expect("within the limit")).collect();
    assert!(l.enter(ip("203.0.113.1")).is_none(), "past the limit for one address");
    assert!(l.enter(ip("203.0.113.2")).is_some(), "another address is fine");
    held.remove(0);
    assert!(l.enter(ip("203.0.113.1")).is_some(), "a closed connection leaves room");
}

#[test]
fn the_total_holds_across_addresses() {
    let l = ConnLimit::new(3, 100);
    let _a: Vec<_> = (1..=3).map(|i| l.enter(ip(&format!("203.0.113.{i}"))).unwrap()).collect();
    assert!(l.enter(ip("203.0.113.9")).is_none());
    assert_eq!(l.open(), 3);
}

#[test]
fn home_and_proxies_are_counted_fairly() {
    let l = ConnLimit::new(2, 1);
    l.set_policy(Arc::new(Policy {
        trusted: vec!["192.168.1.2/32".parse::<Net>().unwrap()],
        away: vec!["100.64.0.0/10".parse().unwrap()],
        ..Policy::default()
    }));
    let _s1 = l.enter(ip("203.0.113.1")).unwrap();
    let _s2 = l.enter(ip("203.0.113.2")).unwrap();
    assert!(l.enter(ip("203.0.113.3")).is_none(), "a third stranger is past the total");
    assert!(l.enter(ip("100.64.0.9")).is_none(), "a VPN address counts as away");
    let _home = l.enter(ip("192.168.1.20")).expect("someone at home isn't kept out by strangers");
    let mut proxy = Vec::new();
    for _ in 0..HOME_RESERVE - 2 {
        proxy.push(l.enter(ip("192.168.1.2")).expect("a trusted proxy isn't one visitor"));
    }
    let machine = l.enter(ip("127.0.0.1"));
    assert!(machine.is_some(), "this machine isn't one visitor either");
    assert!(l.enter(ip("192.168.1.21")).is_none(), "the reserve ends too");
}

#[test]
fn ipv6_networks_count_as_one_address() {
    let l = ConnLimit::new(100, 2);
    let _a = l.enter(ip("2001:db8:1:2::1")).unwrap();
    let _b = l.enter(ip("2001:db8:1:2::2")).unwrap();
    assert!(l.enter(ip("2001:db8:1:2::3")).is_none());
    assert!(l.enter(ip("2001:db8:1:3::1")).is_some());
}

#[test]
fn default_limits_leave_a_room_full_of_devices() {
    assert!(DEFAULT_PER_ADDRESS >= 100);
    assert_eq!(ConnLimit::with_total(1000).open(), 0);
}

#[tokio::test]
async fn the_listener_hands_out_only_what_is_within_the_limits() {
    let l = ConnLimit::new(1, 1);
    let ln = l.wrap(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
    let addr = ln.local_addr().unwrap();
    let c1 = tokio::net::TcpStream::connect(addr).await.unwrap();
    let (_s1, _, g1) = ln.accept().await.unwrap();
    // Loopback is this machine, which is never limited as one visitor but the total of 1 + reserve holds.
    assert_eq!(l.open(), 1);
    drop(g1);
    assert_eq!(l.open(), 0);
    drop(c1);
}

#[test]
fn the_total_can_change_while_running() {
    let l = ConnLimit::new(2, 5);
    let a = l.enter(ip("203.0.113.1")).unwrap();
    let _b = l.enter(ip("203.0.113.2")).unwrap();
    assert!(l.enter(ip("203.0.113.3")).is_none());
    l.set_total(3);
    assert_eq!(l.total(), 3);
    let _c = l.enter(ip("203.0.113.3")).expect("room after the total grew");
    // Shrinking it keeps what is open and lets nobody else in until enough have closed.
    l.set_total(1);
    assert!(l.enter(ip("203.0.113.4")).is_none());
    drop(a);
    assert_eq!(l.open(), 2);
    // The per-address limit never goes above the total.
    l.set_total(1000);
    let same: Vec<_> = (0..10).filter_map(|_| l.enter(ip("198.51.100.7"))).collect();
    assert_eq!(same.len(), 5);
}

// ---------------------------------------------------------------- the bandwidth limit

struct Chunks(Vec<Bytes>);

impl Body for Chunks {
    type Data = Bytes;
    type Error = std::convert::Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Ready(if self.0.is_empty() { None } else { Some(Ok(Frame::data(self.0.remove(0)))) })
    }
}

async fn drain<B: Body<Data = Bytes>>(b: B) -> (usize, usize) {
    let mut b = Box::pin(b);
    let (mut total, mut pieces) = (0, 0);
    while let Some(f) = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await {
        if let Ok(d) = f.unwrap_or_else(|_| panic!("body error")).into_data() {
            total += d.len();
            pieces += 1;
        }
    }
    (total, pieces)
}

#[tokio::test(start_paused = true)]
async fn throttle_keeps_to_the_rate() {
    // 800 kbit/s is 100 kB/s; the first two seconds go at once, so 500 kB takes 3 more seconds.
    let start = tokio::time::Instant::now();
    let body = ThrottledBody::new(Chunks(vec![Bytes::from(vec![7u8; 500_000])]), 800_000);
    let (total, pieces) = drain(body).await;
    assert_eq!(total, 500_000);
    assert!(pieces >= 500_000 / CHUNK, "sent in pieces of at most {CHUNK} bytes");
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(2900) && took <= Duration::from_millis(3300), "took {took:?}");
}

#[tokio::test(start_paused = true)]
async fn the_first_seconds_are_not_held_back() {
    let start = tokio::time::Instant::now();
    let (total, _) = drain(ThrottledBody::new(Chunks(vec![Bytes::from(vec![0u8; 150_000])]), 800_000)).await;
    assert_eq!(total, 150_000);
    assert!(start.elapsed() < BURST, "{:?}", start.elapsed());
}

#[tokio::test(start_paused = true)]
async fn zero_means_no_limit() {
    let start = tokio::time::Instant::now();
    let (total, _) = drain(ThrottledBody::new(Chunks(vec![Bytes::from(vec![0u8; 5_000_000])]), 0)).await;
    assert_eq!(total, 5_000_000);
    assert!(start.elapsed().is_zero());
    assert!(Throttle::new(0).is_none() && Throttle::new(7).is_none() && Throttle::new(8).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_dropped_body_stops_waiting() {
    let mut b = Box::pin(ThrottledBody::new(Chunks(vec![Bytes::from(vec![0u8; 5_000_000])]), 8_000));
    let first = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await;
    assert!(first.is_some());
    // The listener stops: the body is dropped and nothing is left sleeping.
    drop(b);
}

#[tokio::test(start_paused = true)]
async fn the_bucket_paces_other_writes() {
    let mut t = Throttle::new(80_000).unwrap(); // 10 kB/s
    let start = tokio::time::Instant::now();
    for _ in 0..5 {
        t.pace(10_000).await;
    }
    // 50 kB: 20 kB is the head start, 30 kB is paced at 10 kB/s.
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(2900) && took <= Duration::from_millis(3100), "{took:?}");
}

// ---------------------------------------------------------------- files

/// A file of `len` bytes that says where each byte is, so a piece out of place shows.
fn file_of(len: usize) -> (tempfile::NamedTempFile, Vec<u8>) {
    let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    let mut f = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut f, &bytes).unwrap();
    (f, bytes)
}

fn open_at(f: &tempfile::NamedTempFile, from: u64) -> std::fs::File {
    let mut file = std::fs::File::open(f.path()).unwrap();
    std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(from)).unwrap();
    file
}

/// Takes every piece, letting each go before asking for the next, as a connection does once a piece is written.
async fn collect(b: &mut Pin<Box<FileBody>>) -> (Vec<u8>, usize) {
    let (mut all, mut pieces) = (Vec::new(), 0);
    while let Some(f) = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await {
        let d = f.unwrap().into_data().unwrap();
        assert!(d.len() <= CHUNK, "a piece of {} bytes", d.len());
        all.extend_from_slice(&d);
        pieces += 1;
    }
    (all, pieces)
}

#[tokio::test(start_paused = true)]
async fn a_paced_file_keeps_to_the_rate() {
    // As throttle_keeps_to_the_rate, from a file: 500 kB at 100 kB/s with two seconds' head start.
    let (f, bytes) = file_of(500_000);
    let start = tokio::time::Instant::now();
    let mut b = Box::pin(FileBody::paced(open_at(&f, 0), 500_000, Throttle::starting_at(800_000, start)));
    assert_eq!(b.size_hint().exact(), Some(500_000));
    let (all, pieces) = collect(&mut b).await;
    assert!(all == bytes, "the file arrives whole and in order");
    assert_eq!(pieces, 500_000usize.div_ceil(CHUNK));
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(2900) && took <= Duration::from_millis(3300), "took {took:?}");
    assert!(b.is_end_stream());
}

#[tokio::test(start_paused = true)]
async fn a_part_of_a_file_is_sent_exactly() {
    let (f, bytes) = file_of(300_000);
    let mut b = Box::pin(FileBody::new(open_at(&f, 1_000), 200_000, 0));
    let (all, _) = collect(&mut b).await;
    assert!(all == bytes[1_000..201_000]);
    // A file that turns out shorter than promised is an error, not a short answer that looks whole.
    let mut short = Box::pin(FileBody::new(open_at(&f, 250_000), 100_000, 0));
    let mut got = 0;
    let mut failed = false;
    while let Some(frame) = std::future::poll_fn(|cx| short.as_mut().poll_frame(cx)).await {
        match frame {
            Ok(d) => got += d.into_data().unwrap().len(),
            Err(e) => {
                failed = e.kind() == std::io::ErrorKind::UnexpectedEof;
            }
        }
    }
    assert!(got == 50_000 && failed, "{got} {failed}");
}

#[tokio::test]
async fn a_long_paced_file_reuses_its_buffers() {
    // 32 MB in 512 pieces. Each piece is let go before the next is asked for, so its buffer is whole again and
    // the next piece is read into the same memory: one buffer for the whole file, not one per piece.
    let len = 32 << 20;
    let (f, bytes) = file_of(len);
    let mut b = Box::pin(FileBody::new(open_at(&f, 0), len as u64, 8_000_000_000));
    let mut first = None;
    let mut same = 0;
    let mut pieces = 0;
    let mut at = 0;
    while let Some(frame) = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await {
        let d = frame.unwrap().into_data().unwrap();
        assert!(d[..] == bytes[at..at + d.len()], "piece {pieces} is what the file holds there");
        at += d.len();
        let ptr = d.as_ptr() as usize;
        if *first.get_or_insert(ptr) == ptr {
            same += 1;
        }
        pieces += 1;
    }
    assert_eq!((at, pieces), (len, len / CHUNK));
    assert_eq!(b.buffers_made(), 1, "one buffer for every piece");
    assert_eq!(same, pieces, "every piece was read into the same memory");
}

#[tokio::test]
async fn pieces_still_out_get_buffers_of_their_own_and_those_are_used_again() {
    // A connection that holds two pieces at once (one being written, one waiting) needs two buffers, never more.
    let len = 4 << 20;
    let (f, bytes) = file_of(len);
    let mut b = Box::pin(FileBody::new(open_at(&f, 0), len as u64, 0));
    let mut held: Option<Bytes> = None;
    let mut all = Vec::new();
    while let Some(frame) = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await {
        let d = frame.unwrap().into_data().unwrap();
        if let Some(previous) = held.replace(d) {
            all.extend_from_slice(&previous);
        }
    }
    all.extend_from_slice(&held.unwrap());
    assert!(all == bytes);
    assert_eq!(b.buffers_made(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_file_body_stops_waiting() {
    let (f, _) = file_of(1_000_000);
    let mut b = Box::pin(FileBody::new(open_at(&f, 0), 1_000_000, 8_000));
    let first = std::future::poll_fn(|cx| b.as_mut().poll_frame(cx)).await;
    assert!(first.is_some());
    drop(b);
}
