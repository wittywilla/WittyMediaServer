// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The kinds of library and what each scans (LIB-148), plus the rules about which folders and
//! files a scan never looks at (LIB-016, LIB-017, LIB-018, LIB-019).

use super::title::ext_of;
use serde::{Deserialize, Serialize};

/// Every kind of library the server has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    /// Films.
    Movies,
    /// Discs: images and folders of DVDs and Blu-rays, kept as discs with menus.
    Discs,
    /// TV shows.
    Shows,
    /// Anime.
    Anime,
    /// Home videos and other video files, kept as they are.
    Videos,
    /// Commercials: short, small files are the point.
    Commercials,
    /// Music.
    Music,
    /// Audiobooks.
    Audiobooks,
    /// Podcasts.
    Podcasts,
    /// Books and comics.
    Books,
    /// Photos.
    Photos,
    /// Short vertical videos by creators.
    Shorts,
    /// Videos grouped by the channel that made them.
    Channels,
    /// Music videos, grouped by artist.
    Musicvideos,
    /// Radio stations (no files).
    Radio,
    /// Games, scanned by a module.
    Games,
}

/// How a kind's folders are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanProfile {
    /// Films and shows: video files, disc images and disc folders; samples left out.
    Video,
    /// Commercials and plain videos: like `Video` but small files are kept.
    Clips,
    /// Creator folders: `Library/Creator/[Playlist/]video.mp4`.
    Creator,
    /// Sound files (and CD images).
    Audio,
    /// Books and comics.
    Books,
    /// Pictures.
    Photos,
    /// No folder walk by the server's own scan: a feed, a station list, or a module's scan.
    None,
}

/// What a kind of library scans.
#[derive(Debug, Clone, Copy)]
pub struct KindInfo {
    /// The kind.
    pub kind: LibraryKind,
    /// The name stored and sent.
    pub name: &'static str,
    /// How its folders are read.
    pub profile: ScanProfile,
    /// Whether samples (a name starting "sample", or under 5 MB) are left out.
    pub skip_samples: bool,
    /// Whether a disc structure (VIDEO_TS, BDMV) is looked for and kept as a disc (all video kinds).
    pub discs: bool,
    /// Whether subtitle and NFO sidecars are read beside files.
    pub sidecars: bool,
    /// Whether a library of this kind may have no folders of its own.
    pub folders_optional: bool,
    /// Whether the files' names are read as an episode (season and episode numbers).
    pub episodes: bool,
    /// Whether the folder under the library names a creator.
    pub creators: bool,
    /// What it scans, in a few words.
    pub scans: &'static str,
}

const fn k(kind: LibraryKind, name: &'static str, profile: ScanProfile, scans: &'static str) -> KindInfo {
    KindInfo {
        kind,
        name,
        profile,
        skip_samples: false,
        discs: false,
        sidecars: false,
        folders_optional: false,
        episodes: false,
        creators: false,
        scans,
    }
}

