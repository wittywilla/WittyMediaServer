// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Themes: the colours, shape and type a look is drawn in. The built-in ones and everything worked out from a theme's
//! few colours are witty-screens'; here are the ones people add, as theme packages, and what is in force for someone.
//!
//! A theme an administrator adds is everyone's. A profile's own (where the administrator lets profiles bring them) is
//! kept under an ID of its own, `own-<account>-<name>`, so it never meets another's and nobody else is told of it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value};
#[cfg(test)]
use witty_screens as ws;
use witty_screens::themes::{
    self as catalogue, AUTO_THEME, Made, Palette, PersonalColours, Resolved, ThemeData, ThemeError, ThemeMeta,
    ThemePackage, ThemeTokens,
};
use wms_core::{ArrangedFor, Choice, Chosen, ThemeKept, Viewer};

use crate::looks::{InForce, choose_look, failed, read_map, scope_ok};
use crate::{Error, Screens};

/// The most themes of its own a profile keeps.
pub const MOST_OWN_THEMES: usize = 5;

/// How the ID of a profile's own theme begins. No theme for everyone may begin so.
const OWN: &str = "own-";

/// One theme in a list.
#[derive(Debug, Clone, Serialize)]
pub struct ThemeInfo {
    /// Whether it is the person's own, which nobody else has.
    pub own: bool,
    /// What it is and looks like.
    #[serde(flatten)]
    pub meta: ThemeMeta,
}

/// A file of a theme's package.
#[derive(Debug, Clone)]
pub struct ThemeFile {
    /// Its content type.
    pub kind: &'static str,
    /// What's in it.
    pub body: Vec<u8>,
}

/// The server's name in the theme in force: how each part is drawn, and which are hard to read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NameWarning {
    /// The part of the name.
    pub text: String,
    /// The theme's surface it's hard to read on.
    pub on: String,
    /// `dark` or `light` for one of the automatic theme's two; empty for a theme with one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    /// The contrast there is; 4.5 is easy to read.
    pub ratio: f64,
}

/// The themes people added that a person can see, worked out, by ID.
type Added = BTreeMap<String, (ThemeKept, Arc<ThemeData>)>;

/// The colours set over the themes, as each layer.
#[derive(Default)]
struct Over {
    everyone: Palette,
    modules: BTreeMap<String, Palette>,
    personal: PersonalColours,
}

fn over(rows: &[Chosen]) -> Over {
    let mut out = Over::default();
    for c in rows {
        let colours = read_map(Some(c));
        match (c.account.is_some(), c.key.is_empty()) {
            (false, true) => out.everyone = colours,
            (false, false) => _ = out.modules.insert(c.key.clone(), colours),
            (true, true) => out.personal.tokens = colours,
            (true, false) => _ = out.personal.modules.insert(c.key.clone(), colours),
        }
    }
    out
}

/// A theme's rules, broken: each as what's wrong with what was sent.
pub(crate) fn refused(at: &str, e: &ThemeError) -> Error {
    Error::Invalid(e.0.iter().map(|s| (at.to_owned(), s.clone())).collect())
}

/// The look of live TV a theme suggests (its `tvTheme`), or nothing. The automatic theme is one of two, so it suggests
/// only what both do. A theme that's gone gives way to `instead`, the look's own.
fn tv_theme(theme: &str, instead: &str, suggests: impl Fn(&str) -> Option<String>) -> String {
    let one = |id: &str| {
        if id != AUTO_THEME {
            return suggests(id);
        }
        let mut both = catalogue::AUTO_LOOKS.iter().map(|(_, id)| suggests(id).unwrap_or_default());
        let first = both.next().unwrap_or_default();
        Some(if both.all(|other| other == first) { first } else { String::new() })
    };
    one(theme).or_else(|| one(instead)).unwrap_or_default()
}

impl Screens {
    /// The themes people added that this person can see (without one, those for everyone). Each package is read once,
    /// while it stays the same.
    async fn added(&self, viewer: Option<&Viewer>) -> Result<Added, Error> {
        let mut out = Added::new();
        for kept in self.0.core.themes(viewer).await? {
            let known = self.0.memo.get_or_read(&kept.id, kept.size, kept.stamp, || Err(()));
            let theme = match known {
                Ok(theme) => theme,
                Err(()) => {
                    let Some(zip) = self.0.core.theme_package(viewer, &kept.id).await? else { continue };
                    let id = kept.id.clone();
                    let read = tokio::task::spawn_blocking(move || {
                        ThemePackage::read(&zip, &id).map(|mut p| {
                            p.theme.id = id;
                            p.data()
                        })
                    });
                    match read.await.map_err(failed)? {
                        Ok(data) => {
                            self.0.memo.get_or_read(&kept.id, kept.size, kept.stamp, || Ok::<_, Error>(data))?
                        }
                        Err(e) => {
                            tracing::warn!(theme = %kept.id, error = %e, "a theme can't be read");
                            continue;
                        }
                    }
                }
            };
            out.insert(kept.id.clone(), (kept, theme));
        }
        Ok(out)
    }

