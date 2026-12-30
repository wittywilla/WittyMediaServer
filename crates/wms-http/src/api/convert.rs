// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library between what lies beside the media and `.wittyinfo` files (RT4-162 to RT4-164).

use std::sync::{Arc, PoisonError};

use axum::http::StatusCode;
use witty_client_api::types as api;
use wms_api::Problem;
use wms_core::{LibraryKind, TaskSpec, Unfinished};
use wms_library::{ConvertOptions, ConvertReport, StopFlag};

use super::{library_problem, problem};
use crate::{App, scan::Formats};

fn int(n: i64) -> i64 {
    n.max(0)
}

/// The formats a run converts, taken until it ends.
struct Taken(Arc<Formats>, Vec<&'static str>);

impl Taken {
    /// Takes the formats, or nothing when a run has one of them.
    fn take(running: &Arc<Formats>, formats: &[&'static str]) -> Option<Taken> {
        let mut now = running.lock().unwrap_or_else(PoisonError::into_inner);
        if formats.iter().any(|f| now.contains(f)) {
            return None;
        }
        now.extend(formats);
        Some(Taken(Arc::clone(running), formats.to_vec()))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        now.retain(|f| !self.1.contains(f));
    }
}

/// The libraries a request names. One that isn't an id is wrong, and never the same as naming none.
fn library_ids(asked: &[String]) -> Result<Vec<i64>, Problem> {
    asked
        .iter()
        .map(|id| {
            id.parse().map_err(|_| Problem::from(witty_client_api::Invalid::new("/libraries", "isn't a library's id")))
        })
        .collect()
}

impl App {
    /// The libraries a request names, or every one of films, shows, videos or music; ones that don't exist are left out.
    async fn convert_libraries(&self, asked: Option<Vec<i64>>) -> Result<Vec<i64>, Problem> {
        let all = self.core.libraries_for_server().await.map_err(problem)?;
        let usable = |k: &LibraryKind| {
            matches!(
                k,
                LibraryKind::Movies
                    | LibraryKind::Discs
                    | LibraryKind::Shows
                    | LibraryKind::Anime
                    | LibraryKind::Videos
                    | LibraryKind::Music
            )
        };
        Ok(all
            .into_iter()
            .filter(|l| usable(&l.kind) && asked.as_ref().is_none_or(|a| a.contains(&l.id)))
            .map(|l| l.id)
            .collect())
    }

    pub(super) async fn convert_counts(&self, libraries: Option<String>) -> Result<api::ConvertCountsAnswer, Problem> {
        let asked = match libraries.as_deref().filter(|s| !s.is_empty()) {
            None => None,
            Some(list) => Some(
                list.split(',')
                    .map(|n| {
                        n.trim().parse::<i64>().map_err(|_| {
                            Problem::new(
                                StatusCode::UNPROCESSABLE_ENTITY,
                                "bad_libraries",
                                "Libraries are numbers separated by commas",
                            )
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ),
        };
        let ids = self.convert_libraries(asked).await?;
        let c = self.library.convert_counts(&ids).await.map_err(library_problem)?;
        let settings = self.core.settings().await.map_err(problem)?;
        Ok(api::ConvertCountsAnswer {
            can_write: c.libraries > c.read_only_libraries,
            save_metadata: settings.save_metadata,
            counts: api::ConvertCounts {
                titles: int(c.titles),
                with_nfo: int(c.with_nfo),
                with_art: int(c.with_art),
                with_skips: int(c.with_skips),
                with_previews: int(c.with_previews),
                with_info: int(c.with_info),
                shows: int(c.shows),
                shows_with_info: int(c.shows_with_info),
                shows_with_nfo: int(c.shows_with_nfo),
                songs: int(c.songs),
                songs_with_lyrics: int(c.songs_with_lyrics),
                songs_with_info: int(c.songs_with_info),
                albums: int(c.albums),
                albums_with_art: int(c.albums_with_art),
                albums_with_info: int(c.albums_with_info),
                libraries: int(c.libraries),
                read_only_libraries: int(c.read_only_libraries),
            },
        })
    }

    pub(super) async fn convert_report(&self, task: &str) -> Result<api::ConvertReport, Problem> {
        let id: i64 = task.parse().map_err(|_| Problem::not_found())?;
        let r =
            self.library.convert_report_of(id).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?.report;
        Ok(api::ConvertReport {
            titles: int(r.titles),
            shows: int(r.shows),
            converted: int(r.converted),
            titles_converted: int(r.titles_converted),
            shows_converted: int(r.shows_converted),
            songs: int(r.songs),
            songs_converted: int(r.songs_converted),
            albums: int(r.albums),
            albums_converted: int(r.albums_converted),
            unchanged: int(r.unchanged),
            failed: int(r.failed),
            retired: int(r.retired),
            previews: int(r.previews),
            previews_left: int(r.previews_left),
            left: r.left.into_iter().map(|l| api::ConvertLeft { title: l.title, why: l.why }).collect(),
        })
    }

    pub(super) async fn convert_start(&self, by: i64, body: api::ConvertStart) -> Result<api::ConvertStarted, Problem> {
        let again = serde_json::to_string(&body).ok();
        let spread = match body.direction.as_str() {
            "gather" => false,
            "spread" => true,
            _ => {
                return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "bad_direction", "Say gather or spread")
                    .field("/direction"));
            }
        };
        let format = match body.format.as_deref() {
            None | Some("") => None,
            Some(f @ ("wittyinfo" | "wittyaudio")) => Some(f.to_owned()),
            Some(_) => {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "bad_format",
                    "Say wittyinfo or wittyaudio",
                )
                .field("/format"));
            }
        };
        let settings = self.core.settings().await.map_err(problem)?;
        if spread && !settings.save_metadata {
            return Err(Problem::new(
                StatusCode::CONFLICT,
                "saving_off",
                "Turn on saving metadata beside the media first: spreading writes there",
            ));
        }
        let ids = self.convert_libraries(body.libraries.map(|l| library_ids(&l)).transpose()?).await?;
        let sources = self.scan.sources().await.map_err(problem)?;
        let wanted: &[&'static str] = match format.as_deref() {
            Some("wittyinfo") => &["wittyinfo"],
            Some(_) => &["wittyaudio"],
            None => &["wittyinfo", "wittyaudio"],
        };
        let taken = Taken::take(&self.scan.shared.work.formats, wanted).ok_or_else(|| {
            Problem::new(
                StatusCode::CONFLICT,
                "converting",
                "A conversion of these files is running. Wait until it's done.",
            )
        })?;
        let options = ConvertOptions {
            subtitles: body.subtitles.unwrap_or(false),
            previews: body.previews.unwrap_or(false),
            unsure_previews: body.unsure_previews.unwrap_or(false),
            tools: self.scan.shared.tools.clone(),
            retire: body.retire.unwrap_or(false),
            beside: settings.writes_wittyinfo(),
            tool_version: env!("CARGO_PKG_VERSION").into(),
            at: jiff::Timestamp::now().to_string(),
            format: format.clone(),
        };
        let (me, stop) = (self.library.clone(), StopFlag::default());
        let keeper = self.library.clone();
        let (send, receive) = tokio::sync::oneshot::channel::<ConvertReport>();
        let (run_ids, kept_ids) = (ids.clone(), ids.clone());
        let title = if spread {
            "Writing .wittyinfo files out beside the media"
        } else {
            "Gathering files into .wittyinfo files"
        };
        let task = self
            .core
            .start_task(
                TaskSpec { by: Some(by), can_pause: true, again, ..TaskSpec::new("convert", title) },
                move |progress| async move {
                    let _taken = taken;
                    let told = |done: usize, total: usize, _what: &str| {
                        if progress.check().is_err() {
                            stop.stop();
                        }
                        progress.report_count(
                            i64::try_from(done).unwrap_or(i64::MAX),
                            i64::try_from(total).unwrap_or(i64::MAX),
                            "titles",
                        );
                    };
                    let r = if spread {
                        me.spread_info(&run_ids, &options, &sources, &stop, &told).await
                    } else {
                        me.gather_info(&run_ids, &options, &stop, &told).await
                    };
                    match r {
                        Ok(report) => {
                            let said = format!(
                                "{} converted, {} unchanged, {} failed",
                                report.converted, report.unchanged, report.failed
                            );
                            let _ = send.send(report);
                            if progress.check().is_err() { Err(Unfinished::Cancelled) } else { Ok(said) }
                        }
                        Err(e) => Err(Unfinished::Failed(e.to_string())),
                    }
                },
            )
            .await
            .map_err(problem)?;
        let id = task.id;
        tokio::spawn(async move {
            if let Ok(report) = receive.await
                && let Err(error) = keeper.convert_report_keep(id, &kept_ids, &report).await
            {
                tracing::warn!(task = id, %error, "a conversion's report couldn't be kept");
            }
        });
        Ok(api::ConvertStarted {
            task: id.to_string(),
            libraries: ids.iter().map(i64::to_string).collect(),
            format: format.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_converted_by_one_run_at_a_time() {
        let running = Arc::new(Formats::default());
        let info = Taken::take(&running, &["wittyinfo"]);
        assert!(info.is_some());
        assert!(Taken::take(&running, &["wittyinfo", "wittyaudio"]).is_none(), "one of the two is taken");
        let audio = Taken::take(&running, &["wittyaudio"]);
        assert!(audio.is_some(), "the refused run took nothing");
        drop((info, audio));
        assert!(Taken::take(&running, &["wittyinfo", "wittyaudio"]).is_some());
    }
}
