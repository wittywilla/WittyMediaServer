// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Libraries, as records.

use axum::response::Response;
use wms_api::{Outcome, Problem, rt::Upload, server::LibrariesApi};
use wms_core as core;
use wms_library as lib;
use wms_scan::sidecars::others::{OthersFiles, others_files};

use super::wittyinfo::{self, ImageChange};
use super::*;
use crate::{App, Caller};

fn library(l: core::Library, titles: i64) -> Library {
    // The same words on both sides.
    let kind = serde_json::from_value(serde_json::Value::from(l.kind.word())).unwrap_or(LibraryKind::Unknown);
    let folders = (!l.folders.is_empty()).then_some(l.folders);
    Library { id: l.id.to_string(), name: l.name, kind, folders, titles, created_at: when(l.created_at) }
}

fn kind(kind: LibraryKind) -> Result<core::LibraryKind, Problem> {
    let word = serde_json::to_value(kind).ok();
    // The contract's checks have refused a word it doesn't know already.
    word.as_ref().and_then(|w| w.as_str()).and_then(core::LibraryKind::from_word).ok_or_else(Problem::not_found)
}

fn draft(l: LibraryInput) -> Result<core::LibraryDraft, Problem> {
    Ok(core::LibraryDraft { name: l.name, kind: kind(l.kind)?, folders: l.folders })
}

impl App {
    /// Refuses folders on another machine, unless the library has them already: those were chosen where it was allowed.
    fn new_folders(&self, caller: &Caller, folders: &[String], already: &[String]) -> Result<(), Problem> {
        let mut new = folders.iter().enumerate().filter(|(_, f)| !already.iter().any(|a| a.trim() == f.trim()));
        new.try_for_each(|(i, f)| self.admin_path(caller, f, &format!("/folders/{i}")))
    }

    /// Refuses a kind of library that only a module can scan while no installed module does. One that is turned off
    /// counts: a scan says to turn it on.
    async fn scannable(&self, kind: core::LibraryKind) -> Result<(), Problem> {
        let Some(modules) = self.modules.as_ref().filter(|_| !lib::own_scan(kind.word())) else { return Ok(()) };
        if modules.scanned_by(kind.word()).await.map_err(|e| Problem::internal(&e))?.is_some() {
            return Ok(());
        }
        Err(Problem::new(StatusCode::CONFLICT, "no_module", "A module is needed for this kind of library")
            .detail("Install a module that knows these files first, then add the library."))
    }

    /// Before the first files are written beside the media: where another program keeps its own, and nobody has chosen
    /// yet, nothing is written there. An app that asks first has saved the answer already.
    async fn keep_off_others(&self, folders: &[String]) -> Result<(), Problem> {
        if self.sidecars_decided().await? || !self.others_in(folders.to_vec()).await?.any() {
            return Ok(());
        }
        let off = core::SettingsChange { save_metadata: Some(false), ..core::SettingsChange::default() };
        self.core.change_settings(off).await.map_err(problem)?;
        tracing::info!(
            "another program's files lie beside the media, so nothing is written there until somebody says so"
        );
        Ok(())
    }

    /// Whether somebody asked for nothing to be written into one of these folders. It is asked for once.
    fn asked_to_keep_off(&self, folders: &[String]) -> bool {
        let mut kept = self.keep_off.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        kept.retain(|_, until| *until > now);
        // Every one of them is taken out, not only the first that is found.
        folders.iter().filter(|f| kept.remove(f.trim()).is_some()).count() > 0
    }

    /// Whether anybody ever chose about files beside the media.
    async fn sidecars_decided(&self) -> Result<bool, Problem> {
        Ok(!self.core.stored(vec!["saveMetadata".into()]).await.map_err(problem)?.is_empty())
    }

    async fn others_in(&self, folders: Vec<String>) -> Result<OthersFiles, Problem> {
        let folders: Vec<std::path::PathBuf> = folders.iter().map(|f| f.trim().into()).collect();
        let look = move || others_files(&folders, std::time::Duration::from_secs(5));
        tokio::task::spawn_blocking(look).await.map_err(|e| Problem::internal(&e))
    }