    /// Every theme this person can choose: the built-in ones, those for everyone and their own.
    pub async fn themes(&self, viewer: &Viewer) -> Result<Vec<ThemeInfo>, Error> {
        let added = self.added(Some(viewer)).await?;
        let metas = added.values().map(|(k, t)| t.meta(k.size, k.stamp / 1000)).collect();
        Ok(catalogue::list(metas)
            .into_iter()
            .map(|meta| ThemeInfo { own: added.get(&meta.id).is_some_and(|(k, _)| k.own), meta })
            .collect())
    }

    /// Whether this person can choose a theme.
    pub(crate) async fn has_theme(&self, viewer: &Viewer, whose: ArrangedFor, id: &str) -> Result<bool, Error> {
        if id == AUTO_THEME || catalogue::is_built_in(id) {
            return Ok(true);
        }
        // Everyone can't wear what only one person can see.
        let who = (whose == ArrangedFor::Me).then_some(viewer);
        Ok(self.0.core.themes(who).await?.iter().any(|t| t.id == id))
    }

    /// One theme's colours, shape and type, for an app that isn't a browser.
    pub async fn theme(&self, viewer: &Viewer, id: &str) -> Result<ThemeTokens, Error> {
        if let Some(t) = catalogue::built_in(id) {
            return Ok(t.tokens());
        }
        Ok(self.added(Some(viewer)).await?.get(id).ok_or(Error::NotFound)?.1.tokens())
    }

    /// One theme's package: what [`Screens::add_theme`] takes.
    pub async fn theme_package(&self, viewer: &Viewer, id: &str) -> Result<Vec<u8>, Error> {
        if catalogue::is_built_in(id) {
            return catalogue::built_in_package(id).ok_or(Error::NotFound);
        }
        self.0.core.theme_package(Some(viewer), id).await?.ok_or(Error::NotFound)
    }

    /// One file of a theme's package, such as a typeface or a picture.
    pub async fn theme_file(&self, viewer: &Viewer, id: &str, name: &str) -> Result<ThemeFile, Error> {
        let zip = self.theme_package(viewer, id).await?;
        let name = catalogue::theme_file_path(name).ok_or(Error::NotFound)?;
        let id = id.to_owned();
        let read = tokio::task::spawn_blocking(move || match ThemePackage::read(&zip, &id) {
            Ok(p) => p.file(&name).map(|(body, kind)| ThemeFile { kind, body }).ok_or(Error::NotFound),
            Err(e) => Err(failed(e)),
        });
        read.await.map_err(failed)?
    }

    /// Checks a theme package someone sent and keeps it, for the person or by an administrator for everyone, in place
    /// of the one with its ID. A built-in theme's ID is taken. `name` is its file's name, for a package without an ID.
    pub async fn add_theme(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        zip: Vec<u8>,
        name: &str,
    ) -> Result<ThemeInfo, Error> {
        self.may_add(viewer, whose).await?;
        let name = name.to_owned();
        let package = tokio::task::spawn_blocking(move || ThemePackage::read(&zip, &name)).await.map_err(failed)?;
        self.keep_theme(viewer, whose, package.map_err(|e| refused("/", &e))?).await
    }

    /// Keeps a theme made in the theme maker: a few colours, and the rest worked out from them.
    pub async fn make_theme(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        theme: Map<String, Value>,
    ) -> Result<ThemeInfo, Error> {
        self.may_add(viewer, whose).await?;
        let made: Made = serde_json::from_value(theme.into())
            .map_err(|e| Error::Invalid(vec![("/theme".into(), format!("isn't a theme: {e}"))]))?;
        let theme = catalogue::make(&made).map_err(|e| refused("/theme", &e))?;
        let package = ThemePackage::new(theme, BTreeMap::new()).map_err(|e| refused("/theme", &e))?;
        self.keep_theme(viewer, whose, package).await
    }

