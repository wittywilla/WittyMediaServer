// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The data sources and commands of the admin screens, declared the way a module's screens file declares its own, so
//! that the pages can name them, the renderer knows to ask for them and `runCommand` knows the commands. They are the
//! server's own: declared under [`wms_screens::SERVER`], the sources are `server.<name>` and the commands are bare
//! (`admin.<area>.<action>`), as the catalogue's are, never `<module>:<name>`.

use std::sync::LazyLock;

use witty_screens::catalogue::{CommandSpec, PropSpec, SourceSpec};
use witty_screens::{ModuleUi, VERSION};

/// One command the admin screens offer.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    /// Its name, bare: `admin.<area>.<action>`.
    pub op: &'static str,
    /// What a button for it says.
    pub label: &'static str,
    /// What it does, for the reference.
    pub description: &'static str,
}

const fn cmd(op: &'static str, label: &'static str, description: &'static str) -> Command {
    Command { op, label, description }
}

/// Every command the server's own screens offer, each only from a page that offered it: `admin.*` only for an
/// administrator, `you.*` only about the person asking, and `profiles.*` only about a profile they look after. The SDK
/// catalogue's built-in commands (`settings.save`, `sessions.endOthers`, `setup.skip`, `setup.done`) are run by name
/// and never declared here again.
pub const COMMANDS: &[Command] = &[
    cmd(
        "admin.confirm",
        "Confirm it's you",
        "Confirms the session with the password, and the sign-in code when there is one.",
    ),
    cmd("admin.settings.clearPin", "Take the parents' PIN away", "Removes the parents' PIN."),
    cmd("admin.settings.clearSecret", "Take a key away", "Removes a saved key or PIN (params.key)."),
    cmd("admin.logo.set", "Choose a picture", "Shows the picture just sent (params.upload) beside the server's name."),
    cmd("admin.logo.remove", "Remove the picture", "Takes the server's own picture away."),
    cmd(
        "admin.legal.read",
        "I've read this",
        "Notes that the legal notice was read, in the wording shown (params.version).",
    ),
    cmd("admin.restart", "Restart the server", "Stops the server and starts it again."),
    cmd("admin.backup.run", "Back up now", "Makes a backup of the parts chosen, with a password when one is typed."),
    cmd("admin.backup.cancel", "Stop", "Stops the backup, check or restore that is running."),
    cmd("admin.backup.delete", "Delete a backup", "Deletes a backup file (params.name)."),
    cmd(
        "admin.backup.download",
        "Download a backup",
        "Answers a link, good for ten minutes, to download a backup (params.name).",
    ),
    cmd(
        "admin.backup.folder",
        "Choose the backup folder",
        "Chooses where backups are kept (params.folder); empty uses the default.",
    ),
    cmd(
        "admin.backup.schedule",
        "Save the backup schedule",
        "Saves how often the server backs up by itself and how many it keeps.",
    ),
    cmd(
        "admin.backup.check",
        "Check a backup",
        "Looks inside a backup (params.file, or params.upload for one just sent) before it is restored.",
    ),
    cmd(
        "admin.backup.restore",
        "Restore",
        "Brings back the parts chosen of the checked backup, once RESTORE is typed.",
    ),
    cmd(
        "admin.backup.cancelRestore",
        "Take the restore back",
        "Takes back a restore that is waiting for the server to restart.",
    ),
    cmd(
        "admin.backup.undo",
        "Go back to a copy",
        "Puts the server back to the copy kept before a restore (params.copy).",
    ),
    cmd("admin.logs.saveSettings", "Save how the log is kept", "Saves the log's level, its areas and the recorder."),
    cmd("admin.logs.save", "Keep a copy of the log", "Keeps the log as it is now as a report."),
    cmd("admin.logs.openFolder", "Open the log folder", "Opens the log folder on the server's own computer."),
    cmd("admin.logs.crashSeen", "Mark a crash seen", "Marks a crash report (params.id) as seen."),
    cmd("admin.logs.crashDelete", "Delete a crash report", "Deletes a crash report (params.id)."),
    cmd("admin.update.check", "Look for updates", "Looks for a new release now."),
    cmd(
        "admin.update.channel",
        "Choose the server's channel",
        "Chooses the channel the server's own updates come from (values.channel; empty for the running version's own).",
    ),
    cmd(
        "admin.update.apply",
        "Install the update",
        "Downloads, checks and installs the newest release, then restarts.",
    ),
    cmd(
        "admin.afterUpdate.check",
        "Look for updates again",
        "Asks the stores again for versions made for this server.",
    ),
    cmd(
        "admin.afterUpdate.update",
        "Update a module",
        "Installs the version of a module (params.module) made for this server.",
    ),
    cmd(
        "admin.afterUpdate.keepOff",
        "Keep a module off",
        "Leaves a module (params.module) off until there is a version for this server.",
    ),
    cmd(
        "admin.afterUpdate.remove",
        "Remove a module",
        "Removes a module (params.module) that doesn't run on this server, and keeps its data.",
    ),
    cmd("admin.update.installer", "Get the installer", "Downloads the installer of the newest release."),
    cmd(
        "admin.data.move",
        "Move the data",
        "Moves the data folder (params.choice, or params.path for a folder of one's own) when the server restarts.",
    ),
    cmd("admin.data.cancel", "Take the move back", "Takes back a move that waits for the next start."),
    cmd("admin.data.deleteOld", "Delete the old copy", "Deletes the copy of the data the last move kept."),
    cmd("admin.tasks.cancel", "Cancel", "Asks a running task (params.id) to stop at the next safe place."),
    cmd("admin.tasks.pause", "Pause", "Holds a running task (params.id) until it's let go on."),
    cmd("admin.tasks.resume", "Resume", "Lets a paused task (params.id) go on."),
    cmd("admin.tasks.retry", "Try again", "Does a task that failed or was stopped (params.id) again."),
    cmd("admin.tasks.forget", "Forget", "Takes a finished task (params.id) out of the history."),
    cmd("admin.tasks.clear", "Clear the history", "Forgets every finished task."),
    cmd("admin.tasks.housekeeping", "Start now", "Clears out what's no longer needed."),
    cmd("admin.tasks.start", "Start now", "Does one of a module's jobs (params.module, params.job)."),
    cmd("admin.remote.change", "Save remote access", "Saves the settings of remote access."),
    cmd("admin.remote.check", "Check remote access", "Checks each step of reaching the server from outside."),
    cmd("admin.remote.router", "Look for the router", "Looks for a router that opens a port."),
    cmd("admin.remote.certificate", "Get the certificate", "Asks for a certificate now."),
    cmd("admin.remote.clearLockouts", "Lift lockouts", "Lets people locked out by wrong passwords try again."),
    cmd("admin.remote.test", "Test from outside", "Makes a link that proves the server can be reached from outside."),
    cmd("admin.p2p.settings", "Save private connections", "Saves the settings of private connections."),
    cmd("admin.p2p.check", "Check private connections", "Checks each step of private connections."),
    cmd("admin.p2p.rotate", "Make a new server key", "Makes a new key for this server; devices connect again."),
    cmd(
        "admin.p2p.invite",
        "Make an invitation",
        "Makes a link that connects one device (params.user, password, code).",
    ),
    cmd("admin.p2p.join", "Use a code", "Takes the code a device shows (params.joinCode)."),
    cmd("admin.p2p.addDevice", "Add a device", "Adds a device by its id (params.id, name, platform)."),
    cmd("admin.p2p.removeDevice", "Remove a device", "Removes a device (params.id)."),
    cmd(
        "admin.notifications.saveChannels",
        "Save where notifications go",
        "Saves the mail server, the email and the web address.",
    ),
    cmd(
        "admin.notifications.saveChoices",
        "Save what you hear about",
        "Saves which kinds of notification this administrator gets.",
    ),
    cmd("admin.notifications.test", "Send a test", "Sends a test notification down every channel."),
    cmd("admin.notifications.read", "Mark them all read", "Marks this administrator's notifications as read."),
    cmd("admin.notifications.clear", "Clear them", "Removes this administrator's notifications."),
    cmd("admin.notifications.remove", "Remove one", "Removes one notification (params.id)."),
    cmd("admin.home.save", "Save the hub", "Saves which address in the house is called, and turns it on or off."),
    cmd("admin.home.test", "Send a test", "Makes a test call to the hub."),
    cmd("admin.home.forget", "Forget the hub", "Forgets the address and the secret."),
    cmd("admin.agents.save", "Save an agent", "Saves a custom metadata agent, or adds one."),
    cmd("admin.agents.first", "Ask this one first", "Puts a custom metadata agent (params.id) before the others."),
    cmd("admin.agents.remove", "Remove an agent", "Removes a custom metadata agent (params.id)."),
    cmd("admin.agents.test", "Try an agent", "Asks a custom metadata agent about a title (params.title, year)."),
    cmd("admin.title.save", "Save details", "Saves a title's details (item: the title); what changes is locked."),
    cmd("admin.legal.save", "Save your notice", "Saves the owner's own notice and contact, shown on the Legal page."),
    cmd(
        "you.confirm",
        "Confirm it's you",
        "Confirms the session with the password, and the sign-in code when there is one.",
    ),
    cmd("you.names", "Save name and picture", "Saves the person's own names (adults) and picture."),
    cmd("you.corner", "Choose the corner", "Chooses whether the corner shows the username or the profile name."),
    cmd("you.playing", "Save what the player does", "Saves the person's own choices about watching and playing."),
    cmd("you.watched.nfo", "Read NFO files", "Marks the movies and episodes as watched whose NFO files say so."),
    cmd(
        "you.time.ask",
        "Ask for more time",
        "Asks whoever looks after this profile for more time today (params.minutes).",
    ),
    cmd("you.title.ask", "Ask for a title", "Asks whoever looks after this profile for one title."),
    cmd("you.parent.time", "Give more time", "Gives this profile more time today, with a parent's PIN or password."),
    cmd("you.parent.limits", "Save limits", "Sets this profile's ages and times, with a parent's PIN or password."),
    cmd("you.password", "Change password", "Changes the person's own password; other devices are signed out."),
    cmd("you.twoFactor.start", "Set up two-step sign-in", "Makes a new secret for an authenticator app and shows it."),
    cmd("you.twoFactor.on", "Turn on two-step sign-in", "Turns two-step sign-in on with a code from the app."),
    cmd("you.twoFactor.off", "Turn off two-step sign-in", "Turns two-step sign-in off."),
    cmd(
        "you.away.invite",
        "Connect a device",
        "Makes an invitation for one device, as the person or a profile they look after.",
    ),
    cmd("you.away.remove", "Remove a device", "Takes one of the person's devices off the list (params.id)."),
    cmd("you.pair.check", "Check a TV's code", "Says which device shows a code (params.code)."),
    cmd("you.pair.answer", "Sign in a TV", "Signs in, or refuses, the device that shows a code."),
    cmd(
        "you.notifications.open",
        "Open a notification",
        "Marks one notification read and opens what it is about (params.id).",
    ),
    cmd("you.notifications.read", "Mark all read", "Marks the person's notifications as read."),
    cmd("you.notifications.clear", "Clear all", "Removes the person's notifications."),
    cmd("you.notifications.remove", "Clear one", "Removes one notification (params.id)."),
    cmd(
        "you.notifications.choices",
        "Save what you're told about",
        "Saves which kinds of notification the person gets.",
    ),
    cmd("profiles.add", "Add a person", "Adds a profile of a kind the person looks after."),
    cmd("admin.look.everyone", "Save for everyone", "Chooses the look and theme of those who chose none."),
    cmd("admin.look.policy", "Save what is required", "Sets the required themes and looks, and own themes."),
    cmd("admin.look.delete", "Delete a theme", "Deletes a theme everyone has (params.id)."),
    cmd("admin.look.import", "Bring a theme", "Adds the theme package just sent for everyone."),
    cmd("you.look.choose", "Save look and theme", "Chooses the person's own look and theme."),
    cmd("you.look.reset", "Use everyone's look", "Forgets the person's own choice of look."),
    cmd("you.look.colours", "Save colors", "Sets the person's own colors over the theme."),
    cmd("you.look.resetColours", "Use the theme's colors", "Takes the person's own colors away."),
    cmd("you.look.make", "Make a theme", "Keeps a theme made from a few colors, for the person."),
    cmd("you.look.import", "Bring a theme", "Adds the theme package just sent, for the person."),
    cmd("you.look.delete", "Delete my theme", "Deletes one of the person's own themes (params.id)."),
    cmd("profiles.names", "Save name and picture", "Saves a profile's names and picture (item: the profile)."),
    cmd("profiles.password", "Save a password", "Gives a profile a new password or PIN (item: the profile)."),
    cmd("profiles.removePassword", "Remove the password", "Lets a Kids or Guest profile sign in with a tap at home."),
    cmd(
        "profiles.see",
        "Save what they see",
        "Saves a profile's ages, libraries, genres and tags (item: the profile).",
    ),
    cmd(
        "profiles.content",
        "Save content filters",
        "Chooses a Kids or Guest profile's content filters (item: the profile).",
    ),
    cmd("profiles.genre", "Choose a genre", "Hides a genre, shows only the chosen ones, or lets it go."),
    cmd("profiles.title", "Choose a title", "Shows a title or a collection always, never, or by its rating."),
    cmd("profiles.find", "Find a title", "Looks titles up by their names (item: the profile)."),
    cmd("profiles.forget", "Forget the report", "Forgets what a profile watched and was refused (params.account)."),
    cmd("profiles.do", "Save what they can do", "Saves what a profile may do (item: the profile)."),
    cmd("profiles.anew", "Start the limits anew", "Gives a profile whose limits can't be read new, strict ones."),
    cmd("profiles.time", "Save screen time", "Saves a profile's daily allowance and hours (item: the profile)."),
    cmd("profiles.extra", "Give more time", "Gives a profile more time today (params.account, params.minutes)."),
    cmd("profiles.noTime", "Say no", "Says no to the extra time a profile asked for (params.account)."),
    cmd(
        "profiles.answerTitle",
        "Answer a request",
        "Says yes or no to a title a profile asked for (params.account, params.request, params.answer, params.title).",
    ),
    cmd("profiles.askedFind", "Find another title", "Looks up what a profile meant, by its name (item: the profile)."),
    cmd("profiles.remove", "Remove a profile", "Removes a profile and its watch history (params.account)."),
    cmd(
        "profiles.house",
        "Save for the household",
        "Saves the parents' PIN, the ratings country and who manages Kids profiles.",
    ),
    cmd("profiles.clearPin", "Remove the parents' PIN", "Removes the parents' PIN."),
];