/// Every kind, in the order the server lists them.
pub const KINDS: [KindInfo; 16] = [
    KindInfo {
        skip_samples: true,
        discs: true,
        sidecars: true,
        ..k(LibraryKind::Movies, "movies", ScanProfile::Video, "video files, disc images and disc folders")
    },
    KindInfo {
        skip_samples: true,
        discs: true,
        ..k(LibraryKind::Discs, "discs", ScanProfile::Video, "disc images and disc folders, kept as discs with menus")
    },
    KindInfo {
        skip_samples: true,
        discs: true,
        sidecars: true,
        episodes: true,
        ..k(
            LibraryKind::Shows,
            "shows",
            ScanProfile::Video,
            "episodes by season and episode number; a disc is an episode disc",
        )
    },
    KindInfo {
        skip_samples: true,
        discs: true,
        sidecars: true,
        episodes: true,
        folders_optional: true,
        ..k(
            LibraryKind::Anime,
            "anime",
            ScanProfile::Video,
            "episodes, absolute numbers too; may show the anime of the TV libraries",
        )
    },
    KindInfo {
        discs: true,
        sidecars: true,
        ..k(LibraryKind::Videos, "videos", ScanProfile::Clips, "video files of any size, named from the file")
    },
    KindInfo {
        discs: true,
        ..k(
            LibraryKind::Commercials,
            "commercials",
            ScanProfile::Clips,
            "video files of any size; the whole name is the title",
        )
    },
    KindInfo {
        sidecars: true,
        ..k(LibraryKind::Music, "music", ScanProfile::Audio, "sound files, CD images, playlists")
    },
    KindInfo {
        sidecars: true,
        ..k(LibraryKind::Audiobooks, "audiobooks", ScanProfile::Audio, "sound files grouped as books")
    },
    KindInfo {
        folders_optional: true,
        ..k(LibraryKind::Podcasts, "podcasts", ScanProfile::Audio, "downloaded episodes; feeds need no folder")
    },
    KindInfo {
        sidecars: true,
        ..k(LibraryKind::Books, "books", ScanProfile::Books, "books and comics (epub, pdf, cbz and more)")
    },
    KindInfo {
        sidecars: true,
        ..k(
            LibraryKind::Photos,
            "photos",
            ScanProfile::Photos,
            "pictures and camera RAW files, and video clips among them",
        )
    },
    KindInfo {
        creators: true,
        ..k(LibraryKind::Shorts, "shorts", ScanProfile::Creator, "short videos, grouped by creator folder")
    },
    KindInfo {
        creators: true,
        ..k(
            LibraryKind::Channels,
            "channels",
            ScanProfile::Creator,
            "videos, grouped by channel (creator) folder and playlist",
        )
    },
    KindInfo {
        creators: true,
        ..k(
            LibraryKind::Musicvideos,
            "musicvideos",
            ScanProfile::Creator,
            "music videos; \"Artist - Title\" names the artist",
        )
    },
    KindInfo { folders_optional: true, ..k(LibraryKind::Radio, "radio", ScanProfile::None, "stations, not files") },
    k(LibraryKind::Games, "games", ScanProfile::None, "games, read by the module for the console chosen"),
];

impl LibraryKind {
    /// The table row for this kind.
    pub fn info(self) -> &'static KindInfo {
        KINDS.iter().find(|i| i.kind == self).unwrap_or(&KINDS[0])
    }

    /// The name stored and sent ("movies", "musicvideos").
    pub fn as_str(self) -> &'static str {
        self.info().name
    }

    /// Reads a name; `""` is `movies`, as when a library is made with no type.
    pub fn parse(s: &str) -> Option<LibraryKind> {
        if s.is_empty() {
            return Some(LibraryKind::Movies);
        }
        KINDS.iter().find(|i| i.name == s).map(|i| i.kind)
    }

    /// Music, audiobooks or podcasts.
    pub fn is_audio(self) -> bool {
        self.info().profile == ScanProfile::Audio
    }

    /// Shorts, channels or music videos: a creator's videos, an artist's for music videos.
    pub fn is_creator(self) -> bool {
        self.info().creators
    }

    /// Movies, discs, videos, shows, anime (and commercials, which show among them only when
    /// the library asks to).
    pub fn is_video(self) -> bool {
        matches!(self.info().profile, ScanProfile::Video | ScanProfile::Clips)
    }

    /// Shows and anime: names are read as episodes.
    pub fn is_episodic(self) -> bool {
        self.info().episodes
    }

    /// A gallery library: its edits stay in the database, never written beside the media.
    pub fn is_gallery(self) -> bool {
        self == LibraryKind::Photos || self.is_creator()
    }
}