    /// Whether this person may add a theme: an administrator always, a profile for itself where the server lets it.
    pub(crate) async fn may_add(&self, viewer: &Viewer, whose: ArrangedFor) -> Result<(), Error> {
        let fine = match whose {
            _ if viewer.is_admin() => true,
            ArrangedFor::Everyone => false,
            ArrangedFor::Me => wms_core::may_arrange(viewer) && self.look_policy().await?.profile_themes,
        };
        if fine {
            Ok(())
        } else {
            Err(Error::Core(wms_core::Error::NotAllowed("Adding a theme takes an administrator.")))
        }
    }

    pub(crate) async fn keep_theme(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        mut package: ThemePackage,
    ) -> Result<ThemeInfo, Error> {
        let own = whose == ArrangedFor::Me;
        // One of a person's own that was downloaded and changed keeps its name.
        let name = own_name(&package.theme.id).to_owned();
        package.theme.id = if own { format!("{OWN}{}-{name}", viewer.account.id) } else { name };
        if !catalogue::valid_id(&package.theme.id) {
            return Err(Error::Invalid(vec![("/theme/id".into(), "is too long".into())]));
        }
        let (package, zip) = tokio::task::spawn_blocking(move || package.write().map(|zip| (package, zip)))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        if zip.len() > catalogue::MAX_ZIP_BYTES {
            // It would be kept and never read again.
            return Err(Error::Invalid(vec![("/".into(), "is too large a theme".into())]));
        }
        let most = if own { MOST_OWN_THEMES } else { wms_core::MOST_THEMES };
        let kept = self.0.core.keep_theme(viewer, whose, &package.theme.id, zip, most).await?;
        Ok(ThemeInfo { own, meta: package.data().meta(kept.size, kept.stamp / 1000) })
    }

    /// Deletes a theme someone added: a person's own, or by an administrator one for everyone. A built-in one can't be.
    pub async fn delete_theme(&self, viewer: &Viewer, id: &str) -> Result<(), Error> {
        if catalogue::is_built_in(id) {
            return Err(Error::Core(wms_core::Error::Conflict("A built-in theme can't be deleted.")));
        }
        self.0.core.delete_theme(viewer, id).await?;
        self.0.memo.forget(id);
        Ok(())
    }

    /// The theme in force for this person on this kind of device, with everything worked out: the theme, then the
    /// server's colours, a module's own, and the person's.
    pub async fn resolved_theme(&self, viewer: &Viewer, form_factor: &str) -> Result<Resolved, Error> {
        let looks = self.in_force(viewer, form_factor).await?;
        self.resolve(viewer, looks.look, &looks.theme, looks.own_theme).await
    }

    /// Resolves a look's theme with the colours in use over it. The server's colours were chosen for the server's
    /// theme, so a theme the person chose is drawn without them. A theme that's gone gives way to the look's own.
    pub(crate) async fn resolve(
        &self,
        viewer: &Viewer,
        look: &witty_screens::Experience,
        theme: &str,
        own_theme: bool,
    ) -> Result<Resolved, Error> {
        let mut over = over(&self.0.core.choices_in_use(viewer, Choice::Colours).await?);
        if own_theme {
            over.everyone.clear();
        }
        let ours = |id: &str| id == AUTO_THEME || catalogue::is_built_in(id);
        let added = if ours(theme) { Added::new() } else { self.added(Some(viewer)).await? };
        let theme = if ours(theme) || added.contains_key(theme) { theme } else { &look.theme };
        let none = BTreeMap::new();
        let layers = catalogue::Layers {
            global: &over.everyone,
            scopes: &none,
            module_overrides: &over.modules,
            personal: &over.personal,
        };
        Ok(catalogue::resolve(theme, |id| added.get(id).map(|(_, t)| t.as_ref()), &layers))
    }

    /// The look of live TV the theme in force suggests, or nothing.
    pub(crate) async fn tv_theme(&self, viewer: &Viewer, looks: &InForce) -> Result<String, Error> {
        let ours = looks.theme == AUTO_THEME || catalogue::is_built_in(&looks.theme);
        let added = if ours { Added::new() } else { self.added(Some(viewer)).await? };
        let suggests = |id: &str| {
            let file = added.get(id).map(|(_, t)| &t.file).or_else(|| catalogue::built_in(id).map(|t| &t.file));
            file.map(|f| f.tv_theme.clone())
        };
        Ok(tv_theme(&looks.theme, &looks.look.theme, suggests))
    }

    /// What each module's pages have in colours of their own, for a page's nodes to carry. Most servers have none, and
    /// then no theme is worked out for a page.
    pub(crate) async fn scopes(&self, viewer: &Viewer, looks: &InForce) -> Result<BTreeMap<String, Palette>, Error> {
        let rows = self.0.core.choices_in_use(viewer, Choice::Colours).await?;
        if rows.iter().all(|c| c.key.is_empty()) {
            return Ok(BTreeMap::new());
        }
        Ok(self.resolve(viewer, looks.look, &looks.theme, looks.own_theme).await?.scope_differences())
    }

