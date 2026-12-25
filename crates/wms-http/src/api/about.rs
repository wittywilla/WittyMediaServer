// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What this server says about itself: legal notices, licences, and the formats it knows.

use witty_client_api::Invalid;
use wms_api::{Outcome, Problem, server::AboutApi};
use wms_diag::{legal, licenses};

use super::*;
use crate::{App, Caller};

impl App {
    pub(super) async fn owner_notice(&self) -> Result<OwnerNotice, Problem> {
        let (notice, contact) = self.core.owner_notice().await.map_err(problem)?;
        Ok(OwnerNotice { notice, contact })
    }
}

fn acknowledgement(kept: core::Acknowledged) -> LegalAcknowledgement {
    let ack = legal::Ack { version: kept.version, at: String::new() };
    LegalAcknowledgement {
        needed: ack.needed(),
        version: kept.version.into(),
        at: (kept.version > 0).then(|| when(kept.at)),
    }
}

/// The line above the Legal page for whoever reads another language, while a paragraph of it is still in English.
pub(super) fn in_english(words: &wms_words::Words) -> Option<String> {
    let mut all = legal::full().sections.iter().flat_map(|s| &s.body);
    let english = !words.is_english() && all.any(|p| words.say(p) == wms_words::plain(p));
    english.then(|| wms_words::plain(&words.say(legal::IN_ENGLISH)).into_owned())
}

impl AboutApi for App {
    async fn get_legal_notices(&self, caller: Caller) -> Outcome<LegalNotices> {
        let words = caller.words(&self.core);
        let say = |text: &str| wms_words::plain(&words.say(text)).into_owned();
        let short = legal::short();
        let notices = short.notices.iter().map(|(kind, n)| LegalNotice {
            kind: kind.clone(),
            text: say(&n.text),
            section: n.section.clone(),
        });
        Ok(LegalNotices {
            version: short.version.into(),
            ack_version: short.ack_version.into(),
            link_text: say(&short.link_text),
            ack: say(&short.ack),
            notices: notices.collect(),
            page: "/legal".into(),
            owner: self.owner_notice().await?,
        }
        .into())
    }

    async fn get_legal(&self, caller: Caller) -> Outcome<LegalText> {
        let words = caller.words(&self.core);
        let say = |text: &str| wms_words::plain(&words.say(text)).into_owned();
        let full = legal::full();
        let sections = full.sections.iter().map(|s| LegalSection {
            id: s.id.clone(),
            title: say(&s.title),
            body: s.body.iter().map(|p| say(p)).collect(),
        });
        let services = full.services.iter().map(|s| LegalService {
            name: s.name.clone(),
            hosts: s.hosts.clone(),
            gets: say(&s.gets),
            when: say(&s.when),
            control: say(&s.control),
        });
        Ok(LegalText {
            updated: full.updated.clone(),
            note: in_english(&words),
            sections: sections.collect(),
            services: services.collect(),
            page: "/legal".into(),
            owner: self.owner_notice().await?,
        }
        .into())
    }

    async fn set_owner_notice(&self, _: Caller, body: OwnerNotice) -> Outcome<OwnerNotice> {
        let (notice, contact) = legal::check_owner_text(&body.notice, &body.contact).map_err(|e| {
            let field = match e {
                legal::OwnerNoticeError::NoticeTooLong { .. } => "/notice",
                legal::OwnerNoticeError::ContactTooLong { .. } => "/contact",
            };
            Invalid::new(field, e.to_string())
        })?;
        if contact.contains(['\r', '\n']) {
            return Err(Invalid::new("/contact", "The contact details are one line.").into());
        }
        self.core.set_owner_notice(notice, contact).await.map_err(problem)?;
        Ok(self.owner_notice().await?.into())
    }

    async fn get_legal_acknowledgement(&self, _: Caller) -> Outcome<LegalAcknowledgement> {
        Ok(acknowledgement(self.core.legal_acknowledged().await.map_err(problem)?).into())
    }

    async fn acknowledge_legal_notice(&self, caller: Caller) -> Outcome<LegalAcknowledgement> {
        let version = legal::short().ack_version;
        let kept = self.core.acknowledge_legal(caller.viewer()?, version).await;
        Ok(acknowledgement(kept.map_err(problem)?).into())
    }

    async fn list_licenses(&self, _: Caller) -> Outcome<LicenseList> {
        let groups: Vec<_> = licenses::GROUPS
            .iter()
            .map(|g| LicenseGroup { id: g.id.into(), title: g.title.into(), about: g.about.into() })
            .collect();
        let filled = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let built_in = licenses::all().iter().map(|c| LicensedComponent {
            id: c.id.to_string(),
            group: c.group.clone(),
            name: c.name.clone(),
            version: filled(&c.version),
            license: c.license.clone(),
            url: c.url.clone(),
            note: filled(&c.note),
            has_text: c.has_text,
        });
        Ok(LicenseList { groups, components: built_in.collect() }.into())
    }

    async fn get_license_text(&self, _: Caller, license_id: String) -> Outcome<LicenseText> {
        let id = license_id.parse().map_err(|_| Problem::not_found())?;
        let text = licenses::text(id).ok_or_else(Problem::not_found)?;
        Ok(LicenseText { text }.into())
    }

    async fn get_media_types(&self, caller: Caller) -> Outcome<MediaTypes> {
        let admin = caller.viewer()?.is_admin();
        Ok(self.media.types(admin).await.into())
    }
}