/// Whether a scan never goes into a folder of this name (LIB-017): a name starting with a dot,
/// the Synology indexing folder `@eaDir`, and for films and shows a folder named "extras" (they
/// are attached through their own naming). The library's own top folder is never skipped.
/// So are the folders of small pictures for the time bar that lie beside a video, Jellyfin's and ours: they are
/// frames of it, never photos. Other kinds also skip `$` folders, `#recycle`, `__MACOSX` and `*_daisy` where they hold junk.
pub fn skip_dir(kind: LibraryKind, name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    const SEEK_PREVIEWS: [&str; 4] = [".trickplay", ".trickplay.bak", ".wittyseek", ".wittyseek.making"];
    if name.starts_with('.') || l == "@eadir" || SEEK_PREVIEWS.iter().any(|end| l.ends_with(end)) {
        return true;
    }
    match kind.info().profile {
        ScanProfile::Video | ScanProfile::Clips => l == "extras",
        ScanProfile::Creator | ScanProfile::Photos => name.starts_with('$') || l == "#recycle",
        ScanProfile::Audio => name.starts_with('$'),
        ScanProfile::Books => name.starts_with('$') || l.ends_with("_daisy") || l == "__macosx",
        ScanProfile::None => name.starts_with('$'),
    }
}

/// A "._" file: macOS's record of another file's extra attributes, left beside it on drives it
/// doesn't format itself. "._Film.iso" is a few kilobytes, never a film (LIB-018).
pub fn is_mac_sidecar(name: &str) -> bool {
    name.starts_with("._")
}

/// The infix of a converted copy written beside its original ("Film.wms-converted.mkv").
pub const CONVERTED_INFIX: &str = ".wms-converted.";

/// Hidden folders beside a video that hold originals and work of a conversion.
pub const ORIGINALS_FOLDER: &str = ".wittymedia-originals";
/// See [`ORIGINALS_FOLDER`].
pub const WORK_FOLDER: &str = ".wittymedia-work";

/// Whether a file name is a converted copy, which the scan leaves out so it never shows up as a
/// film of its own (LIB-019).
pub fn is_converted_copy(name: &str) -> bool {
    name.to_ascii_lowercase().contains(CONVERTED_INFIX)
}

/// A sample is smaller than this (5 MB) in a movie or video library.
pub const SAMPLE_BYTES: u64 = 5 << 20;

/// Whether a name starts with "sample" (any case).
pub fn is_sample_name(name: &str) -> bool {
    name.len() >= 6 && name.as_bytes()[..6].eq_ignore_ascii_case(b"sample")
}

/// Whether a video file is a sample that a library of this kind leaves out (LIB-016): in movies,
/// discs, shows and anime libraries a name starting "sample" or a size under 5 MB. A trailer or
/// another extra, by its folder or its name, may be that small. Plain video libraries and
/// commercials keep small files. `dirs` are the folders above it, from the library on.
pub fn is_sample(kind: LibraryKind, dirs: &[&str], name: &str, size: u64) -> bool {
    kind.info().skip_samples
        && (is_sample_name(name)
            || (size < SAMPLE_BYTES
                && (size == 0
                    || dirs.iter().any(|d| is_sample_name(d))
                    || super::extras::extra_from_path(dirs, name)
                        .is_none_or(|e| e.owner_name.is_some() && e.kind == super::extras::ExtraType::Other))))
}

/// What a file is, from its name alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileClass {
    /// A video file.
    Video,
    /// An `.iso` or `.img`: a DVD or Blu-ray image.
    DiscImage,
    /// A `.nrg`, `.mdf`, `.bin`, `.chd`, or a `.cue`, `.ccd` or `.toc` track sheet: a disc image only if its content says so.
    MaybeDiscImage,
    /// A sound file.
    Audio,
    /// A picture or camera RAW file.
    Photo,
    /// A book or comic.
    Book,
    /// A name the lists don't know, and not one that is plainly something else: its content may
    /// say what it is.
    Unnamed,
    /// Anything else.
    Other,
}

