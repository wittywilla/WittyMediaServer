// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The DNS side of mDNS (RFC 6762) and DNS-SD (RFC 6763): just enough to be found. Questions come
//! from anyone on the network, so reading is strict and never panics or loops: every length is
//! checked, and a compression pointer may only point backwards.

use std::net::Ipv4Addr;

use super::{Info, SERVICE_TYPE, short_id, trim_bytes};

const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_SRV: u16 = 33;
const TYPE_ALL: u16 = 255;
const CLASS_IN: u16 = 1;
const CLASS_ANY: u16 = 255;
const FLUSH_BIT: u16 = 0x8000;
const UNICAST_BIT: u16 = 0x8000;

/// Names that rarely change last this long.
pub const TTL_LONG: u32 = 4500;
/// What depends on this machine's address lasts this long.
pub const TTL_SHORT: u32 = 120;
/// The port mDNS uses.
pub const MDNS_PORT: u16 = 5353;

/// A DNS name as its labels.
#[derive(Debug, Clone)]
pub struct Name(Vec<Vec<u8>>);

impl Name {
    fn parse(s: &str) -> Name {
        Name(s.trim_end_matches('.').split('.').map(|l| l.as_bytes().to_vec()).collect())
    }

    fn same(&self, o: &Name) -> bool {
        self.0.len() == o.0.len() && self.0.iter().zip(&o.0).all(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    /// The name as text, with a trailing dot.
    pub fn text(&self) -> String {
        let mut s = self.0.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect::<Vec<_>>().join(".");
        s.push('.');
        s
    }

    fn write(&self, out: &mut Vec<u8>) {
        for l in &self.0 {
            out.push(l.len() as u8);
            out.extend_from_slice(l);
        }
        out.push(0);
    }
}

/// This server's DNS names.
#[derive(Debug, Clone)]
pub struct Names {
    /// `_wittymedia._tcp.local.`
    pub service: Name,
    /// `_services._dns-sd._udp.local.`
    pub meta: Name,
    /// The name shown in lists, followed by the service name.
    pub instance: Name,
    /// The server's host name; not the computer's own name, which may well be a person's.
    pub host: Name,
}

/// The name shown in lists: unique, so two servers with the same name don't collide, and with
/// nothing DNS can't hold (dots split labels).
pub fn instance_label(info: &Info) -> String {
    let name: String =
        info.name.chars().map(|c| if c == '.' || (c as u32) < 32 || c as u32 == 127 { ' ' } else { c }).collect();
    let name = trim_bytes(&name, 50).trim().to_string();
    let name = if name.is_empty() { "WittyMediaServer".to_string() } else { name };
    format!("{name} ({})", short_id(&info.id, 4))
}

/// This server's names.
pub fn names_for(info: &Info) -> Names {
    Names {
        service: Name::parse(&format!("{SERVICE_TYPE}.local.")),
        meta: Name::parse("_services._dns-sd._udp.local."),
        instance: Name(
            std::iter::once(instance_label(info).into_bytes())
                .chain(SERVICE_TYPE.split('.').map(|l| l.as_bytes().to_vec()))
                .chain([b"local".to_vec()])
                .collect(),
        ),
        host: Name::parse(&format!("wms-{}.local.", short_id(&info.id, 8))),
    }
}

/// The text records: only what the owner agreed to, a name, a random ID, a version, and how to connect.
pub fn txt_record(info: &Info) -> Vec<String> {
    vec![
        format!("id={}", info.id),
        format!("name={}", trim_bytes(&info.name, 200)),
        format!("v={}", trim_bytes(&info.version, 40)),
        format!("api={}", info.api),
        format!("tls={}", if info.tls { "1" } else { "0" }),
    ]
}

#[derive(Debug, Clone)]
enum Data {
    Ptr(Name),
    Srv { port: u16, target: Name },
    Txt(Vec<String>),
    A(Ipv4Addr),
}

#[derive(Debug, Clone)]
struct Record {
    name: Name,
    ttl: u32,
    flush: bool,
    data: Data,
}

impl Record {
    fn typ(&self) -> u16 {
        match self.data {
            Data::Ptr(_) => TYPE_PTR,
            Data::Srv { .. } => TYPE_SRV,
            Data::Txt(_) => TYPE_TXT,
            Data::A(_) => TYPE_A,
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        self.name.write(out);
        out.extend_from_slice(&self.typ().to_be_bytes());
        let class = CLASS_IN | if self.flush { FLUSH_BIT } else { 0 };
        out.extend_from_slice(&class.to_be_bytes());
        out.extend_from_slice(&self.ttl.to_be_bytes());
        let mut rd = Vec::new();
        match &self.data {
            Data::Ptr(n) => n.write(&mut rd),
            Data::Srv { port, target } => {
                rd.extend_from_slice(&[0, 0, 0, 0]); // priority, weight
                rd.extend_from_slice(&port.to_be_bytes());
                target.write(&mut rd);
            }
            Data::Txt(list) => {
                for s in list {
                    let b = s.as_bytes();
                    let b = &b[..b.len().min(255)];
                    rd.push(b.len() as u8);
                    rd.extend_from_slice(b);
                }
            }
            Data::A(ip) => rd.extend_from_slice(&ip.octets()),
        }
        out.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        out.extend_from_slice(&rd);
    }
}

struct Question {
    name: Name,
    typ: u16,
    class: u16,
}

fn pack(id: u16, questions: &[Question], answers: &[Record], extra: &[Record]) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x8400u16.to_be_bytes()); // a response, authoritative
    out.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    out.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(extra.len() as u16).to_be_bytes());
    for q in questions {
        q.name.write(&mut out);
        out.extend_from_slice(&q.typ.to_be_bytes());
        out.extend_from_slice(&q.class.to_be_bytes());
    }
    for r in answers.iter().chain(extra) {
        r.write(&mut out);
    }
    out
}

