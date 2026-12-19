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

/// Every command the admin screens offer. Each runs only for an administrator, and only from a page that offered it.
pub const COMMANDS: &[Command] = &[
    cmd(
        "admin.confirm",
        "Confirm it's you",
        "Confirms the session with the password, and the sign-in code when there is one.",
    ),
    cmd("admin.settings.save", "Save settings", "Saves the settings a form shows. The item names the section."),
    cmd("admin.settings.clearPin", "Take the parents' PIN away", "Removes the parents' PIN."),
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
        "admin.update.apply",
        "Install the update",
        "Downloads, checks and installs the newest release, then restarts.",
    ),
    cmd("admin.update.installer", "Get the installer", "Downloads the installer of the newest release."),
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
];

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
    ("server.settings", "A section of the settings", &["section"]),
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
    ("server.logLines", "Lines of the log", &["level"]),
    ("server.logCrashes", "Crash reports", &[]),
    ("server.logSettings", "How the log is kept", &[]),
    ("server.healthChecks", "Health checks", &[]),
    ("server.healthNow", "What the server is doing now", &[]),
    ("server.healthDrives", "The server's drives", &[]),
    ("server.healthSystem", "The computer the server runs on", &[]),
    ("server.healthEncoders", "Hardware encoders", &[]),
    ("server.updateStatus", "Where updates stand", &[]),
    ("server.updateSettings", "How updates are looked for", &[]),
    ("server.remoteStatus", "How remote access stands", &[]),
    ("server.remoteSettings", "The settings of remote access", &[]),
    ("server.remoteTest", "Testing from outside", &[]),
    ("server.p2pStatus", "How private connections stand", &[]),
    ("server.p2pDevices", "Devices connected privately", &[]),
    ("server.p2pInvite", "Who an invitation is for", &[]),
    ("server.p2pJoin", "A code from a device", &[]),
    ("server.p2pAddDevice", "A device to add", &[]),
    ("server.p2pSettings", "The settings of private connections", &[]),
    ("server.p2pAttempts", "Recent tries to connect", &[]),
    ("server.notifyChannels", "Where notifications go", &[]),
    ("server.notifyChoices", "What an administrator hears about", &[]),
    ("server.notifyRecent", "An administrator's notifications", &[]),
];

/// The source types, for the registry that answers them.
pub(crate) static SOURCE_TYPES: LazyLock<Vec<&'static str>> = LazyLock::new(|| SOURCES.iter().map(|s| s.0).collect());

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
            description: format!("{label}, for an administrator's screens"),
            params: params
                .iter()
                .map(|name| PropSpec {
                    name: (*name).into(),
                    kind: "string".into(),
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
            assert!(c.op.starts_with("admin.") && !c.op.contains(':'), "{}", c.op);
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
