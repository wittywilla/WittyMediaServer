// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What was found, as text for a terminal and for the report of a bug. It is in English: the repair page says the same
//! in everyone's own language, from the parts.

use super::{AREAS, DoctorReport, Issue};

impl DoctorReport {
    /// The report for a person at a terminal.
    pub fn text(&self) -> String {
        let mut b = format!("WittyMediaServer doctor, version {}\nData folder: {}\n", self.version, self.data);
        if self.server_running {
            b.push_str("A server is running on this folder.\n");
        }
        if self.issues.is_empty() {
            b.push_str(&format!("\nEverything looks fine: {} checks found nothing.\n", self.checks.len()));
            return b;
        }
        for area in AREAS {
            let mut first = true;
            for issue in self.issues.iter().filter(|i| i.area == area) {
                if first {
                    b.push_str(&format!("\n{}\n", area.title()));
                    first = false;
                }
                write_issue(&mut b, issue);
            }
        }
        b.push_str(&format!("\n{}\n", self.summary()));
        b
    }

    /// The last line.
    pub fn summary(&self) -> String {
        if self.healthy() {
            if self.notes > 0 {
                return format!(
                    "Nothing needs fixing. {} to read above. {} checks ran.",
                    count_of(self.notes, "note", "notes"),
                    self.checks.len()
                );
            }
            return format!("Nothing needs fixing. {} checks ran.", self.checks.len());
        }
        format!(
            "{} and {}. {} can be fixed by this program, and the rest need you.",
            count_of(self.problems, "problem", "problems"),
            count_of(self.warnings, "warning", "warnings"),
            self.fixable
        )
    }
}

fn write_issue(b: &mut String, i: &Issue) {
    b.push_str(&format!("\n  [{}] {}\n", i.severity.word(), i.title));
    if !i.what.is_empty() {
        b.push_str(&format!("    Found: {}\n", i.what));
    }
    if !i.fix.is_empty() {
        b.push_str(&format!("    Fix ({}): {}\n", i.safety.word(), i.fix));
    }
    for (n, s) in i.steps.iter().enumerate() {
        b.push_str(&format!("    {}. {s}\n", n + 1));
    }
    for d in i.details.iter().chain(&i.names) {
        b.push_str(&format!("      - {d}\n"));
    }
    if i.more > 0 {
        b.push_str(&format!("      ...and {} more\n", i.more));
    }
}

/// "1 problem" or "3 problems".
fn count_of(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}