    async fn with_titles(&self, viewer: &core::Viewer, l: core::Library) -> Result<Library, Problem> {
        let counts = self.library.title_counts(viewer).await.map_err(library_problem)?;
        let titles = counts.get(&l.id).copied().unwrap_or(0);
        Ok(library(l, titles))
    }
}

impl LibrariesApi for App {
    async fn list_libraries(&self, caller: Caller) -> Outcome<LibraryList> {
        let viewer = caller.viewer()?;
        let libraries = self.core.libraries(viewer).await.map_err(problem)?;
        let counts = self.library.title_counts(viewer).await.map_err(library_problem)?;
        let counted = |l: core::Library| {
            let titles = counts.get(&l.id).copied().unwrap_or(0);
            library(l, titles)
        };
        Ok(LibraryList { libraries: libraries.into_iter().map(counted).collect() }.into())
    }

    async fn create_library(&self, caller: Caller, body: LibraryInput) -> Outcome<Library> {
        self.new_folders(&caller, &body.folders, &[])?;
        self.scannable(kind(body.kind)?).await?;
        self.keep_off_others(&body.folders).await?;
        let keep_off = self.asked_to_keep_off(&body.folders);
        let made = self.core.create_library(draft(body)?).await.map_err(problem)?;
        if keep_off {
            self.choose_read_only(&made.id.to_string(), true).await?;
        }
        self.scan_after_change(made.id).await;
        Ok(library(made, 0).into())
    }

    async fn add_library_folders(&self, caller: Caller, body: LibraryFoldersInput) -> Outcome<Library> {
        self.new_folders(&caller, &body.folders, &[])?;
        self.scannable(kind(body.kind)?).await?;
        self.keep_off_others(&body.folders).await?;
        let keep_off = self.asked_to_keep_off(&body.folders);
        let add = core::FoldersDraft {
            kind: kind(body.kind)?,
            folders: body.folders,
            name: body.name,
            grouping: body.grouping.map(super::settings::grouping),
        };
        let library_now = self.core.add_library_folders(add).await.map_err(problem)?;
        if keep_off {
            self.choose_read_only(&library_now.id.to_string(), true).await?;
        }
        self.scan_after_change(library_now.id).await;
        Ok(self.with_titles(caller.viewer()?, library_now).await?.into())
    }

    async fn check_library_folders(&self, caller: Caller, body: FolderCheckInput) -> Outcome<FolderCheck> {
        self.new_folders(&caller, &body.folders, &[])?;
        let found = self.others_in(body.folders).await?;
        let whole = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        Ok(FolderCheck {
            others: found.any(),
            nfo_files: whole(found.nfo),
            pictures: whole(found.pictures),
            example: found.example.map(|p| p.to_string_lossy().into_owned()),
            decided: self.sidecars_decided().await?,
            saving: self.core.settings().await.map_err(problem)?.save_metadata,
        }
        .into())
    }

    async fn keep_off_folders(&self, caller: Caller, body: FolderCheckInput) -> Outcome<()> {
        self.new_folders(&caller, &body.folders, &[])?;
        let mut kept = self.keep_off.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        // Nobody adds this many at once: old ones go rather than pile up.
        if kept.len() > 500 {
            kept.clear();
        }
        kept.extend(body.folders.iter().map(|f| (f.trim().to_owned(), until)));
        Ok(().into())
    }

    async fn get_library(&self, caller: Caller, library_id: String) -> Outcome<Library> {
        let viewer = caller.viewer()?;
        let found = self.core.library(viewer, number(&library_id)?).await.map_err(problem)?;
        Ok(self.with_titles(viewer, found).await?.into())
    }

    async fn update_library(&self, caller: Caller, library_id: String, body: LibraryInput) -> Outcome<Library> {
        let now = self.core.library(caller.viewer()?, number(&library_id)?).await.map_err(problem)?;
        self.new_folders(&caller, &body.folders, &now.folders)?;
        self.keep_off_others(&body.folders).await?;
        let keep_off = self.asked_to_keep_off(&body.folders);
        let changed = self.core.update_library(number(&library_id)?, draft(body)?).await;
        let changed = changed.map_err(problem)?;
        if keep_off {
            self.choose_read_only(&library_id, true).await?;
        }
        // Folders may have been added.
        self.scan_after_change(changed.id).await;
        Ok(self.with_titles(caller.viewer()?, changed).await?.into())
    }