/// The name of the upload action that sends the picture beside the server's name, on `admin/settings/general`.
pub const LOGO_UPLOAD: &str = "server-picture";

/// The page the backup upload is on.
pub const BACKUP_SCREEN: &str = "admin/backup";

/// The name of the upload action that sends a backup from another computer, on [`BACKUP_SCREEN`].
pub const BACKUP_UPLOAD: &str = "backup-file";

/// Whether `op` is one of the admin commands.
pub fn is_command(op: &str) -> bool {
    COMMANDS.iter().any(|c| c.op == op)
}

/// Every data source, with the parameters it takes.
const SOURCES: &[(&str, &str, &[&str])] = &[
    ("server.confirmFields", "The password to confirm", &[]),
    ("server.settingsFound", "Settings that a search finds", &["filterable"]),
    ("server.settings", "A section of the settings", &["section"]),
    ("server.editFields", "A title's details to edit", &["title"]),
    ("server.backupJob", "What a backup job is doing", &[]),
    ("server.backupParts", "What a backup holds", &[]),
    ("server.backupFiles", "The backups there are", &[]),
    ("server.backupCheck", "Which backup to check", &[]),
    ("server.backupUpload", "Sending a backup from another computer", &[]),
    ("server.backupRestore", "A checked backup", &[]),
    ("server.backupSafety", "Copies kept before a restore", &[]),
    ("server.backupSchedule", "The backup schedule", &[]),
    ("server.backupFolder", "Where backups are kept", &[]),
    ("server.logSummary", "The server's log at a glance", &[]),
    ("server.logBundle", "What the bundle for a bug report would hold", &["days", "sanitize"]),
    ("server.logLines", "Lines of the log", &["level", "session", "kind"]),
    ("server.logCrashes", "Crash reports", &[]),
    ("server.logSettings", "How the log is kept", &[]),
    ("server.healthChecks", "Health checks", &[]),
    ("server.healthNow", "What the server is doing now", &[]),
    ("server.healthDrives", "The server's drives", &[]),
    ("server.healthSystem", "The computer the server runs on", &[]),
    ("server.healthEncoders", "Hardware encoders", &[]),
    ("server.healthOwner", "The owner's own notice", &[]),
    ("server.dataNow", "Where the data is", &[]),
    ("server.dataPlaces", "Places the data can move to", &[]),
    ("server.dataCustom", "A folder of one's own for the data", &[]),
    ("server.tasksNow", "What the server is doing by itself", &[]),
    ("server.tasksRecent", "What the server did lately", &[]),
    ("server.tasksHistory", "Finished tasks, a page at a time", &[]),
    ("server.tasksJobs", "The regular jobs", &[]),
    ("server.updateStatus", "Where updates stand", &[]),
    ("server.updateSettings", "How updates are looked for", &[]),
    ("server.updateChannel", "Which channel the server's own updates come from", &[]),
    ("server.remoteStatus", "How remote access stands", &[]),
    ("server.remoteSignIns", "How safe signing in is", &[]),
    ("server.remoteSettings", "The settings of remote access", &[]),
    ("server.remoteTest", "Testing from outside", &[]),
    ("server.p2pStatus", "How private connections stand", &[]),
    ("server.p2pDevices", "Devices connected privately", &[]),
    ("server.p2pInvite", "Who an invitation is for", &[]),
    ("server.p2pJoin", "A code from a device", &[]),
    ("server.p2pAddDevice", "A device to add", &[]),
    ("server.p2pSettings", "The settings of private connections", &[]),
    ("server.p2pAttempts", "Recent tries to connect", &[]),
    ("server.agent", "A custom metadata agent", &["agent"]),
    ("server.agentTry", "What to ask a custom metadata agent", &["agent"]),
    ("server.notifyChannels", "Where notifications go", &[]),
    ("server.notifyChoices", "What an administrator hears about", &[]),
    ("server.notifyRecent", "An administrator's notifications", &[]),
    ("server.homeAutomation", "The hub in the house", &[]),
    ("server.youTasksNow", "What the server is doing, as you may see it", &[]),
    ("server.youTasksPast", "What the server did, as you may see it", &[]),
    ("server.youLookChoose", "Your look and theme", &[]),
    ("server.youColours", "Your colors", &[]),
    ("server.youThemes", "Your own themes", &[]),
    ("server.youThemeMaker", "Making a theme", &[]),
    ("server.youThemeImport", "Bringing a theme", &[]),
    ("server.looksEveryone", "The look and theme for everyone", &[]),
    ("server.looksPolicy", "What looks and themes are required", &[]),
    ("server.looksThemes", "Themes for everyone", &[]),
    ("server.looksImport", "Bringing a theme for everyone", &[]),
    ("server.youFound", "Settings of yours that a search finds", &["filterable"]),
    ("server.youConfirm", "The password to confirm", &[]),
    ("server.youNames", "Your name and picture", &[]),
    ("server.youCorner", "What the corner shows", &[]),
    ("server.youSkips", "What the player skips for you", &[]),
    ("server.youContent", "What the player does about marked content", &[]),
    ("server.youShown", "What is shown to you", &[]),
    ("server.youToday", "Your screen time today", &[]),
    ("server.youAskTitle", "Asking a parent for a title", &[]),
    ("server.youAsked", "What you asked a parent for", &[]),
    ("server.youMoreTime", "More time today, from a parent", &[]),
    ("server.youLimits", "The ages and times a parent sets", &[]),
    ("server.youPassword", "A new password", &[]),
    ("server.youCode", "A code from an authenticator app", &[]),
    ("server.youDevices", "Where you are signed in", &[]),
    ("server.youAway", "Your devices away from home", &[]),
    ("server.youInvite", "Who a device signs in as", &[]),
    ("server.youPairCode", "A TV's code", &[]),
    ("server.youPair", "Signing in a TV", &[]),
    ("server.youNotes", "Your notifications", &[]),
    ("server.youChoices", "What you're told about", &[]),
    ("server.profileList", "The profiles you look after", &[]),
    ("server.profileNew", "A new profile", &[]),
    ("server.profileHouse", "The household's parental settings", &[]),
    ("server.profileName", "A profile's name and picture", &["account"]),
    ("server.profilePassword", "A profile's new password", &["account"]),
    ("server.profileSee", "What a profile sees", &["account"]),
    ("server.profileContent", "A profile's content filters", &["account"]),
    ("server.profileUnknownRatings", "Titles a profile's age limit hides for a rating nobody knows", &["account"]),
    ("server.profileUnread", "Whether a profile's limits can't be read", &["account"]),
    ("server.profileDo", "What a profile can do", &["account"]),
    ("server.profileTime", "A profile's screen time", &["account"]),
    ("server.profileToday", "A profile's screen time today", &["account"]),
    ("server.profileGenres", "A profile's genres", &["account"]),
    ("server.profilePicked", "Titles chosen for a profile", &["account"]),
    ("server.profileCollections", "Collections chosen for a profile", &["account"]),
    ("server.profileFind", "Looking a title up for a profile", &["account"]),
    ("server.profileFound", "Titles found for a profile", &["account", "words"]),
    ("server.profileAsked", "Titles a profile may have asked for", &["account", "words"]),
    ("server.profileAskedFind", "Looking up what a profile asked for", &["account", "words"]),
    ("server.profileAskedFound", "Titles found for what a profile asked for", &["account", "words"]),
    ("server.profileDays", "A profile's screen time lately", &["account"]),
    ("server.profileWatched", "What a profile watched lately", &["account"]),
    ("server.profileRefused", "What a profile was refused lately", &["account"]),
];

