// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logos of studios, networks and streaming services. Anyone signed in sees them; an administrator agrees to
//! downloads and changes them.

use axum::response::{IntoResponse, Response};
use http::header;
use wms_api::{Outcome, Problem, rt::Upload, server::LogosApi};
use wms_pictures::logos::{self as logo, HttpReply, HttpRequest, LogoError, Transport};

use super::*;
use crate::{App, Caller};

/// Where logos are downloaded from, in words, and the page that says what may be done with them.
const SOURCE: &str = "Wikidata and Wikimedia Commons";
const SOURCE_URL: &str = "https://commons.wikimedia.org/wiki/Commons:Licensing";

/// A logo's error, as the contract says it.
fn problem(error: LogoError) -> Problem {
    let words = error.to_string();
    match error {
        LogoError::NotAgreed => {
            Problem::new(StatusCode::CONFLICT, "logos_not_agreed", "Logos aren't turned on").detail(words)
        }
        LogoError::NotFound => Problem::new(StatusCode::NOT_FOUND, "not_found", "There's no such logo").detail(words),
        LogoError::Invalid(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(words)
        }
        LogoError::Source(_) => {
            Problem::new(StatusCode::BAD_GATEWAY, "logo_source", "The logo source didn't help").detail(words)
        }
        LogoError::Store(_) | LogoError::Io(_) => Problem::internal(&words),
    }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

pub(super) fn logo_of(g: logo::Logo) -> Logo {
    Logo {
        id: g.id.to_string(),
        kind: same(&g.kind.as_str()).unwrap_or(LogoKind::Unknown),
        name: g.name,
        status: same(&g.status.as_str()).unwrap_or(LogoStatus::Unknown),
        has: g.has,
        version: g.version,
        opaque: g.opaque,
        draw: same(&if g.draw == logo::Draw::Auto { "auto" } else { g.draw.as_str() }),
        cut: Some(i32::from(g.cut)),
        own: (!g.own.is_empty()).then(|| g.own.iter().filter_map(same).collect()),
        source: some(g.source),
        source_url: some(g.source_url),
        license: some(g.license),
        license_url: some(g.license_url),
        credit: some(g.credit),
    }
}

fn candidate(c: logo::LogoCandidate) -> LogoCandidate {
    LogoCandidate {
        source: c.source,
        source_id: c.source_id,
        name: c.name,
        note: some(c.note),
        image_url: c.image_url,
        page_url: c.page_url,
        license: c.license,
        license_url: some(c.license_url),
        credit: some(c.credit),
        exact: c.exact,
    }
}

/// The id of a logo from an address. One that isn't a number is a logo nobody has.
fn id_of(text: &str) -> Result<i64, Problem> {
    number(text)
}

/// A picture that is a file of the service's, as an answer.
fn picture(bytes: Vec<u8>, kind: &'static str) -> Response {
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, http::HeaderValue::from_static(kind));
    // A logo changes when an administrator says so, and apps ask again by its version.
    headers.insert(header::CACHE_CONTROL, http::HeaderValue::from_static("private, max-age=300"));
    response
}

impl App {
    async fn logo(&self, id: &str) -> Result<logo::Logo, Problem> {
        self.logos.by_id(id_of(id)?).await.map_err(problem)
    }

    async fn logo_service(&self, counts: bool) -> Result<LogoService, Problem> {
        let consent = self.logos.consent().await.map_err(problem)?;
        let counts = if counts {
            let mut found = LogoCounts { pending: 0, found: 0, none: 0, text: 0 };
            for (status, n) in self.logos.counts().await.map_err(problem)? {
                let n = i64::try_from(n).unwrap_or(i64::MAX);
                match status {
                    logo::LogoStatus::Pending => found.pending = n,
                    logo::LogoStatus::Found => found.found = n,
                    logo::LogoStatus::None => found.none = n,
                    logo::LogoStatus::Text => found.text = n,
                }
            }
            Some(found)
        } else {
            None
        };
        Ok(LogoService {
            consent: match consent {
                logo::Consent::Yes => LogoConsent::Yes,
                logo::Consent::No => LogoConsent::No,
                logo::Consent::Unasked => LogoConsent::Unasked,
            },
            source: SOURCE.into(),
            source_url: SOURCE_URL.into(),
            counts,
        })
    }
}