    /// A theme by its ID for a page drawn before anyone signs in: a built-in one or one for everyone.
    pub(crate) async fn public_theme(&self, ids: [&str; 2]) -> Result<Arc<ThemeData>, Error> {
        let added = self.added(None).await?;
        let find = |id: &str| {
            added.get(id).map(|(_, t)| t.clone()).or_else(|| catalogue::built_in(id).map(|t| Arc::new(t.clone())))
        };
        ids.into_iter()
            .chain([catalogue::DEFAULT_THEME])
            .find_map(find)
            .ok_or_else(|| Error::Failed("there are no themes".into()))
    }

    /// Checks colours someone sent and keeps them in place of what was set; nothing puts them back. What they make hard
    /// to read is kept all the same, and told.
    pub async fn set_colours(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        scope: &str,
        colours: Option<Map<String, Value>>,
    ) -> Result<Vec<catalogue::ThemeWarning>, Error> {
        scope_ok(scope)?;
        let kept = match colours {
            None => None,
            Some(c) => {
                let colours: Palette = serde_json::from_value(c.into())
                    .map_err(|_| Error::Invalid(vec![("/colours".into(), "is tokens and colours, as text".into())]))?;
                let wrong = wrong_colours(&colours);
                if !wrong.is_empty() {
                    return Err(Error::Invalid(wrong));
                }
                if !scope.is_empty() {
                    let kept = self.0.core.choices_in_use(viewer, Choice::Colours).await?;
                    let own = whose == ArrangedFor::Me;
                    let others = kept
                        .iter()
                        .filter(|k| k.account.is_some() == own && !k.key.is_empty() && k.key != scope)
                        .count();
                    if others >= catalogue::MAX_SCOPES {
                        return Err(Error::Invalid(vec![("/module".into(), "too many modules have colours".into())]));
                    }
                }
                Some(catalogue::check_overrides(&colours).map_err(|e| refused("/colours", &e))?)
                    .filter(|c| !c.is_empty())
            }
        };
        let value = kept.as_ref().map(serde_json::to_string).transpose().map_err(failed)?;
        self.0.core.choose(viewer, whose, Choice::Colours, scope, value).await?;
        if kept.is_none() {
            return Ok(Vec::new());
        }
        let about = match (whose, scope) {
            (ArrangedFor::Everyone, "") => "global".to_owned(),
            (ArrangedFor::Everyone, s) => format!("module:{s}"),
            (ArrangedFor::Me, "") => "personal".to_owned(),
            (ArrangedFor::Me, s) => format!("personal:{s}"),
        };
        // Everyone's colours are judged on the theme they're for, whatever the administrator wears.
        let mut warnings = match whose {
            ArrangedFor::Me => self.resolved_theme(viewer, "web").await?.warnings,
            ArrangedFor::Everyone => {
                let (look, theme) = self.server_theme("web").await?;
                self.resolve(viewer, look, &theme, false).await?.warnings
            }
        };
        warnings.retain(|w| w.scope == about);
        Ok(warnings)
    }

    /// The theme the server chose for this kind of device, and the look it's for: what someone who chose nothing gets.
    async fn server_theme(&self, form_factor: &str) -> Result<(&'static witty_screens::Experience, String), Error> {
        let rows = self.0.core.server_choices(Choice::Look).await?;
        let (look, chosen) = choose_look(&rows, form_factor, &self.kept_policy().await?.allowed, "");
        Ok((look, if chosen.theme.is_empty() { look.theme.clone() } else { chosen.theme }))
    }
}

/// Which parts of a name are hard to read on the menu's and the page's surface in a theme.
pub fn name_warnings(theme: &Resolved, parts: &[wms_core::Part]) -> Vec<NameWarning> {
    let mut out = Vec::new();
    for (scheme, variant) in &theme.variants {
        for part in parts.iter().filter(|p| !p.text.trim().is_empty()) {
            for on in ["bg", "bg2"] {
                let Some(surface) = variant.tokens.get(on) else { continue };
                let worst = shades(&part.color, &variant.tokens)
                    .iter()
                    .filter_map(|c| catalogue::contrast_ratio(c, surface))
                    .fold(f64::INFINITY, f64::min);
                if worst < catalogue::CONTRAST_AA {
                    out.push(NameWarning {
                        text: part.text.clone(),
                        on: on.into(),
                        variant: if theme.variants.len() > 1 { scheme.clone() } else { String::new() },
                        ratio: (worst * 100.0).round() / 100.0,
                    });
                }
            }
        }
    }
    out
}