/// Whether a source is one of the pages about people (`you` and `profiles`), which answer for everyone.
fn for_people(kind: &str) -> bool {
    kind.starts_with("server.you") || kind.starts_with("server.profile")
}

/// The administrator's source types, for the registry that answers them.
pub(crate) static SOURCE_TYPES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| SOURCES.iter().map(|s| s.0).filter(|k| !for_people(k)).collect());

/// The people pages' source types.
pub(crate) static PEOPLE_SOURCE_TYPES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| SOURCES.iter().map(|s| s.0).filter(|k| for_people(k)).collect());

/// The screens' data sources and commands, as a module's screens file would declare them, under the server's own name.
/// Register it with the screens so that pages may name them and the commands are known.
pub fn declaration() -> ModuleUi {
    let sources = SOURCES
        .iter()
        .map(|(kind, label, params)| SourceSpec {
            kind: (*kind).into(),
            label: (*label).into(),
            yields: vec!["view".into()],
            card_style: "tile".into(),
            description: format!("{label}, for the server's own screens"),
            params: params
                .iter()
                .map(|name| PropSpec {
                    name: (*name).into(),
                    kind: if *name == "filterable" { "bool" } else { "string" }.into(),
                    label: (*name).into(),
                    ..PropSpec::default()
                })
                .collect(),
            ..SourceSpec::default()
        })
        .collect();
    let commands = COMMANDS
        .iter()
        .map(|c| CommandSpec {
            op: c.op.into(),
            label: c.label.into(),
            description: c.description.into(),
            ..CommandSpec::default()
        })
        .collect();
    ModuleUi { sdui: VERSION, module: wms_screens::SERVER.into(), sources, commands, ..ModuleUi::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_bare_and_named_for_their_area() {
        for c in COMMANDS {
            let area = ["admin.", "you.", "profiles."].iter().any(|a| c.op.starts_with(a));
            assert!(area && !c.op.contains(':'), "{}", c.op);
            assert!(witty_screens::catalogue::command(c.op).is_none(), "{} is the catalogue's", c.op);
        }
        for (kind, _, _) in SOURCES {
            assert!(kind.starts_with("server."), "{kind}");
        }
        let mut ops: Vec<&str> = COMMANDS.iter().map(|c| c.op).collect();
        ops.sort_unstable();
        ops.dedup();
        assert_eq!(ops.len(), COMMANDS.len(), "an op is listed twice");
    }
}
