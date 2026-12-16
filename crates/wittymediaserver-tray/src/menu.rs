// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The tray menu as data: given how the server stands, which rows there are, what each says, and whether it can be
//! used. The window code only draws what this says, so everything about the menu is tested here.

use std::path::PathBuf;

/// How the server this app shows stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Not running, and not meant to be.
    Stopped,
    /// This app started it and it hasn't answered yet.
    Starting,
    /// This app started it, and it answers.
    Running,
    /// This app started it, it answered before, and now it doesn't.
    NotAnswering,
    /// Started outside this app (a background service, or another copy of the app): shown, not controlled.
    Outside {
        /// Whether it answers.
        answering: bool,
    },
}

/// How remote access stands, in the server's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// One line: who can connect.
    pub subject: String,
    /// A sentence saying more, for the tooltip.
    pub summary: String,
}

/// Everything the menu depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// How the server stands.
    pub phase: Phase,
    /// The server's address, such as `http://localhost:9797`.
    pub url: String,
    /// Why it last stopped, in a few words, or empty.
    pub last_error: String,
    /// A newer version the server found, or none.
    pub update: Option<String>,
    /// How remote access stands, while the server answers.
    pub remote: Option<Remote>,
    /// Whether the app starts at login.
    pub autostart: bool,
    /// This app's version.
    pub version: String,
    /// The data folder, shown as a tooltip.
    pub data_dir: PathBuf,
    /// The log file, shown as a tooltip.
    pub log_file: PathBuf,
}

/// What a row does when it's chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    /// Open the web app.
    Open,
    /// Open the remote access settings.
    Remote,
    /// Open the page about the update.
    Update,
    /// Stop the server, or start it.
    Toggle,
    /// Restart the server.
    Restart,
    /// Open the data folder.
    DataFolder,
    /// Open the log file.
    Log,
    /// Turn start at login on or off.
    Autostart,
    /// Open the About page.
    About,
    /// Quit the app, and stop the server it started.
    Quit,
}

impl Item {
    /// A stable word for the window code to give each row.
    pub fn id(self) -> &'static str {
        match self {
            Item::Open => "open",
            Item::Remote => "remote",
            Item::Update => "update",
            Item::Toggle => "toggle",
            Item::Restart => "restart",
            Item::DataFolder => "data",
            Item::Log => "log",
            Item::Autostart => "autostart",
            Item::About => "about",
            Item::Quit => "quit",
        }
    }

    /// The row a word belongs to.
    pub fn from_id(id: &str) -> Option<Item> {
        [
            Item::Open,
            Item::Remote,
            Item::Update,
            Item::Toggle,
            Item::Restart,
            Item::DataFolder,
            Item::Log,
            Item::Autostart,
            Item::About,
            Item::Quit,
        ]
        .into_iter()
        .find(|i| i.id() == id)
    }
}

/// One row of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// The status line: text only, never chosen.
    Status(String),
    /// A line between groups.
    Separator,
    /// A row that does something.
    Action {
        /// What it does.
        item: Item,
        /// What it says.
        label: String,
        /// Words shown when the pointer rests on it.
        tooltip: String,
        /// Whether it can be chosen.
        enabled: bool,
        /// `Some` for a checkbox, and whether it's ticked.
        checked: Option<bool>,
    },
}

/// The menu, the icon and the tooltip together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// The rows, top to bottom.
    pub rows: Vec<Row>,
    /// What the icon says when the pointer rests on it.
    pub tooltip: String,
    /// Whether the icon shows the server as running (colour) or stopped (grey).
    pub active: bool,
}

impl Model {
    /// The row for an item, if the menu has one at the moment.
    pub fn action(&self, item: Item) -> Option<&Row> {
        self.rows.iter().find(|r| matches!(r, Row::Action { item: i, .. } if *i == item))
    }
}

/// How long the reason in the status line may be.
const ERROR_WIDTH: usize = 60;