const VIDEO: &[&str] = &[
    ".264", ".265", ".266", ".3g2", ".3gp", ".3gp2", ".3gpp", ".amv", ".anm", ".apv", ".asf", ".avc", ".avi", ".bik",
    ".bk2", ".c93", ".cavs", ".cdxl", ".dat", ".dav", ".dhav", ".dif", ".divx", ".dv", ".dxa", ".evc", ".evo", ".f4v",
    ".flc", ".fli", ".flv", ".gxf", ".h261", ".h263", ".h264", ".h265", ".h266", ".hevc", ".ifv", ".ipu", ".ivf",
    ".jv", ".kux", ".lvf", ".m1v", ".m2p", ".m2t", ".m2ts", ".m2v", ".m4v", ".mjpeg", ".mjpg", ".mk3d", ".mkv", ".mod",
    ".moflex", ".mov", ".mp4", ".mp4v", ".mpe", ".mpeg", ".mpg", ".mpv", ".mts", ".mv", ".mvi", ".mxf", ".mxg", ".nsv",
    ".nut", ".obu", ".ogm", ".ogv", ".ogx", ".paf", ".qt", ".rcv", ".rl2", ".rm", ".rmvb", ".roq", ".rv", ".sga",
    ".smk", ".swf", ".thp", ".tod", ".tp", ".trp", ".ts", ".ty", ".usm", ".vc1", ".viv", ".vmd", ".vob", ".vro",
    ".vvc", ".webm", ".wmv", ".wtv", ".xmv", ".xvid", ".y4m", ".yop",
];
const AUDIO: &[&str] = &[
    ".669", ".aa", ".aa3", ".aac", ".aax", ".ac3", ".ac4", ".act", ".adp", ".adts", ".adx", ".afc", ".aif", ".aifc",
    ".aiff", ".aix", ".alac", ".amr", ".ams", ".apc", ".ape", ".aptx", ".aptxhd", ".ast", ".au", ".awb", ".ay",
    ".bfstm", ".binka", ".brstm", ".bwf", ".caf", ".cmf", ".dbm", ".dff", ".dmf", ".dro", ".dsf", ".dss", ".dtk",
    ".dts", ".dtshd", ".dtsma", ".eac3", ".ec3", ".far", ".fla", ".flac", ".fsb", ".g722", ".g723_1", ".g728", ".g729",
    ".gbs", ".gdm", ".gsm", ".gym", ".hca", ".hes", ".hsc", ".iamf", ".imf", ".it", ".j2b", ".kar", ".kss", ".lc3",
    ".m2a", ".m4a", ".m4b", ".m4r", ".mca", ".mdl", ".med", ".mid", ".midi", ".mka", ".mlp", ".mod", ".mp2", ".mp3",
    ".mpa", ".mpc", ".mpp", ".mptm", ".msbc", ".mtm", ".nist", ".nsf", ".nsfe", ".oga", ".ogg", ".okt", ".omg",
    ".opus", ".osq", ".psid", ".psm", ".ptm", ".qoa", ".ra", ".rad", ".rco", ".rf64", ".rka", ".rmi", ".rsid", ".s3m",
    ".sap", ".sbc", ".shn", ".sid", ".sln", ".snd", ".spc", ".sph", ".spx", ".stm", ".tak", ".tco", ".thd", ".truehd",
    ".tta", ".ult", ".umx", ".vag", ".vgm", ".vgz", ".voc", ".vqf", ".w64", ".wa", ".wav", ".wave", ".weba", ".wlf",
    ".wma", ".wsd", ".wv", ".xm",
];
const PHOTO: &[&str] = &[
    ".3fr", ".apng", ".arw", ".avif", ".bmp", ".cr2", ".cr3", ".crw", ".cur", ".dcr", ".dds", ".dib", ".dng", ".erf",
    ".exr", ".fff", ".gif", ".hdr", ".heic", ".heif", ".hif", ".ico", ".iiq", ".j2k", ".jfif", ".jp2", ".jpe", ".jpeg",
    ".jpf", ".jpg", ".jpx", ".jxl", ".kdc", ".mef", ".mos", ".mrw", ".nef", ".nrw", ".orf", ".pam", ".pbm", ".pcx",
    ".pef", ".pgm", ".png", ".pnm", ".ppm", ".psd", ".qoi", ".raf", ".rgb", ".rw2", ".rwl", ".sgi", ".sr2", ".srf",
    ".srw", ".svg", ".svgz", ".tga", ".tif", ".tiff", ".webp", ".x3f",
];
const BOOK: &[&str] = &[
    ".azw",
    ".azw1",
    ".azw3",
    ".cb7",
    ".cbr",
    ".cbt",
    ".cbz",
    ".djv",
    ".djvu",
    ".doc",
    ".docx",
    ".epub",
    ".fb2",
    ".fbz",
    ".htm",
    ".html",
    ".kepub",
    ".kf8",
    ".markdown",
    ".md",
    ".mobi",
    ".odt",
    ".pdb",
    ".pdf",
    ".prc",
    ".rtf",
    ".txt",
    ".xhtml",
];
/// Names that say the file is unfinished or plainly isn't media: not worth reading to find out.
const NEVER_SNIFFED: &[&str] = &[
    ".part",
    ".partial",
    ".tmp",
    ".temp",
    ".crdownload",
    ".download",
    ".aria2",
    ".!qb",
    ".!ut",
    ".bak",
    ".nfo",
    ".wittyplay",
    ".wittyinfo",
    ".wittyaudio",
    ".txt",
    ".xml",
    ".json",
    ".log",
    ".db",
    ".ini",
    ".url",
    ".lnk",
    ".sfv",
    ".md5",
    ".sha1",
    ".sha256",
    ".torrent",
    ".exe",
    ".dll",
    ".so",
    ".dylib",
    ".msi",
    ".bat",
    ".cmd",
    ".sh",
    ".ps1",
    ".js",
    ".css",
    ".py",
    ".go",
    ".html",
    ".htm",
    ".pdf",
    ".doc",
    ".docx",
    ".xls",
    ".xlsx",
    ".ppt",
    ".pptx",
    ".zip",
    ".rar",
    ".7z",
    ".tar",
    ".gz",
    ".bz2",
    ".xz",
    ".apk",
    ".deb",
    ".rpm",
    ".dmg",
    ".jar",
    ".sqlite",
    ".m3u",
    ".m3u8",
    ".pls",
    ".xspf",
    ".asx",
    ".ffconcat",
    ".sdp",
    ".mpd",
];
/// Extensions of subtitle, artwork and sidecar files, which are never titles.
const SIDECAR: &[&str] = &[".srt", ".ass", ".ssa", ".vtt", ".sub", ".idx", ".sup", ".jpg", ".jpeg", ".png", ".nfo"];

