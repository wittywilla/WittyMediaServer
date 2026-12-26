// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box FFmpeg and ffprobe run in. They read files anybody may have made, with more readers than anything else in
//! the server, so each start gets only what its command line names: the files it reads, the folders it writes in, a
//! network only when an address is among its inputs, and the graphics chip only when it is asked for one.
//!
//! The box is made from the command line itself, which the server wrote, so no start of FFmpeg can forget it. A list
//! of files the server made (`ffconcat`) is read for what it names. Nothing a media file says adds anything.
//!
//! What holds where: see [`wms_sandbox`]. On Linux, Landlock holds files and ports and seccomp the network; on a Mac
//! the system's sandbox does; on Windows an AppContainer and a job do (`boxed/windows.rs`). FreeBSD has no box, and
//! the protections there are the list of formats and of protocols on every input ([`crate::formats`]) and the limits
//! on time and output.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use wms_sandbox::{Layers, Network, Policy};

#[cfg(windows)]
pub mod windows;

/// The memory a probe may take of its own.
pub const PROBE_MEMORY: u64 = 2 << 30;
/// The memory a job that ends by itself may take of its own.
pub const JOB_MEMORY: u64 = 4 << 30;

/// Past this many files of one folder, the folder is named in their place, so the box stays small to hand over.
const MANY: usize = 32;
/// The most of a list of files that is read.
const MAX_LIST: u64 = 4 << 20;

#[derive(Debug, Default)]
struct Wants {
    read: BTreeSet<PathBuf>,
    write: BTreeSet<PathBuf>,
    /// Ports of this computer an input is at.
    local: BTreeSet<u16>,
    /// An input is at an address elsewhere.
    away: bool,
    gpu: bool,
    cameras: bool,
}

fn name_of(program: &Path) -> String {
    program.file_stem().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Whether a program is FFmpeg or ffprobe, by its name.
pub fn is_ffmpeg(program: &Path) -> bool {
    let name = name_of(program);
    name.starts_with("ffmpeg") || name.starts_with("ffprobe")
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        return p.to_path_buf();
    }
    std::env::current_dir().map_or_else(|_| p.to_path_buf(), |d| d.join(p))
}