impl Names {
    fn ptr(&self, ttl: u32) -> Record {
        Record { name: self.service.clone(), ttl, flush: false, data: Data::Ptr(self.instance.clone()) }
    }
    fn srv(&self, info: &Info, ttl: u32, flush: bool) -> Record {
        Record {
            name: self.instance.clone(),
            ttl,
            flush,
            data: Data::Srv { port: info.port, target: self.host.clone() },
        }
    }
    fn txt(&self, info: &Info, ttl: u32, flush: bool) -> Record {
        Record { name: self.instance.clone(), ttl, flush, data: Data::Txt(txt_record(info)) }
    }
    fn a(&self, ips: &[Ipv4Addr], ttl: u32, flush: bool) -> Vec<Record> {
        ips.iter().map(|ip| Record { name: self.host.clone(), ttl, flush, data: Data::A(*ip) }).collect()
    }
}

/// The unsolicited message saying this server is here, or, with a lifetime of zero, that it has gone.
pub fn announcement(info: &Info, ips: &[Ipv4Addr], goodbye: bool) -> Vec<u8> {
    let n = names_for(info);
    let (long, short) = if goodbye { (0, 0) } else { (TTL_LONG, TTL_SHORT) };
    let mut answers = vec![n.ptr(long), n.srv(info, short, true), n.txt(info, long, true)];
    answers.extend(n.a(ips, short, true));
    pack(0, &[], &answers, &[])
}

/// Reads the questions of a query. `None` for anything that is not an ordinary query.
fn parse_query(b: &[u8]) -> Option<(u16, Vec<Question>)> {
    if b.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([b[0], b[1]]);
    let flags = u16::from_be_bytes([b[2], b[3]]);
    if flags & 0x8000 != 0 || (flags >> 11) & 0xf != 0 {
        return None; // a response, or not a plain query
    }
    let count = usize::from(u16::from_be_bytes([b[4], b[5]]));
    let mut pos = 12;
    let mut qs = Vec::new();
    for _ in 0..count.min(64) {
        let (name, next) = read_name(b, pos)?;
        let typ = u16::from_be_bytes([*b.get(next)?, *b.get(next + 1)?]);
        let class = u16::from_be_bytes([*b.get(next + 2)?, *b.get(next + 3)?]);
        pos = next + 4;
        qs.push(Question { name, typ, class });
    }
    Some((id, qs))
}

/// Reads a name at `pos`; returns it and where the next field starts. A pointer may only go
/// backwards, which makes loops impossible.
fn read_name(b: &[u8], mut pos: usize) -> Option<(Name, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    let mut total = 0;
    loop {
        let len = *b.get(pos)?;
        match len & 0xc0 {
            0 => {
                if len == 0 {
                    return Some((Name(labels), end.unwrap_or(pos + 1)));
                }
                let l = b.get(pos + 1..pos + 1 + usize::from(len))?;
                total += l.len() + 1;
                if total > 255 {
                    return None;
                }
                labels.push(l.to_vec());
                pos += 1 + usize::from(len);
            }
            0xc0 => {
                let target = (usize::from(len & 0x3f) << 8) | usize::from(*b.get(pos + 1)?);
                if target >= pos {
                    return None;
                }
                end.get_or_insert(pos + 2);
                pos = target;
            }
            _ => return None,
        }
    }
}

