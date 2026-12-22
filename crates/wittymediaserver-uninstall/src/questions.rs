// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the uninstaller asks, and what it says when it's done.

use wms_update::uninstall::{Args, Group, Options, Outcome, Plan, size};

/// How many lines of a list fit in a dialog. All of it is in the report.
const LINES: usize = 30;

/// What was found on this computer, as far as the questions need it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Found {
    /// Anything of ours at all.
    pub anything: bool,
    /// How many bytes the library, accounts and settings take, when there are any.
    pub data: Option<u64>,
    /// The same of recorded TV.
    pub recordings: Option<u64>,
    /// The same of backups.
    pub backups: Option<u64>,
}

impl Found {
    /// What a plan found.
    pub fn in_plan(plan: &Plan) -> Found {
        let of = |group| plan.has(group).then(|| plan.bytes(group));
        Found {
            anything: !plan.items.is_empty(),
            data: of(Group::Data),
            recordings: of(Group::Recordings),
            backups: of(Group::Backups),
        }
    }
}

/// One question. The first button is what Enter means, so it never deletes what someone might want back; the last is
/// what Escape means, and always stops the whole thing.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    pub text: String,
    pub buttons: &'static [&'static str],
}

/// Asks what wasn't answered on the command line. `ask` gives the button chosen, or `None` for a closed dialog. The
/// answer is what to remove, or `None` when nothing is to happen.
pub fn put<E>(
    found: Found,
    args: &Args,
    mut ask: impl FnMut(&Question) -> Result<Option<usize>, E>,
) -> Result<Option<Options>, E> {
    let mut wanted = args.options;
    let first = Question {
        title: "Remove WittyMediaServer from this computer?",
        text: "This removes the program, its background service, its shortcuts and anything that starts it.\n\nYour movies, shows, music, photos, books and games are never touched.".into(),
        buttons: &["Remove", "Cancel"],
    };
    if ask(&first)? != Some(0) {
        return Ok(None);
    }
    let mut also = |title, text: String, answer: &mut bool| -> Result<bool, E> {
        let chosen = ask(&Question { title, text, buttons: &["Keep", "Delete", "Cancel"] })?;
        *answer = chosen == Some(1);
        Ok(matches!(chosen, Some(0 | 1)))
    };
    if let Some(bytes) = found.data
        && !args.keep_data
        && !wanted.remove_data
    {
        let text = format!(
            "This is your watch progress, artwork, logs, caches, game saves and downloaded modules ({}).\n\nKeep them, and they're still there if you install it again.",
            size(bytes)
        );
        if !also("Also delete your library, accounts and settings?", text, &mut wanted.remove_data)? {
            return Ok(None);
        }
    }
    if let Some(bytes) = found.recordings
        && !wanted.remove_recordings
    {
        let text = format!("They take {}. Keep them, and they stay where they are.", size(bytes));
        if !also("Also delete your recorded TV?", text, &mut wanted.remove_recordings)? {
            return Ok(None);
        }
    }
    if let Some(bytes) = found.backups
        && !wanted.remove_backups
    {
        let text =
            format!("They take {}. Keep them, and you can restore from them after installing it again.", size(bytes));
        if !also("Also delete your backups?", text, &mut wanted.remove_backups)? {
            return Ok(None);
        }
    }
    Ok(Some(wanted))
}

/// The start of a list, for a dialog that has to fit on the screen.
pub fn shorten(text: &str) -> String {
    match text.match_indices('\n').nth(LINES - 1) {
        Some((at, _)) if at + 1 < text.len() => format!("{}\n…", &text[..at]),
        _ => text.trim_end().to_owned(),
    }
}

/// The last dialog's title for how it went.
pub fn verdict(ok: bool) -> &'static str {
    if ok { "WittyMediaServer was removed" } else { "Some of WittyMediaServer couldn't be removed" }
}

/// The last dialog's text.
pub fn result(outcome: &Outcome, report: Option<&std::path::Path>) -> String {
    let mut text = shorten(&outcome.report());
    if let Some(path) = report {
        text.push_str(&format!("\n\nThe full list is in {}", path.display()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Found = Found { anything: true, data: Some(5 << 30), recordings: Some(1 << 20), backups: Some(9) };

    /// Answers with these buttons, and says what was asked.
    fn put_with(found: Found, args: &Args, answers: &[Option<usize>]) -> (Option<Options>, Vec<&'static str>) {
        let (mut asked, mut answers) = (Vec::new(), answers.iter());
        let got = put::<()>(found, args, |q| {
            assert_eq!(*q.buttons.last().expect("buttons"), "Cancel");
            assert_ne!(q.buttons[0], "Delete", "Enter never deletes");
            asked.push(q.title);
            Ok(*answers.next().expect("no more questions than answers"))
        });
        (got.expect("asked"), asked)
    }

    #[test]
    fn what_someone_might_want_back_is_kept_unless_they_say_so() {
        let (got, asked) = put_with(ALL, &Args::default(), &[Some(0), Some(0), Some(0), Some(0)]);
        assert_eq!((got, asked.len()), (Some(Options::default()), 4));
        let (got, _) = put_with(ALL, &Args::default(), &[Some(0), Some(1), Some(0), Some(1)]);
        assert_eq!(got, Some(Options { remove_data: true, remove_recordings: false, remove_backups: true }));
    }

    #[test]
    fn cancel_or_a_closed_dialog_stops_everything_at_any_question() {
        for at in 0..4 {
            for no in [None, Some(if at == 0 { 1 } else { 2 })] {
                let mut answers = vec![Some(0); at];
                answers.push(no);
                let (got, asked) = put_with(ALL, &Args::default(), &answers);
                assert!(got.is_none() && asked.len() == at + 1, "question {at}: {no:?}");
            }
        }
    }

    #[test]
    fn only_what_is_there_and_not_yet_answered_is_asked() {
        let program = Found { anything: true, ..Found::default() };
        assert_eq!(put_with(program, &Args::default(), &[Some(0)]).1.len(), 1);
        let keep = Args { keep_data: true, ..Args::default() };
        assert_eq!(put_with(ALL, &keep, &[Some(0), Some(0), Some(0)]).1.len(), 3);
        let all = Options { remove_data: true, remove_recordings: true, remove_backups: true };
        let told = Args { options: all, ..Args::default() };
        assert_eq!(put_with(ALL, &told, &[Some(0)]).0, Some(all));
    }

    #[test]
    fn a_long_list_is_cut_for_the_screen() {
        assert_eq!(shorten("one\ntwo\n"), "one\ntwo");
        let long = "line\n".repeat(100);
        let short = shorten(&long);
        assert!(short.lines().count() == LINES + 1 && short.ends_with('…'), "{short}");
    }
}