impl Wants {
    /// An input as FFmpeg is given it: a file, a folder, an address, or one of the protocols that wrap a file.
    fn input(&mut self, value: &OsStr, format: &str, depth: u8) {
        let text = value.to_string_lossy();
        if text == "-" || text.starts_with("pipe:") || depth > 3 {
            return;
        }
        if let Some(rest) = text.strip_prefix("subfile,") {
            if let Some((_, path)) = rest.split_once(",,:") {
                self.input(OsStr::new(path), "", depth + 1);
            }
            return;
        }
        if let Some(rest) = text.strip_prefix("concat:") {
            rest.split('|').for_each(|p| self.input(OsStr::new(p), "", depth + 1));
            return;
        }
        if let Some(rest) = text.strip_prefix("concatf:") {
            self.addresses(Path::new(rest), depth);
            return;
        }
        if let Some((scheme, rest)) = text.split_once("://")
            && scheme != "file"
        {
            self.address(scheme, rest);
            return;
        }
        // Packets and calls with no slashes: "udp:..." is still an address.
        if let Some((scheme, rest)) = text.split_once(':')
            && ["udp", "rtp", "tcp", "srt", "rtsp", "rtmp"].contains(&scheme)
        {
            self.address(scheme, rest);
            return;
        }
        let path = match text.strip_prefix("file:") {
            Some(rest) => absolute(Path::new(rest)),
            None => absolute(Path::new(value)),
        };
        if format == "concat" {
            self.list(&path, depth);
            return;
        }
        // A pattern of many pictures names no file of its own.
        if text.contains('%')
            && !path.exists()
            && let Some(folder) = path.parent()
        {
            self.read.insert(folder.to_path_buf());
            return;
        }
        // Subtitle pictures come as a pair of files, of which FFmpeg is given one.
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("idx")) {
            self.read.insert(path.with_extension("sub"));
        }
        self.read.insert(path);
    }

    fn address(&mut self, scheme: &str, rest: &str) {
        let host = rest.split(['/', '?']).next().unwrap_or_default();
        let here = host.strip_prefix("127.0.0.1:").or_else(|| host.strip_prefix("localhost:"));
        match here.and_then(|p| p.parse().ok()) {
            Some(port) if scheme == "http" || scheme == "tcp" => {
                self.local.insert(port);
            }
            _ => self.away = true,
        }
    }

    /// What a list the server wrote says. The list itself is read too.
    fn listed(&mut self, list: &Path) -> String {
        self.read.insert(list.to_path_buf());
        let mut text = String::new();
        let plain = std::fs::metadata(list).is_ok_and(|m| m.is_file());
        if !plain || std::fs::File::open(list).and_then(|f| f.take(MAX_LIST).read_to_string(&mut text)).is_err() {
            text.clear();
        }
        text
    }

    /// A `concatf` list the server wrote: an address a line and nothing else, such as the pieces of a disc's film.
    fn addresses(&mut self, list: &Path, depth: u8) {
        for line in self.listed(list).lines().filter(|l| !l.is_empty()) {
            self.input(OsStr::new(line), "", depth + 1);
        }
    }

    /// A list of files the server wrote, read for what it names.
    fn list(&mut self, list: &Path, depth: u8) {
        let text = self.listed(list);
        let folder = list.parent().unwrap_or(Path::new("/"));
        for line in text.lines() {
            let Some(named) = line.trim().strip_prefix("file ") else { continue };
            let named = unquote(named.trim());
            if named.contains(':') && !Path::new(&named).is_absolute() {
                self.input(OsStr::new(&named), "", depth + 1);
            } else {
                self.input(folder.join(named).as_os_str(), "", depth + 1);
            }
        }
    }

    /// A file or pattern FFmpeg writes. An empty file the server made is all that is opened; otherwise its folder,
    /// where FFmpeg makes files and renames them.
    fn output(&mut self, value: &OsStr) {
        let text = value.to_string_lossy();
        if text == "-" || text.starts_with("pipe:") || text.contains("://") {
            if let Some((scheme, rest)) = text.split_once("://") {
                self.address(scheme, rest);
            }
            return;
        }
        let path = absolute(Path::new(text.strip_prefix("file:").map_or(value, OsStr::new)));
        if path.starts_with("/dev") {
            return;
        }
        let playlist = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u8"));
        let made = !playlist && std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 0);
        match path.parent().filter(|_| !made) {
            Some(folder) => self.write.insert(folder.to_path_buf()),
            None => self.write.insert(path),
        };
    }

    /// The files a filter graph the server wrote reads: subtitles, a font, a table of colours.
    fn filters(&mut self, graph: &str) {
        for key in ["subtitles=", "ass=", "movie=", "lut3d=", "fontsdir=", "fontfile=", "textfile=", "filename="] {
            for (at, _) in graph.match_indices(key) {
                let value = unquote(&graph[at + key.len()..]);
                if Path::new(&value).is_absolute() {
                    self.read.insert(value.into());
                }
            }
        }
    }
}

/// A value as a filter graph or a list of files holds it: quoted, with a quote written as `'\''` (in a list) or
/// `'\\\''` (in a graph), and a backslash before what would otherwise mean something.
fn unquote(value: &str) -> String {
    let quoted = value.starts_with('\'');
    let mut rest = value.strip_prefix('\'').unwrap_or(value);
    let mut out = String::new();
    loop {
        if let Some(r) = rest.strip_prefix("'\\\\\\''").or_else(|| rest.strip_prefix("'\\''")) {
            out.push('\'');
            rest = r;
            continue;
        }
        let mut chars = rest.chars();
        match chars.next() {
            None => break,
            Some('\'') if quoted => break,
            Some(',' | ':' | ';' | '[') if !quoted => break,
            Some('\\') => out.extend(chars.next()),
            Some(c) => out.push(c),
        }
        rest = chars.as_str();
    }
    out
}

/// Words on a command line that mean the graphics chip is wanted.
const GPU: [&str; 12] = [
    "-hwaccel",
    "-init_hw_device",
    "nvenc",
    "cuvid",
    "cuda",
    "vaapi",
    "qsv",
    "_amf",
    "vulkan",
    "videotoolbox",
    "libplacebo",
    "v4l2m2m",
];