impl LogosApi for App {
    async fn get_logo_service(&self, caller: Caller) -> Outcome<LogoService> {
        Ok(self.logo_service(caller.viewer()?.is_admin()).await?.into())
    }

    async fn set_logo_consent(&self, _: Caller, body: LogoConsentInput) -> Outcome<LogoService> {
        let remove = body.remove_downloaded.unwrap_or(false);
        self.logos.set_consent(body.accepted, remove).await.map_err(problem)?;
        Ok(self.logo_service(true).await?.into())
    }

    async fn lookup_logos(&self, caller: Caller, body: LogoLookup) -> Outcome<LogoList> {
        let refs: Vec<logo::LogoRef> = body
            .logos
            .into_iter()
            .map(|r| logo::LogoRef { kind: same(&r.kind).unwrap_or_default(), name: r.name })
            .collect();
        // A name comes from a page, and looking it up asks the internet, so only an administrator's page adds one.
        let found = self.logos.lookup(&refs, caller.viewer()?.is_admin()).await.map_err(problem)?;
        Ok(LogoList { logos: found.into_iter().map(logo_of).collect() }.into())
    }

    async fn get_logo_credits(&self, caller: Caller) -> Outcome<LogoCredits> {
        // Channels with a picture of their own are listed once the channel brands are ported, so there are none yet.
        let mut logos = self.logos.credits().await.map_err(problem)?;
        let viewer = caller.viewer()?;
        if !viewer.limits.is_none() {
            // An account with limits is credited the studios and networks of what it may see, not of everything here.
            let seen = self.library.visible_brands(viewer).await.map_err(library_problem)?;
            logos.retain(|g| {
                !matches!(g.kind, logo::LogoKind::Studio | logo::LogoKind::Network)
                    || seen.contains(&(g.kind.as_str().to_owned(), logo::brand_key(&g.name)))
            });
        }
        Ok(LogoCredits { logos: logos.into_iter().map(logo_of).collect(), channels: Vec::new() }.into())
    }

    async fn list_logos(&self, _: Caller, query: ListLogosQuery) -> Outcome<LogoPage> {
        let kind = query.kind.map(|k| same::<_, String>(&k).and_then(|w| logo::LogoKind::parse(&w))).map(|k| {
            k.ok_or_else(|| {
                Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                    .detail("That isn't a kind of logo.")
            })
        });
        let kind = kind.transpose()?;
        let limit = query.limit.and_then(|l| usize::try_from(l).ok()).unwrap_or(100);
        let offset = query.offset.and_then(|o| usize::try_from(o).ok()).unwrap_or(0);
        let (found, total) =
            self.logos.list(kind, query.q.as_deref().unwrap_or_default(), limit, offset).await.map_err(problem)?;
        Ok(LogoPage {
            logos: found.into_iter().map(logo_of).collect(),
            total: i64::try_from(total).unwrap_or(i64::MAX),
        }
        .into())
    }

    async fn get_logo_preview(&self, _: Caller, query: GetLogoPreviewQuery) -> Outcome<Response> {
        if !logo::is_logo_preview(&query.src) {
            return Err(Problem::new(
                StatusCode::BAD_REQUEST,
                "invalid",
                "That didn't work. Reload the page and try again.",
            )
            .detail("That isn't a logo address.")
            .field("/src"));
        }
        if self.logos.consent().await.map_err(problem)? != logo::Consent::Yes {
            return Err(problem(LogoError::NotAgreed));
        }
        // Fetched here, so a browser never talks to the source, and written again from its pixels.
        let asked = HttpRequest { url: query.src, user_agent: "WittyMediaServer", max_bytes: logo::MAX_LOGO_BYTES + 1 };
        let HttpReply { status, body } = self.internet.get(asked).await.map_err(|e| problem(LogoError::Source(e.0)))?;
        if status != 200 || body.len() > logo::MAX_LOGO_BYTES {
            return Err(problem(LogoError::Source("the source has no such picture".into())));
        }
        let (clean, ext) = wms_pictures::clean_picture(&body).map_err(|e| problem(LogoError::Source(e.to_string())))?;
        Ok(picture(clean, if ext == ".png" { "image/png" } else { "image/jpeg" }).into())
    }