/// One volume of a comic split into numbered parts (`Name.cb7.001`): the name without the number, and the number.
pub fn comic_volume(name: &str) -> Option<(&str, u32)> {
    let (whole, number) = name.rsplit_once('.')?;
    if number.len() != 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (_, ext) = whole.rsplit_once('.')?;
    let comic = ["cbz", "cbr", "cb7", "cbt"].iter().any(|c| ext.eq_ignore_ascii_case(c));
    comic.then(|| Some((whole, number.parse().ok()?)))?
}

/// Whether the file is a Flash movie. FFmpeg is not asked about one and it is never converted: the web player plays
/// the file itself.
pub fn is_flash(name: &str) -> bool {
    ext_of(name).eq_ignore_ascii_case(".swf")
}

/// Says what a file is from its name.
pub fn classify(name: &str) -> FileClass {
    if comic_volume(name).is_some() {
        return FileClass::Book;
    }
    let ext = ext_of(name).to_ascii_lowercase();
    if ext.is_empty() {
        return FileClass::Unnamed;
    }
    let e = ext.as_str();
    match e {
        ".iso" | ".img" => return FileClass::DiscImage,
        ".nrg" | ".mdf" | ".bin" | ".chd" | ".cue" | ".ccd" | ".toc" => return FileClass::MaybeDiscImage,
        _ => {}
    }
    // The fixed lists first, then what is plainly something else, and only then what FFmpeg named: it can add to
    // what a scan takes and never takes away.
    if VIDEO.contains(&e) {
        FileClass::Video
    } else if AUDIO.contains(&e) {
        FileClass::Audio
    } else if PHOTO.contains(&e) {
        FileClass::Photo
    } else if BOOK.contains(&e) {
        FileClass::Book
    } else if NEVER_SNIFFED.contains(&e) || SIDECAR.contains(&e) || name.starts_with('.') {
        FileClass::Other
    } else if super::endings::learned_video(e) {
        FileClass::Video
    } else if super::endings::learned_sound(e) {
        FileClass::Audio
    } else {
        FileClass::Unnamed
    }
}