/// Replies to one packet, if it asks about this server. The bool says the reply goes straight back
/// to the asker rather than to the group: when it asked for that, or when it isn't a full mDNS
/// client (its port isn't 5353), which the RFC calls a legacy query and answers in plain DNS style.
pub fn answer(packet: &[u8], src_port: u16, info: &Info, ips: &[Ipv4Addr]) -> Option<(Vec<u8>, bool)> {
    let (id, qs) = parse_query(packet)?;
    let n = names_for(info);
    let legacy = src_port != MDNS_PORT;
    let flush = !legacy;
    // The RFC's limit for a client that can't be told of changes.
    let (long, short) = if legacy { (10, 10) } else { (TTL_LONG, TTL_SHORT) };
    let mut answers: Vec<Record> = Vec::new();
    let mut extra: Vec<Record> = Vec::new();
    let mut asked: Vec<Question> = Vec::new();
    let mut seen: Vec<u16> = Vec::new();
    let mut add = |answers: &mut Vec<Record>, r: Record| {
        if !seen.contains(&r.typ()) {
            seen.push(r.typ());
            answers.push(r);
        }
    };
    let mut wants_direct = !qs.is_empty();
    for q in &qs {
        let class = q.class & !UNICAST_BIT;
        if class != CLASS_IN && class != CLASS_ANY {
            continue;
        }
        let hit = if q.name.same(&n.meta) && (q.typ == TYPE_PTR || q.typ == TYPE_ALL) {
            answers.push(Record { name: n.meta.clone(), ttl: long, flush: false, data: Data::Ptr(n.service.clone()) });
            true
        } else if q.name.same(&n.service) && (q.typ == TYPE_PTR || q.typ == TYPE_ALL) {
            add(&mut answers, n.ptr(long));
            extra.push(n.srv(info, short, flush));
            extra.push(n.txt(info, long, flush));
            extra.extend(n.a(ips, short, flush));
            true
        } else if q.name.same(&n.instance) && (q.typ == TYPE_SRV || q.typ == TYPE_ALL) {
            add(&mut answers, n.srv(info, short, flush));
            extra.extend(n.a(ips, short, flush));
            true
        } else if q.name.same(&n.instance) && q.typ == TYPE_TXT {
            add(&mut answers, n.txt(info, long, flush));
            true
        } else if q.name.same(&n.host) && (q.typ == TYPE_A || q.typ == TYPE_ALL) {
            answers.extend(n.a(ips, short, flush));
            true
        } else {
            false
        };
        if hit {
            asked.push(Question { name: q.name.clone(), typ: q.typ, class });
            if q.class & UNICAST_BIT == 0 {
                wants_direct = false;
            }
        }
    }
    if answers.is_empty() {
        return None;
    }
    let reply = if legacy { pack(id, &asked, &answers, &extra) } else { pack(0, &[], &answers, &extra) };
    Some((reply, legacy || wants_direct))
}

