// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finds the texts in one source file. A text is one that people are shown when it is
//!
//! - given to something that shows it (`SHOWN_BY`), or in a field that is shown (`SHOWN_IN`), however short it is;
//! - written in the administrator's and people's pages with a capital or a space, as those hold hardly anything else;
//! - a sentence anywhere else, as it may well end up in a problem's detail.
//!
//! Logs, SQL, tests and what only a developer sees (`QUIET`) are passed over.

use std::collections::BTreeMap;

use proc_macro2::{TokenStream, TokenTree};
use syn::{
    Attribute, Expr, ExprAssign, ExprCall, ExprMacro, ExprMethodCall, FieldValue, ImplItemFn, Item, ItemMod, Lit,
    LitStr, Macro, Member, Meta, Token,
    parse::Parser,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{self, Visit},
};

use crate::key::{Shapes, from_format, is_sentence, parts};

/// Functions and methods that show the arguments with these numbers (a method's own value isn't one).
const SHOWN_BY: [(&str, &[usize]); 19] = [
    ("Note::new", &[1]),
    (".tell", &[0, 1]),
    ("TaskSpec::new", &[1]),
    ("Issue::new", &[3]),
    ("FixError::said", &[0]),
    ("not_checked", &[1, 2]),
    ("not_running", &[1]),
    ("with_meta", &[1]),
    (".what", &[0]),
    ("Problem::new", &[2]),
    ("Invalid::new", &[1]),
    ("Error::invalid", &[1]),
    ("Check::new", &[1, 3]),
    ("Answer::message", &[0]),
    (".detail", &[0]),
    (".fix", &[0]),
    (".steps", &[0]),
    (".wrong", &[1]),
    (".with_message", &[0]),
];

/// The same, for the helpers of the crates that make pages and answer commands. Elsewhere such a name may be anything.
const SHOWN_BY_HELPERS: [(&str, &[usize]); 18] = [
    ("done", &[0]),
    ("noted", &[0]),
    ("said", &[0]),
    ("bad", &[0]),
    ("button", &[1, 4]),
    ("command", &[2]),
    ("document", &[1]),
    ("fact", &[1, 2]),
    ("fault_page", &[1, 4]),
    ("field", &[3]),
    ("form", &[1, 3, 4]),
    ("go", &[1, 2]),
    ("heading", &[1]),
    ("item", &[1, 2]),
    ("links", &[1]),
    ("list", &[1, 4]),
    ("notice", &[2, 3]),
    ("number", &[4]),
];

/// Fields, of a struct or of `json!`, whose text is shown.
const SHOWN_IN: [&str; 14] = [
    "caption",
    "description",
    "detail",
    "emptyText",
    "fix",
    "help",
    "hint",
    "label",
    "message",
    "placeholder",
    "subtitle",
    "summary",
    "title",
    "trailing",
];

/// Functions, methods and macros whose texts nobody is shown.
const QUIET: [&str; 35] = [
    ".context",
    ".execute",
    ".execute_batch",
    ".expect",
    ".expect_err",
    ".header",
    ".prepare",
    ".prepare_cached",
    ".query_row",
    ".starts_with",
    ".ends_with",
    ".contains",
    ".strip_prefix",
    ".strip_suffix",
    ".split_once",
    ".trim_start_matches",
    "Regex::new",
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "cmd",
    "compile_error",
    "debug",
    "debug_assert",
    "eprintln",
    "error",
    "info",
    "isolate",
    "panic",
    "params",
    "println",
    "trace",
    "unreachable",
    "warn",
];

/// The helpers that take what a part of a page is made of, by the number of that argument.
const NAMES_A_COMPONENT: [(&str, usize); 3] = [("holding", 1), ("node", 1), ("section", 1)];

/// Where whole pages are written, so that a word with a capital is one of theirs.
const PAGES: &str = "crates/wms-admin-screens/";
/// Where commands are answered.
const COMMANDS: &str = "crates/wms-http/";