/// Cuts words to a width, with an ellipsis, on a character boundary.
pub fn truncate(text: &str, width: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Builds the menu for how things stand.
pub fn build(v: &View) -> Model {
    let (status, tooltip, active) = status(v);
    let (running_here, outside) = match v.phase {
        Phase::Starting | Phase::Running | Phase::NotAnswering => (true, false),
        Phase::Stopped => (false, false),
        Phase::Outside { .. } => (false, true),
    };
    let can_open = match v.phase {
        Phase::Stopped => false,
        Phase::Outside { answering } => answering,
        _ => true,
    };
    let action = |item, label: &str, tooltip: &str, enabled| Row::Action {
        item,
        label: label.to_owned(),
        tooltip: tooltip.to_owned(),
        enabled,
        checked: None,
    };

    let mut rows = vec![Row::Status(status)];
    let answering = matches!(v.phase, Phase::Running | Phase::Outside { answering: true });
    if let (true, Some(r)) = (answering, &v.remote) {
        rows.push(action(
            Item::Remote,
            &format!("Remote Access — {}", r.subject),
            &format!("{} Click to change it.", r.summary),
            true,
        ));
    }
    if let Some(version) = &v.update {
        rows.push(action(Item::Update, &format!("Update to {version}…"), "See what's new and how to update", true));
    }
    rows.push(Row::Separator);
    rows.push(action(Item::Open, "Open WittyMediaServer", "Open the web app in your browser", can_open));
    // A server that started outside this app is the service's to start and stop.
    rows.push(action(Item::Toggle, if running_here { "Stop server" } else { "Start server" }, "", !outside));
    rows.push(action(Item::Restart, "Restart server", "", running_here));
    rows.push(Row::Separator);
    rows.push(action(Item::DataFolder, "Open data folder", &v.data_dir.display().to_string(), true));
    rows.push(action(Item::Log, "View log", &v.log_file.display().to_string(), true));
    rows.push(Row::Action {
        item: Item::Autostart,
        label: "Start at login".to_owned(),
        tooltip: "Launch this tray app when you sign in".to_owned(),
        enabled: true,
        checked: Some(v.autostart),
    });
    rows.push(Row::Separator);
    rows.push(action(Item::About, &format!("About WittyMediaServer {}", v.version), "", true));
    // Quitting leaves a server that started outside this app running.
    rows.push(action(Item::Quit, if outside { "Quit" } else { "Quit (stops the server)" }, "", true));
    Model { rows, tooltip, active }
}

/// The status line, the tooltip, and whether the icon is in colour.
fn status(v: &View) -> (String, String, bool) {
    match v.phase {
        Phase::Running => (format!("● Running at {}", v.url), format!("WittyMediaServer — running at {}", v.url), true),
        Phase::NotAnswering => {
            // Not "starting": a server that stops answering looks crashed from a browser, and someone looking here
            // should see that it's still running, and can be restarted.
            ("◌ Running, but not answering".to_owned(), "WittyMediaServer — not answering".to_owned(), true)
        }
        Phase::Starting => ("◐ Starting…".to_owned(), "WittyMediaServer — starting".to_owned(), true),
        Phase::Outside { answering: true } => (
            format!("● Running at {}, started outside this app", v.url),
            format!("WittyMediaServer — running at {}", v.url),
            true,
        ),
        Phase::Outside { answering: false } => (
            "○ The server started outside this app isn't answering".to_owned(),
            "WittyMediaServer — not answering".to_owned(),
            false,
        ),
        Phase::Stopped => {
            let mut line = "○ Stopped".to_owned();
            if !v.last_error.trim().is_empty() {
                line.push_str(" — ");
                line.push_str(&truncate(&v.last_error, ERROR_WIDTH));
            }
            (line, "WittyMediaServer — stopped".to_owned(), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(phase: Phase) -> View {
        View {
            phase,
            url: "http://localhost:9797".into(),
            last_error: String::new(),
            update: None,
            remote: None,
            autostart: false,
            version: "0.10.0-alpha".into(),
            data_dir: PathBuf::from("/data"),
            log_file: PathBuf::from("/data/logs/console.log"),
        }
    }

    fn label(m: &Model, item: Item) -> String {
        match m.action(item) {
            Some(Row::Action { label, .. }) => label.clone(),
            other => panic!("no row for {item:?}: {other:?}"),
        }
    }

    fn enabled(m: &Model, item: Item) -> bool {
        matches!(m.action(item), Some(Row::Action { enabled: true, .. }))
    }

    #[test]
    fn running_says_where_and_offers_stop_and_restart() {
        let m = build(&view(Phase::Running));
        assert_eq!(m.rows[0], Row::Status("● Running at http://localhost:9797".into()));
        assert_eq!(m.tooltip, "WittyMediaServer — running at http://localhost:9797");
        assert!(m.active);
        assert_eq!(label(&m, Item::Toggle), "Stop server");
        assert!(enabled(&m, Item::Open) && enabled(&m, Item::Toggle) && enabled(&m, Item::Restart));
        assert_eq!(label(&m, Item::Quit), "Quit (stops the server)");
    }

    #[test]
    fn stopped_offers_start_and_nothing_to_open() {
        let m = build(&view(Phase::Stopped));
        assert_eq!(m.rows[0], Row::Status("○ Stopped".into()));
        assert!(!m.active);
        assert_eq!(label(&m, Item::Toggle), "Start server");
        assert!(enabled(&m, Item::Toggle));
        assert!(!enabled(&m, Item::Open) && !enabled(&m, Item::Restart));
        assert!(enabled(&m, Item::DataFolder) && enabled(&m, Item::Log) && enabled(&m, Item::About));
    }

    #[test]
    fn stopped_says_why_when_it_knows_and_cuts_a_long_reason() {
        let mut v = view(Phase::Stopped);
        v.last_error = "The server can't answer on 0.0.0.0:80: permission denied. Choose another with --listen.".into();
        let Row::Status(line) = &build(&v).rows[0] else { panic!() };
        assert!(line.starts_with("○ Stopped — The server can't answer on 0.0.0.0:80"));
        assert!(line.ends_with('…'));
        assert_eq!(line.chars().count(), "○ Stopped — ".chars().count() + ERROR_WIDTH);
    }

    #[test]
    fn starting_and_not_answering_have_their_own_words() {
        assert_eq!(build(&view(Phase::Starting)).rows[0], Row::Status("◐ Starting…".into()));
        assert_eq!(build(&view(Phase::Starting)).tooltip, "WittyMediaServer — starting");
        let m = build(&view(Phase::NotAnswering));
        assert_eq!(m.rows[0], Row::Status("◌ Running, but not answering".into()));
        assert_eq!(label(&m, Item::Toggle), "Stop server");
        assert!(enabled(&m, Item::Restart), "a server that's hung can be restarted");
    }

    #[test]
    fn a_server_started_outside_is_shown_and_not_controlled() {
        let m = build(&view(Phase::Outside { answering: true }));
        assert_eq!(m.rows[0], Row::Status("● Running at http://localhost:9797, started outside this app".into()));
        assert!(enabled(&m, Item::Open));
        assert!(!enabled(&m, Item::Toggle) && !enabled(&m, Item::Restart));
        assert_eq!(label(&m, Item::Quit), "Quit");
        let m = build(&view(Phase::Outside { answering: false }));
        assert_eq!(m.rows[0], Row::Status("○ The server started outside this app isn't answering".into()));
        assert!(!enabled(&m, Item::Open));
        assert!(!m.active);
    }

    #[test]
    fn remote_access_shows_only_while_the_server_answers() {
        let mut v = view(Phase::Running);
        v.remote = Some(Remote { subject: "Only this network".into(), summary: "Nothing outside can connect.".into() });
        let m = build(&v);
        assert_eq!(label(&m, Item::Remote), "Remote Access — Only this network");
        let Some(Row::Action { tooltip, .. }) = m.action(Item::Remote) else { panic!() };
        assert_eq!(tooltip, "Nothing outside can connect. Click to change it.");
        for phase in [Phase::Starting, Phase::NotAnswering, Phase::Stopped, Phase::Outside { answering: false }] {
            v.phase = phase;
            assert!(build(&v).action(Item::Remote).is_none(), "{phase:?}");
        }
        v.phase = Phase::Outside { answering: true };
        assert!(build(&v).action(Item::Remote).is_some());
    }

    #[test]
    fn an_update_is_offered_when_the_server_found_one() {
        let mut v = view(Phase::Running);
        assert!(build(&v).action(Item::Update).is_none());
        v.update = Some("0.10.1".into());
        assert_eq!(label(&build(&v), Item::Update), "Update to 0.10.1…");
    }

    #[test]
    fn start_at_login_is_a_checkbox_that_follows_the_setting() {
        let mut v = view(Phase::Stopped);
        for on in [false, true] {
            v.autostart = on;
            let Some(Row::Action { checked, label, .. }) = build(&v).action(Item::Autostart).cloned() else { panic!() };
            assert_eq!((checked, label.as_str()), (Some(on), "Start at login"));
        }
    }

    #[test]
    fn about_carries_the_version_and_the_folders_are_in_tooltips() {
        let m = build(&view(Phase::Stopped));
        assert_eq!(label(&m, Item::About), "About WittyMediaServer 0.10.0-alpha");
        let Some(Row::Action { tooltip, .. }) = m.action(Item::DataFolder) else { panic!() };
        assert_eq!(tooltip, "/data");
    }

    #[test]
    fn rows_come_in_the_same_order_and_ids_round_trip() {
        let mut v = view(Phase::Running);
        v.remote = Some(Remote { subject: "x".into(), summary: "y".into() });
        v.update = Some("1".into());
        let order: Vec<Item> = build(&v)
            .rows
            .iter()
            .filter_map(|r| if let Row::Action { item, .. } = r { Some(*item) } else { None })
            .collect();
        assert_eq!(
            order,
            [
                Item::Remote,
                Item::Update,
                Item::Open,
                Item::Toggle,
                Item::Restart,
                Item::DataFolder,
                Item::Log,
                Item::Autostart,
                Item::About,
                Item::Quit
            ]
        );
        for item in order {
            assert_eq!(Item::from_id(item.id()), Some(item));
        }
        assert_eq!(Item::from_id("nothing"), None);
    }

    #[test]
    fn truncating_counts_characters_not_bytes() {
        assert_eq!(truncate("  short  ", 10), "short");
        assert_eq!(truncate("ééééé", 3), "éé…");
    }
}