    async fn delete_library(&self, _: Caller, library_id: String) -> Outcome<()> {
        let id = number(&library_id)?;
        self.core.delete_library(id).await.map_err(problem)?;
        self.library_gone(id);
        self.karaoke_sweep().await;
        Ok(().into())
    }

    async fn start_scan(&self, caller: Caller, library_id: String, body: ScanRequest) -> Outcome<ScanStarted> {
        Ok(self.start_scan_of(&caller, &library_id, body).await?.into())
    }

    async fn get_scan(&self, caller: Caller, library_id: String) -> Outcome<ScanStatus> {
        Ok(self.scan_of(&caller, &library_id).await?.into())
    }

    async fn pause_scan(&self, caller: Caller, library_id: String) -> Outcome<ScanStatus> {
        Ok(self.steer_scan(&caller, &library_id, lib::Scanner::pause).await?.into())
    }

    async fn resume_scan(&self, caller: Caller, library_id: String) -> Outcome<ScanStatus> {
        Ok(self.steer_scan(&caller, &library_id, lib::Scanner::resume).await?.into())
    }

    async fn cancel_scan(&self, caller: Caller, library_id: String) -> Outcome<ScanStatus> {
        Ok(self.steer_scan(&caller, &library_id, lib::Scanner::cancel).await?.into())
    }

    async fn start_suggesting(&self, caller: Caller, body: SuggestRequest) -> Outcome<SuggestRun> {
        Ok(self.start_suggest_run(&caller, body).await?.into())
    }

    async fn get_suggesting(&self, _: Caller) -> Outcome<SuggestRun> {
        Ok(self.suggest_run().into())
    }

    async fn stop_suggesting(&self, _: Caller) -> Outcome<SuggestRun> {
        self.scan.shared.work.stop_suggesting();
        Ok(self.suggest_run().into())
    }

    async fn get_match_rules(&self, _: Caller, query: GetMatchRulesQuery) -> Outcome<MatchRules> {
        Ok(self.match_rules_of(&query.library).await?.into())
    }

    async fn set_match_rules(&self, _: Caller, body: MatchRulesInput) -> Outcome<MatchRules> {
        Ok(self.save_match_rules(body).await?.into())
    }

    async fn try_match_rules(&self, _: Caller, body: MatchRulesInput) -> Outcome<MatchRulesTried> {
        Ok(self.try_rules(body).await?.into())
    }

    async fn get_listings(&self, caller: Caller) -> Outcome<ListingStatus> {
        let admin = caller.viewer()?.is_admin();
        Ok(self.listing_status(admin).await?.into())
    }

    async fn set_listings(&self, _: Caller, body: ListingChoice) -> Outcome<ListingStatus> {
        Ok(self.choose_listings(body).await?.into())
    }

    async fn get_watch_offers(
        &self,
        caller: Caller,
        item_id: String,
        query: GetWatchOffersQuery,
    ) -> Outcome<WatchOffers> {
        let sources = self.describing().await?;
        let region = query.region.unwrap_or_default();
        let found = self.library.watching(caller.viewer()?, number(&item_id)?, &region, &sources).await;
        Ok(super::scan::watch_offers(found.map_err(library_problem)?).into())
    }

    async fn find_watch_offers(&self, caller: Caller, query: FindWatchOffersQuery) -> Outcome<WatchOffers> {
        let sources = self.describing().await?;
        let title = wms_library::TmdbTitle { show: query.show.unwrap_or(false), id: query.tmdb_id };
        let region = query.region.unwrap_or_default();
        let found = self.library.watching_elsewhere(caller.viewer()?, title, &region, &sources).await;
        Ok(super::scan::watch_offers(found.map_err(library_problem)?).into())
    }

    async fn refresh_listings(&self, _: Caller) -> Outcome<ListingStatus> {
        Ok(self.recheck_listings().await?.into())
    }

    async fn refresh_networks(&self, _: Caller) -> Outcome<NetworkFacts> {
        Ok(self.fill_networks().await?.into())
    }