/// What was found in all the files.
pub struct Found<'s> {
    shapes: &'s Shapes,
    /// Each key, and the first place it is written.
    pub texts: BTreeMap<String, String>,
    /// The English for one, and for many, which is the key.
    pub counts: BTreeMap<String, String>,
}

impl Found<'_> {
    pub fn new(shapes: &Shapes) -> Found<'_> {
        Found { shapes, texts: BTreeMap::new(), counts: BTreeMap::new() }
    }

    /// Adds a text, in the parts that are said one by one.
    pub fn text(&mut self, text: &str, at: &str) {
        for part in parts(text) {
            self.texts.entry(self.shapes.key(part)).or_insert_with(|| at.to_owned());
        }
    }

    /// Adds a count: its key is the English for many.
    pub fn count(&mut self, one: &str, many: &str, at: &str) {
        let many = self.shapes.key(many);
        self.texts.entry(many.clone()).or_insert_with(|| at.to_owned());
        self.counts.insert(one.to_owned(), many);
    }

    /// Adds the texts of a source file.
    pub fn source(&mut self, name: &str, source: &str) -> syn::Result<()> {
        let file = syn::parse_file(source)?;
        Walk { found: self, name, pages: name.starts_with(PAGES) }.visit_file(&file);
        Ok(())
    }
}

struct Walk<'w, 's> {
    found: &'w mut Found<'s>,
    name: &'w str,
    pages: bool,
}

impl Walk<'_, '_> {
    fn at(&self, spanned: &impl Spanned) -> String {
        format!("{}:{}", self.name, spanned.span().start().line)
    }

    /// A literal nothing is known about.
    fn literal(&mut self, text: &LitStr) {
        let value = text.value();
        // Pages have sentences that go on (", which …") and words of one letter's case only in what isn't shown.
        let on_a_page = self.pages
            && value.contains(char::is_alphabetic)
            && (value.starts_with(char::is_uppercase) || value.contains(' '))
            && !value.contains(['%', '\\']);
        if on_a_page || is_sentence(&value) {
            self.found.text(&value, &self.at(text));
        }
    }

    /// An expression that is shown: every text it can come to.
    fn shown(&mut self, expr: &Expr) {
        match expr {
            Expr::Lit(l) => {
                if let Lit::Str(s) = &l.lit {
                    self.found.text(&s.value(), &self.at(s));
                }
            }
            Expr::Reference(r) => self.shown(&r.expr),
            Expr::Paren(p) => self.shown(&p.expr),
            Expr::Macro(m) if m.mac.path.is_ident("format") => self.format(&m.mac),
            // "…".into(), and what the words are chosen from.
            Expr::MethodCall(m) if matches!(m.method.to_string().as_str(), "into" | "to_owned" | "to_string") => {
                self.shown(&m.receiver);
            }
            Expr::Array(a) => a.elems.iter().for_each(|e| self.shown(e)),
            Expr::If(i) => {
                self.visit_expr(&i.cond);
                i.then_branch.stmts.iter().for_each(|s| self.last(s));
                if let Some((_, other)) = &i.else_branch {
                    self.shown(other);
                }
            }
            Expr::Block(b) => b.block.stmts.iter().for_each(|s| self.last(s)),
            Expr::Match(m) => {
                self.visit_expr(&m.expr);
                m.arms.iter().for_each(|arm| self.shown(&arm.body));
            }
            other => self.visit_expr(other),
        }
    }

    /// A statement of a block that is shown: what the block comes to is its last expression.
    fn last(&mut self, stmt: &syn::Stmt) {
        match stmt {
            syn::Stmt::Expr(e, None) => self.shown(e),
            other => self.visit_stmt(other),
        }
    }