fn wants(program: &Path, args: &[OsString]) -> Wants {
    let probing = name_of(program).starts_with("ffprobe");
    let mut w = Wants::default();
    let mut format = String::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        w.gpu |= GPU.iter().any(|g| text.contains(g)) || text.contains("hwupload") || text.contains("opencl");
        w.cameras |= text.contains("v4l2m2m");
        match text.as_ref() {
            "-f" => format = args.next().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default(),
            "-i" => {
                if let Some(v) = args.next() {
                    if format == "lavfi" {
                        w.filters(&v.to_string_lossy());
                    } else {
                        w.input(v, &format, 0);
                    }
                }
                format.clear();
            }
            "-vf" | "-af" | "-filter_complex" | "-lavfi" => {
                if let Some(v) = args.next() {
                    w.filters(&v.to_string_lossy());
                }
            }
            t if t.starts_with("-filter") => {
                if let Some(v) = args.next() {
                    w.filters(&v.to_string_lossy());
                }
            }
            "-attach" => {
                if let Some(v) = args.next() {
                    w.input(v, "", 0);
                }
            }
            "-hls_segment_filename" | "-passlogfile" | "-progress" => {
                if let Some(v) = args.next() {
                    w.output(v);
                }
            }
            // ffprobe writes nothing: a name on its own is what it reads.
            _ if Path::new(arg).is_absolute() => {
                if probing {
                    w.input(arg, &format, 0);
                } else {
                    w.output(arg);
                }
            }
            _ => {}
        }
    }
    w
}

/// Names the folder in place of its files when there are many.
fn gathered(files: BTreeSet<PathBuf>) -> Vec<PathBuf> {
    let mut folders: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for f in files {
        folders.entry(f.parent().unwrap_or(Path::new("/")).to_path_buf()).or_default().push(f);
    }
    folders.into_iter().flat_map(|(folder, files)| if files.len() > MANY { vec![folder] } else { files }).collect()
}

fn script(program: &Path) -> bool {
    let mut start = [0u8; 2];
    std::fs::File::open(program).and_then(|mut f| f.read_exact(&mut start)).is_ok() && &start == b"#!"
}

/// What FFmpeg needs of itself: where it is, and the libraries beside it.
fn own(program: &Path) -> Vec<PathBuf> {
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let mut all = Vec::new();
    for p in [program, &real] {
        let Some(folder) = p.parent() else { continue };
        all.push(folder.to_path_buf());
        if folder.file_name().is_some_and(|n| n == "bin")
            && let Some(prefix) = folder.parent()
        {
            all.extend(["lib", "lib64"].map(|d| prefix.join(d)));
        }
    }
    for var in ["LD_LIBRARY_PATH", "LIBVA_DRIVERS_PATH"] {
        if let Some(list) = std::env::var_os(var) {
            all.extend(std::env::split_paths(&list).filter(|p| p.is_absolute()));
        }
    }
    all
}

/// Where fonts are, and what is kept of them, for text drawn into the picture.
fn fonts() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut read: Vec<PathBuf> =
        ["/etc/fonts", "/usr/share/fonts", "/usr/local/share/fonts", "/usr/local/etc/fonts"].map(PathBuf::from).into();
    let mut write = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()) {
        read.extend([".fonts", ".local/share/fonts", ".config/fontconfig"].map(|d| home.join(d)));
        write.push(home.join(".cache/fontconfig"));
    }
    (read, write)
}