    async fn get_networks_refresh(&self, _: Caller) -> Outcome<NetworkFacts> {
        Ok(self.network_progress().into())
    }

    async fn detect_intros(&self, caller: Caller, show_id: String, body: IntroRequest) -> Outcome<IntroStarted> {
        Ok(self.listen_to_show(caller.viewer()?, &show_id, body).await?.into())
    }

    async fn get_convert_counts(&self, _: Caller, q: GetConvertCountsQuery) -> Outcome<ConvertCountsAnswer> {
        Ok(self.convert_counts(q.libraries).await?.into())
    }

    async fn get_convert_report(&self, _: Caller, q: GetConvertReportQuery) -> Outcome<ConvertReport> {
        Ok(self.convert_report(&q.task).await?.into())
    }

    async fn convert_wittyinfo(&self, caller: Caller, body: ConvertStart) -> Outcome<ConvertStarted> {
        let by = caller.viewer()?.account.id;
        Ok(self.convert_start(by, body).await?.into())
    }

    async fn get_transcode_manager(&self, _: Caller) -> Outcome<TranscodeManager> {
        Ok(self.transcode_manager().await?.into())
    }

    async fn set_transcode_manager(&self, caller: Caller, body: TranscodeManagerSave) -> Outcome<TranscodeManager> {
        Ok(self.transcode_manager_save(caller.viewer()?, body).await?.into())
    }

    async fn test_transcode_manager(
        &self,
        caller: Caller,
        body: TranscodeManagerTest,
    ) -> Outcome<TranscodeManagerLook> {
        Ok(self.transcode_manager_test(caller.viewer()?, body).await?.into())
    }

    async fn send_to_transcode_manager(&self, _: Caller, body: TranscodeManagerSend) -> Outcome<TranscodeManagerSent> {
        Ok(self.transcode_manager_send(body).await?.into())
    }

    async fn get_metadata_folder(&self, _: Caller) -> Outcome<MetaFolder> {
        Ok(self.meta_folder()?.into())
    }

    async fn export_metadata_folder(&self, caller: Caller, body: MetaExportRequest) -> Outcome<MetaJob> {
        Ok(self.meta_export(caller.viewer()?.account.id, body).await?.into())
    }

    async fn preview_metadata_folder(&self, _: Caller) -> Outcome<MetaPreview> {
        Ok(self.meta_preview().await?.into())
    }

    async fn apply_metadata_folder(&self, caller: Caller) -> Outcome<MetaApplied> {
        Ok(self.meta_apply(&caller).await?.into())
    }

    async fn list_music_videos(&self, caller: Caller, query: ListMusicVideosQuery) -> Outcome<MusicVideoList> {
        Ok(self.music_videos_for(&caller, query).await?.into())
    }

    async fn get_music_links(&self, caller: Caller, item_id: String) -> Outcome<MusicLinks> {
        Ok(self.music_links_for(&caller, &item_id).await?.into())
    }

    async fn get_music_suggestions(&self, caller: Caller, query: GetMusicSuggestionsQuery) -> Outcome<MusicLinkList> {
        Ok(MusicLinkList { links: self.music_suggestions_for(&caller, query.limit).await? }.into())
    }

    async fn tie_music(&self, caller: Caller, body: MusicTie) -> Outcome<MusicLinkView> {
        Ok(self.tie_music_pair(&caller, body).await?.into())
    }

    async fn untie_music(&self, caller: Caller, query: UntieMusicQuery) -> Outcome<()> {
        self.untie_music_pair(&caller, &query.song, &query.video).await?;
        Ok(().into())
    }

    async fn match_music(&self, _: Caller) -> Outcome<MusicMatched> {
        Ok(self.match_music_now().await?.into())
    }

    async fn get_music_candidates(
        &self,
        caller: Caller,
        item_id: String,
        query: GetMusicCandidatesQuery,
    ) -> Outcome<MusicSideList> {
        Ok(MusicSideList { candidates: self.music_candidates_for(&caller, &item_id, query.q, query.limit).await? }
            .into())
    }

    async fn get_wittyinfo(
        &self,
        _: Caller,
        target: String,
        id: String,
        query: GetWittyinfoQuery,
    ) -> Outcome<WittyInfo> {
        Ok(self.wittyinfo_get(&target, &id, query.season).await?.into())
    }