    async fn get_logo(&self, _: Caller, logo_id: String) -> Outcome<Logo> {
        Ok(logo_of(self.logos.get(id_of(&logo_id)?).await.map_err(problem)?).into())
    }

    async fn change_logo(&self, _: Caller, logo_id: String, body: LogoChange) -> Outcome<Logo> {
        let g = self.logo(&logo_id).await?;
        let changed = if let Some(from) = body.copy_from.as_deref() {
            self.logos.copy_from(&g, id_of(from)?).await
        } else if let Some(source_id) = body.source_id.as_deref().filter(|s| !s.is_empty()) {
            self.logos.pick(&g, body.q.as_deref().unwrap_or_default(), source_id).await
        } else {
            let status = body.status.and_then(|s| same::<_, String>(&s)).and_then(|w| logo::LogoStatus::parse(&w));
            let status = status.ok_or_else(|| {
                problem(LogoError::Invalid("say a sourceId, a copyFrom or a status (text or pending)".into()))
            })?;
            self.logos.set_status(&g, status).await
        };
        Ok(logo_of(changed.map_err(problem)?).into())
    }

    async fn get_logo_image(&self, _: Caller, logo_id: String, query: GetLogoImageQuery) -> Outcome<Response> {
        let nothing =
            || Problem::new(StatusCode::NOT_FOUND, "not_found", "There's no logo").detail("It has no picture.");
        let g = self.logo(&logo_id).await.map_err(|_| nothing())?;
        let variant = query.variant.map_or("white", LogoVariant::as_str);
        let path = self.logos.image_path(&g, variant).ok_or_else(nothing)?;
        let bytes = tokio::fs::read(path).await.map_err(|_| nothing())?;
        Ok(picture(bytes, "image/png").into())
    }

    async fn list_logo_candidates(
        &self,
        _: Caller,
        logo_id: String,
        query: ListLogoCandidatesQuery,
    ) -> Outcome<LogoCandidates> {
        let g = self.logo(&logo_id).await?;
        let found = self.logos.candidates(&g, query.q.as_deref().unwrap_or_default()).await.map_err(problem)?;
        let downloaded = self.logos.downloaded(g.kind, g.id).await.map_err(problem)?;
        Ok(LogoCandidates {
            candidates: found.into_iter().map(candidate).collect(),
            downloaded: downloaded.into_iter().map(logo_of).collect(),
        }
        .into())
    }

    async fn upload_logo(&self, _: Caller, logo_id: String, body: Upload) -> Outcome<Logo> {
        let g = self.logo(&logo_id).await?;
        Ok(logo_of(self.logos.upload(&g, body.all().await?.to_vec()).await.map_err(problem)?).into())
    }

    async fn set_logo_drawing(&self, _: Caller, logo_id: String, body: LogoDrawing) -> Outcome<Logo> {
        let g = self.logo(&logo_id).await?;
        let draw = if body.draw == LogoDraw::Auto { "" } else { body.draw.as_str() };
        let cut = i64::from(body.cut.unwrap_or(0));
        Ok(logo_of(self.logos.set_drawing(&g, draw, cut).await.map_err(problem)?).into())
    }

    async fn upload_own_logo_variant(
        &self,
        _: Caller,
        logo_id: String,
        variant: String,
        body: Upload,
    ) -> Outcome<Logo> {
        let g = self.logo(&logo_id).await?;
        Ok(logo_of(self.logos.set_own_variant(&g, &variant, body.all().await?.to_vec()).await.map_err(problem)?).into())
    }

    async fn remove_own_logo_variant(&self, _: Caller, logo_id: String, variant: String) -> Outcome<Logo> {
        let g = self.logo(&logo_id).await?;
        Ok(logo_of(self.logos.remove_own_variant(&g, &variant).await.map_err(problem)?).into())
    }
}