/// The box for one start of `program` with these arguments. `None` for a program that isn't FFmpeg.
pub fn policy(program: &Path, args: &[OsString]) -> Option<Policy> {
    if !is_ffmpeg(program) {
        return None;
    }
    let mut w = wants(program, args);
    let (font_read, font_write) = fonts();
    let mut read = gathered(std::mem::take(&mut w.read));
    read.extend(own(program));
    read.extend(font_read);
    let mut write: Vec<PathBuf> = w.write.into_iter().collect();
    write.extend(font_write);
    let mut devices = Vec::new();
    if w.gpu {
        devices.push("gpu".to_owned());
        read.extend(
            ["/etc/vulkan", "/etc/OpenCL", "/etc/nvidia", "/etc/drirc", "/usr/share/drirc.d"].map(PathBuf::from),
        );
        write.push("/dev/shm".into());
    }
    if w.cameras {
        devices.push("tuner".to_owned());
    }
    let network = match (w.away, w.local.iter().next()) {
        (false, None) => Network::None,
        (false, Some(&port)) if w.local.len() == 1 => Network::Proxy(port),
        _ => Network::Open { tcp: Vec::new(), udp: Vec::new() },
    };
    Some(Policy {
        read,
        write,
        // Its own program, and, for a script that stands for it, what a script starts.
        tools: script(program),
        devices,
        network,
        // What a system lacks of the box is done without: what it has always holds, and a box that can't be made
        // where it should be starts nothing.
        waived: Layers::NAMES.map(str::to_owned).into(),
        ..Policy::default()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::proc::args;

    fn of(program: &str, a: &[&str]) -> Policy {
        policy(Path::new(program), &args(a)).unwrap()
    }

    #[test]
    fn only_ffmpeg_is_boxed() {
        assert!(policy(Path::new("/usr/bin/vainfo"), &[]).is_none());
        assert!(is_ffmpeg(Path::new("/a/ffmpeg.exe")) && is_ffmpeg(Path::new("ffprobe")));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_all_that_is_read_and_there_is_no_network() {
        let p = of("/usr/bin/ffprobe", &["-v", "error", "-i", "/media/a/Film.mkv"]);
        assert!(p.read.contains(&"/media/a/Film.mkv".into()) && !p.read.contains(&"/media/a".into()), "{p:?}");
        assert!(!p.write.iter().any(|w| w.starts_with("/media")));
        assert_eq!(p.network, Network::None);
        assert!(p.devices.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn outputs_addresses_filters_and_the_chip_are_given_what_they_name() {
        let p = of(
            "/usr/bin/ffmpeg",
            &[
                "-hwaccel",
                "vaapi",
                "-i",
                "http://127.0.0.1:4000/a",
                "-vf",
                "scale=2:2,subtitles='/media/Don'\\\\\\''t\\: Stop.srt'",
                "-hls_segment_filename",
                "/t/s/seg%05d.m4s",
                "/t/s/list.m3u8",
            ],
        );
        assert_eq!(p.network, Network::Proxy(4000));
        assert!(p.read.contains(&"/media/Don't: Stop.srt".into()), "{:?}", p.read);
        assert!(p.write.contains(&"/t/s".into()));
        assert_eq!(p.devices, ["gpu"]);
        let away = of("/usr/bin/ffmpeg", &["-i", "udp://239.0.0.1:1234", "-f", "null", "-"]);
        assert!(matches!(away.network, Network::Open { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn a_list_the_server_wrote_is_read_for_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("parts.ffconcat");
        std::fs::write(
            &list,
            "ffconcat version 1.0\nfile '/m/It'\\''s one.mkv'\nfile 'subfile,,start,0,end,9,,:/m/disc.iso'\n",
        )
        .unwrap();
        let p = policy(
            Path::new("/usr/bin/ffmpeg"),
            &args(["-f", "concat", "-i", list.to_str().unwrap(), "-f", "null", "-"]),
        )
        .unwrap();
        assert!(p.read.contains(&"/m/It's one.mkv".into()) && p.read.contains(&"/m/disc.iso".into()), "{:?}", p.read);
    }

    #[cfg(unix)]
    #[test]
    fn the_pieces_of_a_discs_film_are_read_from_the_list_in_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let (list, pieces) = (dir.path().join("disc.ffconcat"), dir.path().join("disc-1.txt"));
        std::fs::write(
            &pieces,
            "subfile,,start,0,end,9,,:/m/one disc.iso\nsubfile,,start,20,end,29,,:/m/one disc.iso\n",
        )
        .unwrap();
        std::fs::write(&list, format!("ffconcat version 1.0\nfile 'concatf:{}'\nduration 9\n", pieces.display()))
            .unwrap();
        let p = policy(
            Path::new("/usr/bin/ffmpeg"),
            &args(["-f", "concat", "-i", list.to_str().unwrap(), "-f", "null", "-"]),
        )
        .unwrap();
        assert!(p.read.contains(&"/m/one disc.iso".into()) && p.read.contains(&pieces), "{:?}", p.read);
    }
}