/// A response parsed just enough for tests and for `ask`-style clients.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_read {
    use super::*;

    /// One record read back: name text, type, class, ttl, and the raw data start.
    #[derive(Debug)]
    pub struct Rec {
        pub name: String,
        pub typ: u16,
        pub class: u16,
        pub ttl: u32,
        pub data: Vec<u8>,
        pub rdata_at: usize,
    }

    pub struct Msg {
        pub id: u16,
        pub flags: u16,
        pub questions: usize,
        pub answers: Vec<Rec>,
        pub additionals: Vec<Rec>,
        pub packet: Vec<u8>,
    }

    pub fn parse(b: &[u8]) -> Msg {
        let id = u16::from_be_bytes([b[0], b[1]]);
        let flags = u16::from_be_bytes([b[2], b[3]]);
        let (qd, an, ar) =
            (u16::from_be_bytes([b[4], b[5]]), u16::from_be_bytes([b[6], b[7]]), u16::from_be_bytes([b[10], b[11]]));
        let mut pos = 12;
        for _ in 0..qd {
            let (_, n) = read_name(b, pos).unwrap();
            pos = n + 4;
        }
        let read = |count: u16, pos: &mut usize| {
            let mut v = Vec::new();
            for _ in 0..count {
                let (name, n) = read_name(b, *pos).unwrap();
                let typ = u16::from_be_bytes([b[n], b[n + 1]]);
                let class = u16::from_be_bytes([b[n + 2], b[n + 3]]);
                let ttl = u32::from_be_bytes([b[n + 4], b[n + 5], b[n + 6], b[n + 7]]);
                let len = usize::from(u16::from_be_bytes([b[n + 8], b[n + 9]]));
                v.push(Rec {
                    name: name.text(),
                    typ,
                    class,
                    ttl,
                    data: b[n + 10..n + 10 + len].to_vec(),
                    rdata_at: n + 10,
                });
                *pos = n + 10 + len;
            }
            v
        };
        let answers = read(an, &mut pos);
        let _ = read(u16::from_be_bytes([b[8], b[9]]), &mut pos);
        let additionals = read(ar, &mut pos);
        Msg { id, flags, questions: usize::from(qd), answers, additionals, packet: b.to_vec() }
    }

    pub fn name_at(m: &Msg, r: &Rec, skip: usize) -> String {
        read_name(&m.packet, r.rdata_at + skip).unwrap().0.text()
    }

    pub fn query(id: u16, name: &str, typ: u16, class: u16) -> Vec<u8> {
        let mut out = vec![];
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        Name::parse(name).write(&mut out);
        out.extend_from_slice(&typ.to_be_bytes());
        out.extend_from_slice(&class.to_be_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{test_read::*, *};

    fn info() -> Info {
        Info {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "Home.Server".into(),
            version: "0.5.0".into(),
            api: 1,
            port: 9797,
            tls: false,
        }
    }

    fn ips() -> Vec<Ipv4Addr> {
        vec![Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(10, 0, 0, 5)]
    }

    const PTR: &str = "_wittymedia._tcp.local.";

    fn txt_of(r: &Rec) -> String {
        let mut out = Vec::new();
        let mut d = &r.data[..];
        while let Some((&n, rest)) = d.split_first() {
            out.push(String::from_utf8_lossy(&rest[..usize::from(n)]).into_owned());
            d = &rest[usize::from(n)..];
        }
        out.join(" ")
    }

    #[test]
    fn browsing_finds_the_server() {
        let (b, unicast) = answer(&query(0, PTR, TYPE_PTR, CLASS_IN), MDNS_PORT, &info(), &ips()).unwrap();
        assert!(!unicast);
        let m = parse(&b);
        assert_eq!(m.flags, 0x8400, "an authoritative response");
        assert_eq!(m.answers.len(), 1);
        assert_eq!(m.answers[0].typ, TYPE_PTR);
        assert!(name_at(&m, &m.answers[0], 0).starts_with("Home Server (0123)._wittymedia._tcp.local"));
        let srv = m.additionals.iter().find(|r| r.typ == TYPE_SRV).unwrap();
        assert_eq!(u16::from_be_bytes([srv.data[4], srv.data[5]]), 9797);
        assert_eq!(name_at(&m, srv, 6), "wms-01234567.local.");
        let txt = m.additionals.iter().find(|r| r.typ == TYPE_TXT).unwrap();
        assert_eq!(txt_of(txt), format!("id={} name=Home.Server v=0.5.0 api=1 tls=0", info().id));
        let a: Vec<String> = m
            .additionals
            .iter()
            .filter(|r| r.typ == TYPE_A)
            .map(|r| Ipv4Addr::new(r.data[0], r.data[1], r.data[2], r.data[3]).to_string())
            .collect();
        assert_eq!(a, ["192.168.1.20", "10.0.0.5"]);
        assert!(m.additionals.iter().all(|r| r.class & FLUSH_BIT != 0), "marked as unique");
    }

    #[test]
    fn announces_nothing_else() {
        let keys: Vec<String> =
            txt_record(&info()).iter().map(|kv| kv.split('=').next().unwrap().to_string()).collect();
        assert_eq!(keys, ["id", "name", "v", "api", "tls"]);
        let mut tls = info();
        tls.tls = true;
        assert!(txt_record(&tls).contains(&"tls=1".to_string()));
    }

    #[test]
    fn other_questions_get_no_answer() {
        for (name, q) in [
            ("someone else's service", query(0, "_ipp._tcp.local.", TYPE_PTR, CLASS_IN)),
            ("wrong class", query(0, PTR, TYPE_PTR, 3)),
            ("nonsense", b"this is not a DNS message at all".to_vec()),
            ("empty", vec![]),
        ] {
            assert!(answer(&q, MDNS_PORT, &info(), &ips()).is_none(), "{name}");
        }
        // A response is never answered, or two servers would talk forever.
        let resp = answer(&query(0, PTR, TYPE_PTR, CLASS_IN), MDNS_PORT, &info(), &ips()).unwrap().0;
        for (name, b) in [
            ("an answer", resp),
            ("its announcement", announcement(&info(), &ips(), false)),
            ("its goodbye", announcement(&info(), &ips(), true)),
        ] {
            assert!(answer(&b, MDNS_PORT, &info(), &ips()).is_none(), "answered {name}");
        }
    }

    #[test]
    fn legacy_and_direct_queries() {
        let (b, unicast) = answer(&query(77, PTR, TYPE_PTR, CLASS_IN), 50123, &info(), &ips()).unwrap();
        let m = parse(&b);
        assert!(unicast && m.id == 77 && m.questions == 1 && m.answers[0].ttl == 10);
        assert!(
            m.additionals.iter().all(|r| r.class & FLUSH_BIT == 0),
            "legacy answers must not set the cache flush bit"
        );
        assert!(
            answer(&query(0, PTR, TYPE_PTR, CLASS_IN | UNICAST_BIT), MDNS_PORT, &info(), &ips()).unwrap().1,
            "a QU question is answered directly"
        );
        for (name, typ, n) in [
            ("Home Server (0123)._wittymedia._tcp.local.", TYPE_SRV, 1),
            ("HOME SERVER (0123)._WITTYMEDIA._TCP.LOCAL.", TYPE_TXT, 1),
            ("wms-01234567.local.", TYPE_A, 2),
            ("_services._dns-sd._udp.local.", TYPE_PTR, 1),
        ] {
            let (b, _) = answer(&query(0, name, typ, CLASS_IN), MDNS_PORT, &info(), &ips())
                .unwrap_or_else(|| panic!("{name}: no answer"));
            assert_eq!(parse(&b).answers.len(), n, "{name}");
        }
    }

    #[test]
    fn announcement_and_goodbye() {
        let m = parse(&announcement(&info(), &ips(), false));
        assert_eq!(m.answers.len(), 5);
        assert!(m.answers.iter().all(|r| r.ttl > 0));
        assert!(
            parse(&announcement(&info(), &ips(), true)).answers.iter().all(|r| r.ttl == 0),
            "a goodbye has no lifetime"
        );
    }

    #[test]
    fn strange_names_still_work() {
        for name in ["", "...", "Björn's", &"é".repeat(100), "a\u{0}b\nc", &"x".repeat(300)] {
            let i = Info { name: name.to_string(), ..info() };
            let label = instance_label(&i);
            assert!(label.len() <= 63 && !label.contains('.'), "{name:?} gave {label:?}");
            parse(&announcement(&i, &ips(), false));
            let (b, _) = answer(&query(0, PTR, TYPE_PTR, CLASS_IN), MDNS_PORT, &i, &ips()).unwrap();
            parse(&b);
        }
    }

    #[test]
    fn hostile_packets_are_ignored() {
        let good = query(0, PTR, TYPE_PTR, CLASS_IN);
        for n in 0..good.len() {
            let _ = answer(&good[..n], MDNS_PORT, &info(), &ips());
        }
        // A name that points at itself, and one that points forward.
        let mut selfref = good[..12].to_vec();
        selfref.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1]);
        assert!(answer(&selfref, MDNS_PORT, &info(), &ips()).is_none());
        let mut fwd = good[..12].to_vec();
        fwd.extend_from_slice(&[0xc0, 40, 0, 12, 0, 1]);
        assert!(answer(&fwd, MDNS_PORT, &info(), &ips()).is_none());
        // Pseudo-random garbage with a plausible header.
        let mut x = 0x2545f491u32;
        for _ in 0..2000 {
            let mut p = vec![0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0];
            for _ in 0..40 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                p.push(x as u8);
            }
            let _ = answer(&p, MDNS_PORT, &info(), &ips());
        }
    }
}