    /// A call's arguments: those it shows, and the rest as anywhere.
    fn call(&mut self, name: &str, args: &Punctuated<Expr, Token![,]>) {
        if QUIET.contains(&name) {
            return;
        }
        if name == "counted"
            && let (Some(one), Some(many)) = (args.first().and_then(template), args.get(1).and_then(template))
        {
            self.found.count(&one, &many, &self.at(args));
            return;
        }
        let helpers = if self.pages || self.name.starts_with(COMMANDS) { &SHOWN_BY_HELPERS[..] } else { &[] };
        let shown = SHOWN_BY.iter().chain(helpers).find(|(n, _)| *n == name).map_or(&[][..], |(_, shown)| shown);
        for (n, arg) in args.iter().enumerate() {
            if NAMES_A_COMPONENT.contains(&(name, n)) {
                continue;
            }
            if shown.contains(&n) { self.shown(arg) } else { self.visit_expr(arg) }
        }
    }

    /// A `format!`, whose template is a key with the names of what goes in it.
    fn format(&mut self, mac: &Macro) {
        let Some((text, args)) = format_parts(mac) else { return };
        self.found.text(&key_of(&text, &args), &self.at(mac));
        args.iter().for_each(|a| self.visit_expr(a));
    }

    /// A macro that isn't made of expressions, such as `json!`: its literals, and those after a field that is shown.
    fn tokens(&mut self, tokens: TokenStream) {
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut named = false;
        let mut n = 0;
        while let Some(token) = all.get(n) {
            match (token, all.get(n + 1), all.get(n + 2)) {
                // name!(…) and name(…), so that nothing quiet is looked into.
                (TokenTree::Ident(name), Some(TokenTree::Punct(p)), Some(TokenTree::Group(g)))
                    if p.as_char() == '!' =>
                {
                    let source = quote_macro(name, g);
                    if let Ok(mac) = source {
                        if named {
                            self.shown(&Expr::Macro(ExprMacro { attrs: Vec::new(), mac }))
                        } else {
                            self.visit_macro(&mac)
                        }
                    }
                    n += 2;
                }
                (TokenTree::Ident(name), Some(TokenTree::Group(g)), _)
                    if QUIET.contains(&name.to_string().as_str()) =>
                {
                    let _ = g;
                    n += 1;
                }
                (TokenTree::Group(g), ..) => self.tokens(g.stream()),
                (TokenTree::Literal(l), next, _) => {
                    if let Ok(text) = syn::parse_str::<LitStr>(&l.to_string()) {
                        let value = text.value();
                        if matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == ':') {
                            named = SHOWN_IN.contains(&value.as_str()) || value == "text";
                            n += 2;
                            continue;
                        }
                        let at = format!("{}:{}", self.name, l.span().start().line);
                        if named || is_sentence(&value) || (self.pages && value.starts_with(char::is_uppercase)) {
                            self.found.text(&value, &at);
                        }
                    }
                }
                (TokenTree::Punct(p), ..) if p.as_char() == ',' => named = false,
                _ => {}
            }
            n += 1;
        }
    }
}

/// Puts `name!(…)` together again from its tokens.
fn quote_macro(name: &proc_macro2::Ident, group: &proc_macro2::Group) -> syn::Result<Macro> {
    let bang = TokenTree::Punct(proc_macro2::Punct::new('!', proc_macro2::Spacing::Alone));
    let all = [TokenTree::Ident(name.clone()), bang, TokenTree::Group(group.clone())];
    syn::parse2(all.into_iter().collect())
}

/// A macro's arguments as expressions, when it is made of those.
fn arguments(mac: &Macro) -> Option<Punctuated<Expr, Token![,]>> {
    Punctuated::parse_terminated.parse2(mac.tokens.clone()).ok()
}

/// A `format!`'s template and what goes in it.
fn format_parts(mac: &Macro) -> Option<(String, Vec<Expr>)> {
    let mut args = arguments(mac)?.into_iter();
    let Some(Expr::Lit(l)) = args.next() else { return None };
    let Lit::Str(text) = l.lit else { return None };
    Some((text.value(), args.collect()))
}

fn key_of(template: &str, args: &[Expr]) -> String {
    from_format(template, &args.iter().map(|a| name_of(a).unwrap_or_else(|| "value".into())).collect::<Vec<_>>())
}

