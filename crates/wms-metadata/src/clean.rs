// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Everything a metadata service sends is treated as hostile and cleaned (LIB-042): titles up
//! to 300 characters, plot up to 20,000 characters without markup, ratings 0 to 10, years 1800
//! to 3000, pictures only as web addresses, at most 60 pictures a field. A service cannot point
//! the server at a local file through a picture.

use crate::matching::source_url;
use crate::model::{Candidate, Details};
use crate::text::{clean_list, clean_text, clip, is_wiki_code, plain, web_url};

/// The most pictures one list may hold.
pub const MAX_PICTURES: usize = 60;

/// The most names in other languages kept of one title, and the longest of them, in characters.
const MOST_TITLES: usize = 100;
const MAX_TITLE: usize = 200;

fn web_only(l: &[String]) -> Vec<String> {
    l.iter().map(|u| web_url(u)).filter(|u| !u.is_empty()).take(MAX_PICTURES).collect()
}

/// Bounds and tidies what a source said about one title.
pub fn clean_details(mut d: Details) -> Details {
    d.title = clean_text(&plain(&d.title), 300, false);
    d.titles = std::mem::take(&mut d.titles)
        .into_iter()
        .map(|(tag, title)| (tag, clean_text(&plain(&title), MAX_TITLE + 1, false)))
        .filter(|(tag, title)| tag.len() <= 35 && !title.is_empty() && title.chars().count() <= MAX_TITLE)
        .take(MOST_TITLES)
        .collect();
    d.overview = clean_text(&plain(&d.overview), 20000, true);
    d.tagline = clean_text(&plain(&d.tagline), 500, false);
    if is_wiki_code(&d.overview) {
        d.overview.clear();
        d.refused_overview = true;
    }
    if is_wiki_code(&d.tagline) {
        d.tagline.clear();
    }
    d.genres = clean_list(&d.genres, 30, 60);
    d.studios = clean_list(&d.studios, 12, 120);
    d.network = clean_text(&d.network, 120, false);
    d.director = clean_text(&d.director, 300, false);
    d.series = clean_text(&d.series, 120, false);
    d.status = clean_text(&d.status, 40, false);
    d.content_rating = clean_text(&d.content_rating, 20, false);
    if d.rating.is_some_and(|r| !(0.0..=10.0).contains(&r)) {
        d.rating = None;
    }
    if d.year.is_some_and(|y| !(1800..=3000).contains(&y)) {
        d.year = None;
    }
    d.poster = web_url(&d.poster);
    d.backdrop = web_url(&d.backdrop);
    d.banner = web_url(&d.banner);
    d.logo = web_url(&d.logo);
    d.posters = web_only(&d.posters);
    d.backdrops = web_only(&d.backdrops);
    d.banners = web_only(&d.banners);
    d.logos = web_only(&d.logos);
    d.season_posters.retain(|_, u| !web_url(u).is_empty());
    d
}

/// Bounds and tidies one search result, and gives it its link when the service and id are known.
pub fn clean_candidate(c: &mut Candidate) {
    c.title = clean_text(&plain(&c.title), 300, false);
    if is_wiki_code(&c.overview) {
        c.overview.clear();
    }
    c.overview = clip(&clean_text(&plain(&c.overview), 600, false), 600);
    c.poster = web_url(&c.poster);
    if c.rating.is_some_and(|r| r <= 0.0 || r > 10.0) {
        c.rating = None;
    }
    if c.year.is_some_and(|y| !(1800..=3000).contains(&y)) {
        c.year = None;
    }
    c.url = source_url(&c.source, &c.id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;

    #[test]
    fn hostile_details_are_cleaned() {
        let d = clean_details(Details {
            source: Some(Source::Tmdb),
            id: "1".into(),
            title: "<b>Bad</b>\u{0} Film\n".into(),
            overview: "x".repeat(50000),
            poster: "C:\\Windows\\win.ini".into(),
            backdrop: "file:///etc/passwd".into(),
            logo: "javascript:alert(1)".into(),
            banner: "https://ok.example/b.jpg".into(),
            genres: vec![String::new(); 500],
            posters: vec!["/etc/passwd".into(), "https://ok.example/p.jpg".into()],
            ..Default::default()
        });
        assert_eq!(d.title, "Bad Film");
        assert!(d.overview.chars().count() <= 20000);
        assert_eq!((d.poster.as_str(), d.backdrop.as_str(), d.logo.as_str()), ("", "", ""));
        assert!(!d.banner.is_empty());
        assert_eq!(d.posters, vec!["https://ok.example/p.jpg"]);
        assert!(d.genres.is_empty());
        let long = clean_details(Details { title: "t".repeat(400), ..Default::default() });
        assert_eq!(long.title.chars().count(), 300);
        let d = clean_details(Details { rating: Some(99.0), year: Some(12), ..Default::default() });
        assert_eq!((d.rating, d.year), (None, None));
        let d = clean_details(Details { rating: Some(0.0), year: Some(3000), ..Default::default() });
        assert_eq!((d.rating, d.year), (Some(0.0), Some(3000)));
    }

    #[test]
    fn at_most_sixty_pictures_a_field() {
        let many: Vec<String> = (0..200).map(|i| format!("https://ok.example/{i}.jpg")).collect();
        let d = clean_details(Details { posters: many, ..Default::default() });
        assert_eq!(d.posters.len(), 60);
    }

    #[test]
    fn candidates_are_cleaned_and_linked() {
        let mut c = Candidate::new(Source::Tmdb, "12", crate::model::Kind::Movie, "<i>Paper</i> Lantern");
        c.overview = "<p>Long.</p>".repeat(500);
        c.poster = "file:///x".into();
        c.rating = Some(0.0);
        clean_candidate(&mut c);
        assert_eq!(c.title, "Paper Lantern");
        assert!(c.overview.chars().count() <= 600);
        assert_eq!(c.poster, "");
        assert_eq!(c.rating, None);
        assert_eq!(c.url, "https://www.themoviedb.org/movie/12");
        let mut a = Candidate::new(Source::Agent("mine".into()), "1", crate::model::Kind::Movie, "X");
        clean_candidate(&mut a);
        assert_eq!(a.url, "");
    }
}
