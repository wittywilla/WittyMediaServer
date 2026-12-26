// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a podcast's feed. A feed is anybody's text: what isn't understood is left out, and nothing in it is trusted
//! to be short, few or a web address.

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};
use wms_metadata::text::{clean_text, is_wiki_code, plain};

/// The most episodes taken from one feed.
const MOST: usize = 5000;
/// The longest name and description kept, in characters.
const NAME: usize = 300;
const WORDS: usize = 20_000;
/// How deep a feed's elements go before it is no feed.
const DEEPEST: usize = 64;

/// What a feed says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PodcastFeed {
    /// The podcast's name.
    pub title: String,
    /// Who makes it.
    pub author: String,
    /// What it is about, without markup.
    pub description: String,
    /// The address of its picture.
    pub image: Option<String>,
    /// Its episodes, in the feed's order (the newest first, as a rule).
    pub episodes: Vec<FeedEpisode>,
}

/// An episode as its feed has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedEpisode {
    /// What the feed knows it by; its address when it has no name for it.
    pub guid: String,
    /// Its name.
    pub title: String,
    /// What it is about, without markup.
    pub overview: String,
    /// The day it came out, as 2026-12-25.
    pub released: Option<String>,
    /// How long it is.
    pub runtime_ms: Option<i64>,
    /// Its number, and its season's.
    pub number: Option<i64>,
    /// The season it is in.
    pub season: Option<i64>,
    /// Marked as not for children.
    pub explicit: bool,
    /// The address of its sound.
    pub url: String,
    /// What the feed says the sound is.
    pub mime: String,
    /// How many bytes the feed says it has. 0: it doesn't say.
    pub size: i64,
}

/// An address when it is one on the web: a feed must not point the server at a file of its own.
fn web(address: &str) -> Option<String> {
    let address = address.trim();
    let uri: http::Uri = address.parse().ok()?;
    let good = matches!(uri.scheme_str(), Some("http" | "https")) && uri.host().is_some() && address.len() <= 4000;
    good.then(|| address.to_owned())
}

/// `1:02:03`, `62:03` or `3723`, in milliseconds.
fn length(said: &str) -> Option<i64> {
    let mut seconds = 0f64;
    for part in said.trim().split(':') {
        let part: f64 = part.trim().parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)?;
        seconds = seconds * 60.0 + part;
    }
    (seconds > 0.0 && seconds < 7.0 * 86_400.0).then_some((seconds * 1000.0) as i64)
}

fn in_utc(at: jiff::Timestamp) -> Option<String> {
    Some(at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date().to_string())
}

/// The day of `Tue, 02 Jan 2024 15:04:05 GMT`, or of a date written as computers do.
fn day(said: &str) -> Option<String> {
    let said = said.trim();
    if let Ok(at) = jiff::fmt::rfc2822::DateTimeParser::new().relaxed_weekday(true).parse_timestamp(said) {
        return in_utc(at);
    }
    if let Ok(at) = said.parse::<jiff::Timestamp>() {
        return in_utc(at);
    }
    // A time zone nobody knows doesn't hide the day.
    let mut parts = said.split_whitespace().skip_while(|p| !p.starts_with(|c: char| c.is_ascii_digit()));
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let month = months.iter().position(|known| m.to_lowercase().starts_with(known))? + 1;
    let date = jiff::civil::Date::new(y.parse().ok()?, i8::try_from(month).ok()?, d.parse().ok()?).ok()?;
    Some(date.to_string())
}

fn whole(said: &str) -> Option<i64> {
    said.trim().parse().ok().filter(|n| (0..100_000).contains(n))
}