/// A text as a key, written out or by `format!`.
fn template(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Str(s) => Some(s.value()),
            _ => None,
        },
        Expr::Reference(r) => template(&r.expr),
        Expr::Macro(m) if m.mac.path.is_ident("format") => {
            format_parts(&m.mac).map(|(text, args)| key_of(&text, &args))
        }
        _ => None,
    }
}

/// What the thing an expression gives is called: the last name in it that isn't a function's.
fn name_of(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Expr::Field(f) => match &f.member {
            Member::Named(name) => Some(name.to_string()),
            Member::Unnamed(_) => name_of(&f.base),
        },
        Expr::Reference(r) => name_of(&r.expr),
        Expr::Unary(u) => name_of(&u.expr),
        Expr::Paren(p) => name_of(&p.expr),
        Expr::Cast(c) => name_of(&c.expr),
        Expr::Try(t) => name_of(&t.expr),
        Expr::Await(a) => name_of(&a.base),
        Expr::Index(i) => name_of(&i.expr),
        Expr::Binary(b) => name_of(&b.left),
        Expr::MethodCall(m) => name_of(&m.receiver),
        Expr::Call(c) => c.args.first().and_then(name_of),
        _ => None,
    }
    .filter(|name| name != "self")
}

/// How a call is known in the lists: a function by its last name, and by its type's too when it is `new` or one of a
/// type's.
fn called(expr: &Expr) -> String {
    let Expr::Path(p) = expr else { return String::new() };
    let mut names = p.path.segments.iter().rev().map(|s| s.ident.to_string());
    let (last, before) = (names.next().unwrap_or_default(), names.next());
    match before {
        Some(of) if of.starts_with(char::is_uppercase) => format!("{of}::{last}"),
        _ => last,
    }
}

/// Whether something is only there for the tests.
fn for_tests(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|a| match &a.meta {
        Meta::Path(p) => p.segments.last().is_some_and(|s| s.ident == "test"),
        Meta::List(l) if l.path.is_ident("cfg") => l.tokens.to_string().starts_with("test"),
        _ => false,
    })
}

