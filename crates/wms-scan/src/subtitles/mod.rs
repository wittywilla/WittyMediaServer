// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Subtitles: finding the files beside a video, naming their language and kind, converting text formats to WebVTT,
//! shifting timing, and a small cache for warming conversions in the background.

mod cache;
mod codepages;
mod convert;
mod find;
mod lang;
pub mod text;
pub(crate) mod xml;

pub use cache::SubtitleCache;
pub use convert::{MAX_CUES, MAX_INPUT, MAX_LRC_OUTPUT, SubtitleError, convert, convert_as, reads_itself, shift};
pub use find::{
    DirEntryInfo, DirFs, MAX_FOLDER_ENTRIES, MAX_SUBTITLE_FILES, RealFs, SUBTITLE_FOLDERS, SubtitleFile, VIDEO_EXTS,
    ext_of, find_subtitles, is_video, read_subtitle_name, subtitle_format, subtitle_suffix, text_codec,
};
pub use lang::{language_from_word, normalize_language};
pub use text::{charset_for_language, decode_text, decode_with_charset, normalize, normalize_as};