    async fn put_wittyinfo(
        &self,
        caller: Caller,
        target: String,
        id: String,
        query: PutWittyinfoQuery,
        body: WittyInfoEdit,
    ) -> Outcome<WittyInfo> {
        Ok(self.wittyinfo_put(&caller, (&target, &id, query.season), body.info).await?.into())
    }

    async fn delete_wittyinfo(
        &self,
        _: Caller,
        target: String,
        id: String,
        query: DeleteWittyinfoQuery,
    ) -> Outcome<WittyInfo> {
        Ok(self.wittyinfo_delete((&target, &id, query.season), query.file.unwrap_or(false)).await?.into())
    }

    async fn export_wittyinfo(
        &self,
        _: Caller,
        target: String,
        id: String,
        query: ExportWittyinfoQuery,
    ) -> Outcome<Response> {
        Ok(self.wittyinfo_export(&target, &id, query.season).await?.into())
    }

    async fn import_wittyinfo(
        &self,
        caller: Caller,
        target: String,
        id: String,
        query: ImportWittyinfoQuery,
        body: Upload,
    ) -> Outcome<WittyInfo> {
        let target = (target.as_str(), id.as_str(), query.season);
        Ok(self.wittyinfo_import(&caller, target, query.preview.unwrap_or(false), &body.all().await?).await?.into())
    }