impl<'ast> Visit<'ast> for Walk<'_, '_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let attributes = match item {
            Item::Fn(f) => &f.attrs,
            Item::Impl(i) => &i.attrs,
            Item::Mod(ItemMod { attrs, .. }) => attrs,
            Item::Const(c) => &c.attrs,
            _ => return visit::visit_item(self, item),
        };
        if !for_tests(attributes) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, f: &'ast ImplItemFn) {
        if !for_tests(&f.attrs) {
            visit::visit_impl_item_fn(self, f);
        }
    }

    // Documentation is an attribute, and so are clap's and serde's; only an error says something to people in one.
    fn visit_attribute(&mut self, a: &'ast Attribute) {
        if a.path().is_ident("error")
            && let Ok(text) = a.parse_args_with(|input: syn::parse::ParseStream<'_>| {
                let text: LitStr = input.parse()?;
                input.parse::<TokenStream>()?;
                Ok(text)
            })
        {
            // `{0}` is whatever it is about.
            let key = from_format(&text.value(), &[]);
            if is_sentence(&key) {
                self.found.text(&key, &self.at(a));
            }
        }
    }

    fn visit_lit_str(&mut self, text: &'ast LitStr) {
        self.literal(text);
    }

    // What a value is compared with isn't shown.
    fn visit_pat(&mut self, _: &'ast syn::Pat) {}

    fn visit_expr_call(&mut self, c: &'ast ExprCall) {
        self.visit_expr(&c.func);
        self.call(&called(&c.func), &c.args);
    }

    fn visit_expr_method_call(&mut self, c: &'ast ExprMethodCall) {
        self.visit_expr(&c.receiver);
        self.call(&format!(".{}", c.method), &c.args);
    }

    fn visit_field_value(&mut self, f: &'ast FieldValue) {
        match &f.member {
            Member::Named(name) if SHOWN_IN.contains(&name.to_string().as_str()) => self.shown(&f.expr),
            _ => self.visit_expr(&f.expr),
        }
    }

    // `note.body = …`, for what is filled in after it is made.
    fn visit_expr_assign(&mut self, a: &'ast ExprAssign) {
        let shown = matches!(&*a.left, Expr::Field(f) if matches!(&f.member, Member::Named(name)
            if name == "body" || SHOWN_IN.contains(&name.to_string().as_str())));
        if shown { self.shown(&a.right) } else { visit::visit_expr_assign(self, a) }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let name = mac.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if QUIET.contains(&name.as_str()) {
            return;
        }
        if name == "format" {
            let Some((text, args)) = format_parts(mac) else { return };
            let key = key_of(&text, &args);
            let on_a_page = self.pages && key.contains(' ') && !key.contains(['%', '\\']);
            if on_a_page || is_sentence(&key) {
                self.found.text(&key, &self.at(mac));
            }
            args.iter().for_each(|a| self.visit_expr(a));
        } else if let Some(args) = arguments(mac) {
            args.iter().for_each(|a| self.visit_expr(a));
        } else {
            self.tokens(mac.tokens.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, source: &str) -> (Vec<String>, BTreeMap<String, String>) {
        let shapes = Shapes::default();
        let mut found = Found::new(&shapes);
        found.source(name, source).expect("a source file");
        (found.texts.into_keys().collect(), found.counts)
    }

    #[test]
    fn what_is_shown_is_found_and_nothing_else() {
        let (texts, counts) = found(
            "crates/some/src/lib.rs",
            r##"
            /// The documentation has sentences too.
            #[derive(Error)]
            enum Wrong {
                #[error("The folder {0} can't be read")]
                Folder(String),
                #[error("no such thing")]
                Inside,
            }
            const LONG: &str = "Nothing is sent anywhere.";
            fn f(p: Problem, name: &str) {
                tracing::warn!(name, "The log has sentences as well");
                db.execute("DELETE FROM item WHERE Id = 1", []);
                p.detail(if name.is_empty() { "Short".into() } else { format!("Sent by {}", isolate(&p.sender)) });
                Problem::new(StatusCode::BAD_REQUEST, "bad_request", "Not that");
                say(&format!("Everything on {name} is {:.1}% full.", p.used()));
                say(&counted("{count} file", "{count} files", 3));
                json!({"kind": "Not shown", "text": "Hello", "rows": [{"label": format!("Row {n}")}]});
                match name { "A pattern is code" => {} _ => {} }
            }
            #[cfg(test)]
            mod tests { fn t() { say("A test says this only here."); } }
            "##,
        );
        assert_eq!(
            texts,
            [
                "Everything on {name} is {p}% full.",
                "Hello",
                "Not that",
                "Nothing is sent anywhere.",
                "Row {n}",
                "Sent by {sender}",
                "Short",
                "The folder {value} can't be read",
                "{count} files",
            ]
        );
        assert_eq!(counts, BTreeMap::from([("{count} file".into(), "{count} files".into())]));
    }

    #[test]
    fn a_page_shows_nearly_all_it_has() {
        let (texts, _) = found(
            "crates/wms-admin-screens/src/x.rs",
            r#"
            const LEVELS: [(&str, &str); 1] = [("debug", "Everything")];
            fn f() { vec![("open", "Open", go("devices", "Devices", "", "admin/devices", "devices"))]; fact("a", "Size", "none"); }
            "#,
        );
        assert_eq!(texts, ["Devices", "Everything", "Open", "Size", "none"]);
    }

    #[test]
    fn what_a_notification_says_is_found() {
        let source = r#"fn f() {
            let mut note = wms_notify::Note::new(Kind::Server, format!("{version} is out"));
            note.body = "Look at it".into();
            self.tell(format!("{} was turned off", isolate(&m.name)), body, &about);
            hub.tell(&c.module, "settings.changed", json!({}));
            core.start_task(TaskSpec::new("backup", "Backing up"), work);
        }"#;
        let (texts, _) = found("crates/wms-server/src/commands/areas.rs", source);
        for text in ["{version} is out", "Look at it", "{name} was turned off", "Backing up"] {
            assert!(texts.iter().any(|t| t == text), "{text}: {texts:?}");
        }
    }
}