/// The text of a feed: UTF-8 unless it says it is one of the two old western ones.
fn text_of(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_owned();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_lowercase();
    if head.contains("iso-8859-1") || head.contains("windows-1252") {
        return bytes.iter().map(|b| char::from(*b)).collect();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// What is being read: the channel's own fields and pictures, and the episode it is in.
#[derive(Default)]
struct Reading {
    feed: PodcastFeed,
    /// Picture of the podcast world's own field, which is the larger one as a rule.
    large: Option<String>,
    small: Option<String>,
    summary: String,
    now: Option<(FeedEpisode, String)>,
}

impl Reading {
    /// An element that says what it says in its attributes.
    fn opened(&mut self, name: &str, e: &BytesStart<'_>) {
        let attribute = |wanted: &str| {
            let found = e.attributes().flatten().find(|a| a.key.as_ref() == wanted)?;
            Some(found.normalized_value(XmlVersion::Implicit1_0).ok()?.into_owned())
        };
        match (name, &mut self.now) {
            ("item", now @ None) => *now = Some(Default::default()),
            ("enclosure", Some((episode, _))) if episode.url.is_empty() => {
                episode.url = attribute("url").and_then(|u| web(&u)).unwrap_or_default();
                episode.mime = clean_text(&attribute("type").unwrap_or_default().to_lowercase(), 100, false);
                episode.size = attribute("length").and_then(|n| n.trim().parse().ok()).filter(|n| *n > 0).unwrap_or(0);
            }
            ("itunes:image", None) if self.large.is_none() => {
                self.large = attribute("href").and_then(|u| web(&u));
            }
            _ => {}
        }
    }

    /// An element's words, once it ends. `inside` is what it was in.
    fn closed(&mut self, name: &str, inside: &str, words: &str) {
        let short = || clean_text(&plain(words), NAME, false);
        if name == "item" {
            if let Some((mut episode, summary)) = self.now.take()
                && !episode.url.is_empty()
                && self.feed.episodes.len() < MOST
            {
                if episode.guid.is_empty() {
                    episode.guid.clone_from(&episode.url);
                }
                if !summary.is_empty() {
                    episode.overview = summary;
                }
                if episode.title.is_empty() {
                    episode.title = episode.released.clone().unwrap_or_else(|| "Episode".into());
                }
                self.feed.episodes.push(episode);
            }
            return;
        }
        // A description with wiki code in it is left out; the feed's other one, when it has one, is used.
        let described =
            || Some(clean_text(&plain(words), WORDS, true)).filter(|w| !is_wiki_code(w)).unwrap_or_default();
        match (inside, &mut self.now) {
            ("item", Some((episode, summary))) => match name {
                "title" => episode.title = short(),
                "guid" => episode.guid = clean_text(words, 1000, false),
                "pubDate" => episode.released = day(words),
                "description" => episode.overview = described(),
                "itunes:summary" => *summary = described(),
                "itunes:duration" => episode.runtime_ms = length(words),
                "itunes:episode" => episode.number = whole(words),
                "itunes:season" => episode.season = whole(words),
                "itunes:explicit" => {
                    let said = words.trim().to_lowercase();
                    episode.explicit = matches!(said.as_str(), "true" | "yes" | "explicit");
                }
                _ => {}
            },
            ("channel", None) => match name {
                "title" => self.feed.title = short(),
                "itunes:author" => self.feed.author = short(),
                "description" => self.feed.description = described(),
                "itunes:summary" => self.summary = described(),
                _ => {}
            },
            ("image", None) if name == "url" && self.small.is_none() => self.small = web(words),
            _ => {}
        }
    }
}

/// Reads a feed. None when it is no podcast's.
pub fn read(bytes: &[u8]) -> Option<PodcastFeed> {
    let text = text_of(bytes);
    let mut reader = Reader::from_str(&text);
    // One element that isn't closed as it should be doesn't hide the episodes.
    reader.config_mut().check_end_names = false;
    let mut at = Reading::default();
    let (mut path, mut words): (Vec<String>, String) = Default::default();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_owned();
                at.opened(&name, &e);
                if path.len() >= DEEPEST {
                    return None;
                }
                path.push(name);
                words.clear();
            }
            Ok(Event::Empty(e)) => at.opened(e.name().as_ref(), &e),
            Ok(Event::Text(t)) => words.push_str(t.as_ref()),
            Ok(Event::CData(t)) => words.push_str(t.as_ref()),
            Ok(Event::GeneralRef(r)) => match (r.resolve_char_ref(), r.as_ref()) {
                (Ok(Some(c)), _) => words.push(c),
                (_, name) => match quick_xml::escape::resolve_predefined_entity(name) {
                    Some(known) => words.push_str(known),
                    // Left as it is for the reader of markup, who knows more names.
                    None => words.push_str(&format!("&{name};")),
                },
            },
            Ok(Event::End(_)) => {
                let name = path.pop().unwrap_or_default();
                at.closed(&name, path.last().map_or("", String::as_str), &words);
                words.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let mut feed = at.feed;
    if feed.title.is_empty() {
        return None;
    }
    if feed.description.is_empty() {
        feed.description = at.summary;
    }
    feed.image = at.large.or(at.small);
    Some(feed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel>
 <title>Made &amp; Up</title><itunes:author>Nobody</itunes:author>
 <description><![CDATA[<p>All <b>invented</b>.</p>]]></description>
 <image><url>https://pictures.example/small.png</url><title>Not the name</title></image>
 <itunes:image href="https://pictures.example/large.png"/>
 <item><title>Two</title><guid>two</guid><pubDate>Tue, 02 Jan 2024 23:30:00 -0500</pubDate>
  <itunes:duration>1:02:03</itunes:duration><itunes:episode>2</itunes:episode><itunes:season>1</itunes:season>
  <itunes:explicit>yes</itunes:explicit>
  <enclosure url="https://sound.example/two.mp3?a=1&amp;b=2" type="audio/mpeg" length="1234"/></item>
 <item><title>One</title><pubDate>1 Jan 2024 10:00:00 XYZ</pubDate>
  <enclosure url="http://sound.example/one.m4a" type="audio/x-m4a"/></item>
 <item><title>A file of the server</title><enclosure url="file:///etc/hosts" type="audio/mpeg"/></item>
 <item><title>Nothing to hear</title></item>
</channel></rss>"#;

    #[test]
    fn a_feed_is_read_and_only_what_is_on_the_web_is_taken() {
        let feed = read(FEED.as_bytes()).expect("the feed");
        assert_eq!((feed.title.as_str(), feed.author.as_str()), ("Made & Up", "Nobody"));
        assert_eq!(feed.description, "All invented.");
        assert_eq!(feed.image.as_deref(), Some("https://pictures.example/large.png"));
        let [two, one] = &feed.episodes[..] else { panic!("{:?}", feed.episodes) };
        assert_eq!((two.guid.as_str(), two.url.as_str()), ("two", "https://sound.example/two.mp3?a=1&b=2"));
        assert_eq!((two.released.as_deref(), two.runtime_ms), (Some("2024-01-03"), Some(3_723_000)));
        assert_eq!((two.number, two.season, two.explicit, two.size), (Some(2), Some(1), true, 1234));
        assert_eq!((one.guid.as_str(), one.released.as_deref()), ("http://sound.example/one.m4a", Some("2024-01-01")));
        assert!(!one.explicit && one.runtime_ms.is_none());
    }

    #[test]
    fn a_page_or_nonsense_is_no_feed() {
        for text in ["", "hello", "<html><head><title>A page</title></head></html>", "<rss><channel></channel></rss>"] {
            assert!(read(text.as_bytes()).is_none(), "{text}");
        }
        assert!(read("<a>".repeat(100_000).as_bytes()).is_none());
        assert_eq!(length("soon"), None);
        assert_eq!(length("62:03"), Some(3_723_000));
        assert_eq!(day("yesterday"), None);
    }
}