    async fn use_wittyinfo_anyway(
        &self,
        _: Caller,
        target: String,
        id: String,
        query: UseWittyinfoAnywayQuery,
        body: WittyInfoForce,
    ) -> Outcome<WittyInfo> {
        Ok(self.wittyinfo_force((&target, &id, query.season), body.r#use).await?.into())
    }

    async fn put_wittyinfo_image(
        &self,
        caller: Caller,
        target: String,
        id: String,
        role: String,
        query: PutWittyinfoImageQuery,
        body: Upload,
    ) -> Outcome<WittyInfo> {
        let kind = body.kind.clone();
        let bytes = body.all().await?;
        let change = wittyinfo::picture_change(&kind, &bytes, query.add.unwrap_or(false));
        Ok(self.wittyinfo_image(&caller, (&target, &id, query.season), &role, change).await?.into())
    }

    async fn delete_wittyinfo_image(
        &self,
        caller: Caller,
        target: String,
        id: String,
        role: String,
        query: DeleteWittyinfoImageQuery,
    ) -> Outcome<WittyInfo> {
        let change = ImageChange::Remove(query.name.filter(|n| !n.is_empty()));
        Ok(self.wittyinfo_image(&caller, (&target, &id, query.season), &role, Ok(change)).await?.into())
    }

    async fn show_wittyinfo_image_first(
        &self,
        caller: Caller,
        target: String,
        id: String,
        role: String,
        query: ShowWittyinfoImageFirstQuery,
    ) -> Outcome<WittyInfo> {
        let change = ImageChange::First(query.name);
        Ok(self.wittyinfo_image(&caller, (&target, &id, query.season), &role, Ok(change)).await?.into())
    }

    async fn list_wittyinfo_subtitles(
        &self,
        caller: Caller,
        target: String,
        id: String,
    ) -> Outcome<WittyInfoSubtitles> {
        Ok(self.wittyinfo_subtitles(&caller, &target, &id).await?.into())
    }

    async fn get_wittyinfo_subtitle(
        &self,
        caller: Caller,
        target: String,
        id: String,
        name: String,
    ) -> Outcome<Response> {
        Ok(self.wittyinfo_subtitle_file(&caller, &target, &id, &name).await?.into())
    }

    async fn edit_wittyinfo_subtitle(
        &self,
        caller: Caller,
        target: String,
        id: String,
        name: String,
        body: WittyInfoSubtitleEdit,
    ) -> Outcome<WittyInfo> {
        let changes = [("language", body.language), ("kind", body.kind), ("label", body.label)];
        Ok(self.wittyinfo_subtitle_edit(&caller, (&target, &id), &name, changes).await?.into())
    }

    async fn put_wittyinfo_subtitle(
        &self,
        caller: Caller,
        target: String,
        id: String,
        name: String,
        query: PutWittyinfoSubtitleQuery,
        body: Upload,
    ) -> Outcome<WittyInfo> {
        let mut entry = serde_json::Map::new();
        if let Some(language) = query.language.filter(|l| !l.is_empty()) {
            entry.insert("language".into(), language.into());
        }
        if let Some(title) = query.title.filter(|t| !t.is_empty()) {
            entry.insert("label".into(), title.into());
        }
        if query.forced == Some(true) {
            entry.insert("kind".into(), "forced".into());
        } else if query.sdh == Some(true) {
            entry.insert("kind".into(), "sdh".into());
        }
        let put = Some((body.all().await?.to_vec(), entry));
        Ok(self.wittyinfo_subtitle(&caller, (&target, &id, query.season), &name, put).await?.into())
    }

    async fn delete_wittyinfo_subtitle(
        &self,
        caller: Caller,
        target: String,
        id: String,
        name: String,
        query: DeleteWittyinfoSubtitleQuery,
    ) -> Outcome<WittyInfo> {
        Ok(self.wittyinfo_subtitle(&caller, (&target, &id, query.season), &name, None).await?.into())
    }

    async fn get_wittyinfo_file(
        &self,
        caller: Caller,
        target: String,
        id: String,
        query: GetWittyinfoFileQuery,
    ) -> Outcome<Response> {
        Ok(self.wittyinfo_file(&caller, (&target, &id, query.season), &query.name).await?.into())
    }

    async fn upload_to_library(
        &self,
        caller: Caller,
        library_id: String,
        query: UploadToLibraryQuery,
        body: Upload,
    ) -> Outcome<UploadedFile> {
        Ok(self.take_upload(&caller, &library_id, &query.name, body).await?.into())
    }

    async fn set_library_nfo(&self, _: Caller, library_id: String, body: NfoChoice) -> Outcome<()> {
        self.choose_nfo(&library_id, body.r#use).await?;
        Ok(().into())
    }

    async fn get_library_watch(&self, _: Caller, library_id: String) -> Outcome<WatchStatus> {
        Ok(self.watch_of(&library_id).await?.into())
    }

    async fn set_library_watch(&self, _: Caller, library_id: String, body: WatchChoice) -> Outcome<WatchStatus> {
        Ok(self.choose_watch(&library_id, body.watch).await?.into())
    }

    async fn get_library_switches(&self, _: Caller, library_id: String) -> Outcome<LibrarySwitches> {
        let id = number(&library_id)?;
        let kind = self.core.library_for_server(id).await.map_err(problem)?.kind;
        let now = self.library.switches(id).await.map_err(library_problem)?;
        Ok(LibrarySwitches {
            read_only: now.read_only,
            use_nfo: now.read_nfo,
            watch: now.watch,
            show_main: now.show_main || kind != core::LibraryKind::Commercials,
            auto_specials: now.auto_specials,
        }
        .into())
    }

    async fn set_library_main(&self, _: Caller, library_id: String, body: MainChoice) -> Outcome<()> {
        self.library.show_commercials(number(&library_id)?, body.show).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn set_library_read_only(&self, _: Caller, library_id: String, body: ReadOnlyChoice) -> Outcome<()> {
        self.choose_read_only(&library_id, body.read_only).await?;
        Ok(().into())
    }

    async fn set_library_auto_specials(
        &self,
        caller: Caller,
        library_id: String,
        body: AutoSpecialsChoice,
    ) -> Outcome<()> {
        self.choose_auto_specials(caller.viewer()?, number(&library_id)?, body.on).await?;
        Ok(().into())
    }

    async fn purge_library_metadata(&self, _: Caller, library_id: String) -> Outcome<PurgeResult> {
        Ok(self.purge(&library_id).await?.into())
    }

    async fn forget_library_metadata(
        &self,
        _: Caller,
        library_id: String,
        body: ForgetRequest,
    ) -> Outcome<ForgetResult> {
        Ok(self.forget_metadata(Some(&library_id), body).await?.into())
    }

    async fn forget_all_metadata(&self, _: Caller, body: ForgetRequest) -> Outcome<ForgetResult> {
        Ok(self.forget_metadata(None, body).await?.into())
    }
}