/// The colours a part of the name is drawn in.
fn shades(colour: &wms_core::Colour, theme: &Palette) -> Vec<String> {
    let token = |t: &str| theme.get(t).cloned().into_iter().collect();
    match colour {
        wms_core::Colour::Fg => token("fg"),
        wms_core::Colour::Accent => token("accent"),
        wms_core::Colour::Token { token: t } => token(t),
        wms_core::Colour::Static { hex } => vec![hex.clone()],
        wms_core::Colour::Gradient { stops, .. } => stops.clone(),
    }
}

/// A theme's ID without what a profile's own begins with.
fn own_name(id: &str) -> &str {
    let rest = id.strip_prefix(OWN).and_then(|r| r.split_once('-'));
    match rest {
        Some((account, name)) if account.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty() => name,
        _ => id,
    }
}

/// What's wrong with a set of colours, each under its token, so an editor can say so beside it.
fn wrong_colours(colours: &Palette) -> Vec<(String, String)> {
    colours
        .iter()
        .filter_map(|(token, colour)| {
            let wrong = if !catalogue::is_colour_token(token) {
                "isn't a colour token a theme has"
            } else if catalogue::normalise_colour(colour).is_none() {
                "isn't a colour: use #rrggbb, #rrggbbaa or rgb()"
            } else {
                return None;
            };
            Some((format!("/colours/{token}"), wrong.to_owned()))
        })
        .collect()
}

/// A theme's name, colours, shape and type, as the setup screen draws a look in.
pub(crate) fn sample(theme: &ThemeData) -> Value {
    serde_json::json!({
        "id": theme.id(),
        "name": theme.file.name,
        "scheme": theme.file.scheme,
        "tokens": theme.colours,
        "shape": theme.shape,
        "type": theme.type_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profiles_own_theme_keeps_its_name() {
        assert_eq!(own_name("own-12-dusk"), "dusk");
        assert_eq!(own_name("own-12-my-dusk"), "my-dusk");
        for plain in ["dusk", "own-dusk", "own-12-", "own-"] {
            assert_eq!(own_name(plain), plain);
        }
    }

    #[test]
    fn the_chosen_theme_suggests_the_look_of_live_tv() {
        let named = |all: &'static [(&str, &str)]| {
            move |id: &str| all.iter().find(|(name, _)| *name == id).map(|(_, tv)| (*tv).to_owned())
        };
        let some = named(&[("dusk", "classic"), ("plain", ""), ("default", "modern"), ("light", "modern")]);
        assert_eq!(tv_theme("dusk", "default", some), "classic");
        assert_eq!(tv_theme("plain", "dusk", some), "", "it suggests none, which leaves it to the app's look");
        assert_eq!(tv_theme("gone", "dusk", some), "classic", "one that's gone gives way to the look's own");
        assert_eq!(tv_theme("gone", "gone too", some), "");
        assert_eq!(tv_theme(AUTO_THEME, "dusk", some), "modern", "both of the automatic theme's");
        let apart = named(&[("default", "modern"), ("light", "classic")]);
        assert_eq!(tv_theme(AUTO_THEME, "dusk", apart), "", "which of the two it is, only the device knows");
    }

    #[test]
    fn colours_are_sorted_into_their_layers() {
        let row = |account, key: &str, value: &str| Chosen { account, key: key.into(), value: value.into() };
        let rows = [
            row(None, "", r##"{"accent":"#111111"}"##),
            row(None, "made.up", r##"{"accent":"#222222"}"##),
            row(Some(1), "", r##"{"accent":"#333333"}"##),
            row(Some(1), "made.up", r##"{"accent":"#444444"}"##),
        ];
        let o = over(&rows);
        assert_eq!(o.everyone["accent"], "#111111");
        assert_eq!(o.modules["made.up"]["accent"], "#222222");
        assert_eq!(o.personal.tokens["accent"], "#333333");
        assert_eq!(o.personal.modules["made.up"]["accent"], "#444444");
    }

    #[test]
    fn a_name_is_measured_in_the_themes_own_colours() {
        let theme = &ws::themes::built_in("default").expect("the house theme").colours;
        assert_eq!(shades(&wms_core::Colour::Accent, theme), [theme["accent"].clone()]);
        let two = wms_core::Colour::Gradient { stops: vec!["#000000".into(), "#ffffff".into()], angle: 90 };
        assert_eq!(shades(&two, theme).len(), 2);
    }
}