/// Says what a file is from its name, in a library of this kind: some endings are used for both video and sound, such as
/// `.mod`, a camcorder's film and a tracker's song, and a library of sound means the sound.
pub fn classify_in(kind: LibraryKind, name: &str) -> FileClass {
    match classify(name) {
        FileClass::Video if kind.is_audio() && AUDIO.contains(&ext_of(name).to_ascii_lowercase().as_str()) => {
            FileClass::Audio
        }
        class => class,
    }
}

/// Whether the file may be a media file whose name doesn't say so, worth a look at its first
/// bytes: no known name, not plainly something else, at least 512 bytes.
pub fn worth_sniffing(name: &str, size: u64) -> bool {
    classify(name) == FileClass::Unnamed && size >= 512 && !name.starts_with('.')
}

impl LibraryKind {
    /// Whether a scan of this kind wants a file of this class (before sizes and samples).
    pub fn wants(self, class: FileClass) -> bool {
        match self.info().profile {
            ScanProfile::Video => matches!(
                class,
                FileClass::Video | FileClass::DiscImage | FileClass::MaybeDiscImage | FileClass::Unnamed
            ),
            ScanProfile::Clips => matches!(
                class,
                FileClass::Video | FileClass::DiscImage | FileClass::MaybeDiscImage | FileClass::Unnamed
            ),
            ScanProfile::Creator => class == FileClass::Video,
            ScanProfile::Audio => matches!(
                class,
                FileClass::Audio | FileClass::Unnamed | FileClass::MaybeDiscImage | FileClass::DiscImage
            ),
            ScanProfile::Books => class == FileClass::Book,
            ScanProfile::Photos => matches!(class, FileClass::Photo | FileClass::Video | FileClass::Unnamed),
            ScanProfile::None => false,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_in_the_table_once() {
        let names: Vec<&str> = KINDS.iter().map(|i| i.name).collect();
        assert_eq!(
            names,
            [
                "movies",
                "discs",
                "shows",
                "anime",
                "videos",
                "commercials",
                "music",
                "audiobooks",
                "podcasts",
                "books",
                "photos",
                "shorts",
                "channels",
                "musicvideos",
                "radio",
                "games"
            ]
        );
        for i in &KINDS {
            assert_eq!(i.kind.info().name, i.name);
            assert_eq!(LibraryKind::parse(i.name), Some(i.kind));
        }
        assert_eq!(LibraryKind::parse(""), Some(LibraryKind::Movies));
        assert_eq!(LibraryKind::parse("nope"), None);
        let json = serde_json::to_string(&LibraryKind::Musicvideos).unwrap();
        assert_eq!(json, "\"musicvideos\"");
    }

    #[test]
    fn kind_groups() {
        assert!(LibraryKind::Music.is_audio() && LibraryKind::Podcasts.is_audio() && !LibraryKind::Books.is_audio());
        assert!(
            LibraryKind::Shorts.is_creator()
                && LibraryKind::Musicvideos.is_creator()
                && !LibraryKind::Videos.is_creator()
        );
        assert!(
            LibraryKind::Photos.is_gallery() && LibraryKind::Channels.is_gallery() && !LibraryKind::Movies.is_gallery()
        );
        assert!(
            LibraryKind::Shows.is_episodic() && LibraryKind::Anime.is_episodic() && !LibraryKind::Movies.is_episodic()
        );
        assert!(LibraryKind::Commercials.is_video() && !LibraryKind::Music.is_video());
    }

    #[test]
    fn samples_are_left_out_of_film_libraries_only() {
        for kind in [LibraryKind::Movies, LibraryKind::Discs, LibraryKind::Shows, LibraryKind::Anime] {
            assert!(is_sample(kind, &[], "Sample-film.mkv", 900 << 20), "{kind:?}");
            assert!(is_sample(kind, &[], "film.mkv", 1 << 20));
            assert!(!is_sample(kind, &["Film", "Trailers"], "teaser.mkv", 1 << 20));
            assert!(!is_sample(kind, &["Film"], "Film-trailer.mkv", 1 << 20));
            assert!(is_sample(kind, &["Film", "Sample"], "film.mkv", 1 << 20));
            assert!(is_sample(kind, &["Film"], "Film-sample.mkv", 1 << 20));
            assert!(!is_sample(kind, &[], "film.mkv", 5 << 20));
        }
        assert!(!is_sample(LibraryKind::Videos, &[], "sample.mkv", 10), "plain videos keep small files");
        assert!(!is_sample(LibraryKind::Commercials, &[], "ad.mp4", 100), "a commercials library keeps small files");
        assert!(!is_sample_name("Samsung.mkv") && is_sample_name("SAMPLE.mkv"));
    }

    #[test]
    fn folders_never_looked_into() {
        let m = LibraryKind::Movies;
        for n in [".hidden", ".wittymedia-originals", "@eaDir", "@EADIR", "Extras", "extras"] {
            assert!(skip_dir(m, n), "{n}");
        }
        for n in
            ["Paper Lantern.trickplay", "Paper Lantern.Trickplay.bak", "Paper Lantern.wittyseek", "P.wittyseek.making"]
        {
            assert!(skip_dir(m, n) && skip_dir(LibraryKind::Photos, n), "{n}");
        }
        assert!(!skip_dir(LibraryKind::Photos, "trickplay"));
        assert!(!skip_dir(m, "Extra Footage") && !skip_dir(m, "Season 1"));
        assert!(!skip_dir(LibraryKind::Music, "extras"), "only film and show libraries attach extras by folder");
        assert!(skip_dir(LibraryKind::Photos, "#recycle") && skip_dir(LibraryKind::Channels, "$RECYCLE.BIN"));
        assert!(skip_dir(LibraryKind::Books, "Story_DAISY") && skip_dir(LibraryKind::Books, "__MACOSX"));
    }

    #[test]
    fn ignored_files() {
        assert!(is_mac_sidecar("._Film.mkv") && !is_mac_sidecar("Film._x.mkv"));
        assert!(
            is_converted_copy("Film.wms-converted.mkv")
                && is_converted_copy("Film.WMS-Converted.MKV")
                && !is_converted_copy("Film.mkv")
        );
    }

    #[test]
    fn classes_and_wants() {
        assert_eq!(classify("a.MKV"), FileClass::Video);
        assert_eq!(classify("a.SWF"), FileClass::Video);
        assert!(is_flash("x/a.Swf") && !is_flash("a.swf.mkv") && !is_flash("swf"));
        assert_eq!(classify("a.iso"), FileClass::DiscImage);
        assert_eq!(classify("a.bin"), FileClass::MaybeDiscImage);
        assert_eq!(classify("a.flac"), FileClass::Audio);
        assert_eq!(classify_in(LibraryKind::Music, "a.MOD"), FileClass::Audio);
        assert_eq!(classify_in(LibraryKind::Videos, "a.mod"), FileClass::Video);
        assert_eq!(classify_in(LibraryKind::Music, "a.mkv"), FileClass::Video);
        assert_eq!(classify("a.cr3"), FileClass::Photo);
        assert_eq!(classify("a.epub"), FileClass::Book);
        assert_eq!(classify("a.srt"), FileClass::Other);
        assert_eq!(classify("a.xyz123"), FileClass::Unnamed);
        assert!(worth_sniffing("a.xyz123", 4096) && !worth_sniffing("a.xyz123", 100) && !worth_sniffing("a.txt", 4096));
        assert!(LibraryKind::Movies.wants(FileClass::Video) && !LibraryKind::Movies.wants(FileClass::Audio));
        assert!(LibraryKind::Music.wants(FileClass::Audio) && !LibraryKind::Radio.wants(FileClass::Video));
        assert!(LibraryKind::Shorts.wants(FileClass::Video) && !LibraryKind::Shorts.wants(FileClass::Unnamed));
    }
}
