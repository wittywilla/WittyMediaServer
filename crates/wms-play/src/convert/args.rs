// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's command line for a conversion. Everything from the file (track titles, languages) goes in as a separate
//! argument, so nothing in a file can become an option, and only local files can be opened: every input is held to the
//! same list of formats as playing one (`wms_media::file_input`), and only a `wms_guard::Checked` input can be made.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use wms_guard::{Checked, Refused};
use wms_media::{MediaInfo, file_input};

use super::plan::{Action, Container, Plan, Step, StepKind};
use crate::hls::filters::escape_filter_path;

/// The files FFmpeg reads for a conversion, each looked at by the encryption guard (LIB2-107): the file itself and every
/// subtitle file that goes inside it.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// The video.
    pub source: Checked,
    /// Subtitle files to embed, in the order of the plan's embed steps.
    pub embeds: Vec<Checked>,
}

impl Inputs {
    /// Checks the video (with what the probe found) and every subtitle file the plan embeds.
    ///
    /// # Errors
    /// [`Refused`] when the guard finds a mark of encryption.
    pub fn check(plan: &Plan, source: &Path, info: Option<&MediaInfo>) -> Result<Inputs, Refused> {
        let source = wms_guard::check(source, info)?;
        let embeds =
            plan.embeds.iter().map(|e| wms_guard::check(Path::new(&e.path), None)).collect::<Result<Vec<_>, _>>()?;
        Ok(Inputs { source, embeds })
    }
}

/// Where a run of FFmpeg writes.
#[derive(Debug, Clone, Default)]
pub struct OutFiles {
    /// The new file (a temporary name).
    pub path: PathBuf,
    /// Subtitle files to write as well, one per exported track, in the plan's order.
    pub exports: Vec<PathBuf>,
    /// Pictures already pulled out of the source, for an MKV to attach.
    pub covers: Vec<PathBuf>,
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

struct Body(Vec<OsString>);

impl Body {
    fn add<I, S>(&mut self, items: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.0.extend(items.into_iter().map(Into::into));
    }
}

impl Plan {
    /// Builds FFmpeg's command line (LIB2-096 to LIB2-102).
    pub fn args(&self, inputs: &Inputs, out: &OutFiles) -> Vec<OsString> {
        let mut args =
            os(&["-hide_banner", "-nostdin", "-y", "-loglevel", "warning", "-nostats", "-progress", "pipe:1"]);
        for st in &self.steps {
            if st.kind == StepKind::Video && !st.encoder.is_empty() {
                args.extend(st.input_args.iter().map(OsString::from));
            }
        }
        // Files that arrive with broken times get new ones instead of stopping the job.
        args.extend(os(&["-fflags", "+genpts", "-analyzeduration", "20M", "-probesize", "20M"]));
        args.extend(file_input(inputs.source.as_path()));
        let mut input_of: Vec<(&str, usize)> = Vec::new();
        for (n, (e, c)) in self.embeds.iter().zip(&inputs.embeds).enumerate() {
            args.extend(file_input(c.as_path()));
            input_of.push((e.path.as_str(), n + 1));
        }
        // Burning a subtitle made of pictures needs the filter graph, which names its inputs.
        let maps = self.filter_graph(inputs.source.as_path(), &mut args);
        let (mut v_idx, mut a_idx, mut s_idx, mut t_idx) = (0usize, 0usize, 0usize, 0usize);
        let mut body = Body(Vec::new());
        for st in &self.steps {
            if matches!(st.action, Action::Drop | Action::Burn | Action::Export | Action::Leave | Action::Embed) {
                continue;
            }
            match st.kind {
                StepKind::Video => {
                    let n = v_idx.to_string();
                    let mapped = maps
                        .as_ref()
                        .filter(|(i, _)| *i == st.index && !st.encoder.is_empty())
                        .map(|(_, label)| label.clone());
                    body.add(["-map".to_string(), mapped.clone().unwrap_or_else(|| format!("0:{}", st.index))]);
                    if st.encoder.is_empty() {
                        body.add([format!("-c:v:{n}"), "copy".into()]);
                    } else {
                        body.add([format!("-c:v:{n}"), st.encoder.clone()]);
                        body.add(stream_args(&st.args, &format!("v:{n}")));
                        if !st.filters.is_empty() && mapped.is_none() {
                            body.add([format!("-filter:v:{n}"), st.filters.join(",")]);
                        }
                        if st.cfr > 0.0 {
                            body.add([
                                format!("-fps_mode:v:{n}"),
                                "cfr".into(),
                                format!("-r:v:{n}"),
                                format!("{:.3}", st.cfr),
                            ]);
                        } else {
                            body.add([format!("-fps_mode:v:{n}"), "passthrough".into()]);
                        }
                    }
                    if !st.tag.is_empty() {
                        body.add([format!("-tag:v:{n}"), st.tag.clone()]);
                    }
                    v_idx += 1;
                }
                StepKind::Cover => {
                    if self.container != Container::Mp4 {
                        continue; // an MKV holds a cover as an attached file: see below
                    }
                    let n = v_idx.to_string();
                    body.add([
                        "-map".to_string(),
                        format!("0:{}", st.index),
                        format!("-c:v:{n}"),
                        "copy".into(),
                        format!("-disposition:v:{n}"),
                        "attached_pic".into(),
                    ]);
                    v_idx += 1;
                }
                StepKind::Audio => {
                    let n = a_idx.to_string();
                    body.add(["-map".to_string(), format!("0:{}", st.index)]);
                    if st.encoder.is_empty() {
                        body.add([format!("-c:a:{n}"), "copy".into()]);
                    } else {
                        body.add([
                            format!("-c:a:{n}"),
                            st.encoder.clone(),
                            format!("-b:a:{n}"),
                            st.bitrate.clone(),
                            format!("-ac:a:{n}"),
                            st.channels.to_string(),
                        ]);
                        if st.encoder == "aac" || st.encoder == "libopus" {
                            // Odd layouts such as 5.1(side) stop these encoders otherwise.
                            body.add([
                                format!("-filter:a:{n}"),
                                format!("aformat=channel_layouts={}", layout_for(st.channels)),
                            ]);
                        }
                    }
                    if !st.disposition.is_empty() {
                        body.add([format!("-disposition:a:{n}"), st.disposition.clone()]);
                    }
                    if st.action == Action::Add {
                        body.add([format!("-metadata:s:a:{n}"), format!("title={}", st.title)]);
                    }
                    if !st.language.is_empty() {
                        body.add([format!("-metadata:s:a:{n}"), format!("language={}", st.language)]);
                    }
                    a_idx += 1;
                }
                StepKind::Subtitle => {
                    let n = s_idx.to_string();
                    body.add(["-map".to_string(), format!("0:{}", st.index)]);
                    if st.encoder.is_empty() {
                        body.add([format!("-c:s:{n}"), "copy".into()]);
                    } else {
                        body.add([format!("-c:s:{n}"), st.encoder.clone()]);
                    }
                    if !st.disposition.is_empty() {
                        body.add([format!("-disposition:s:{n}"), st.disposition.clone()]);
                    }
                    s_idx += 1;
                }
                StepKind::Attachment => {
                    body.add(["-map".to_string(), format!("0:{}", st.index), "-c:t".into(), "copy".into()]);
                    t_idx += 1;
                }
                StepKind::Data | StepKind::File => {}
            }
        }
        for e in &self.embeds {
            let n = s_idx.to_string();
            let input = input_of.iter().find(|(p, _)| *p == e.path).map_or(1, |(_, i)| *i);
            body.add(["-map".to_string(), format!("{input}:0")]);
            body.add([format!("-c:s:{n}"), if e.encoder == "copy" { "copy".to_string() } else { e.encoder.clone() }]);
            if !e.language.is_empty() {
                body.add([format!("-metadata:s:s:{n}"), format!("language={}", e.language)]);
            }
            if !e.disposition.is_empty() {
                body.add([format!("-disposition:s:{n}"), e.disposition.clone()]);
            }
            s_idx += 1;
        }
        let covers = self.cover_steps();
        for (cover, st) in out.covers.iter().zip(&covers) {
            let n = t_idx.to_string();
            body.add([OsString::from("-attach"), cover.as_os_str().to_owned()]);
            body.add([format!("-metadata:s:t:{n}"), format!("mimetype={}", cover_mime(&st.tag))]);
            body.add([format!("-metadata:s:t:{n}"), format!("filename={}", cover_name(st))]);
            t_idx += 1;
        }
        args.extend(body.0);
        args.extend(os(&[
            "-map_metadata",
            "0",
            "-map_chapters",
            "0",
            "-max_muxing_queue_size",
            "4096",
            "-max_interleave_delta",
            "0",
            "-avoid_negative_ts",
            "make_zero",
        ]));
        if self.container == Container::Mp4 {
            args.extend(os(&["-movflags", "+faststart", "-f", "mp4"]));
        } else {
            args.extend(os(&["-f", "matroska"]));
        }
        args.push(out.path.as_os_str().to_owned());
        for (ex, path) in self.exports.iter().zip(&out.exports) {
            args.extend([
                "-map".into(),
                format!("0:{}", ex.index).into(),
                "-c".into(),
                "copy".into(),
                "-f".into(),
                "sup".into(),
                path.as_os_str().to_owned(),
            ]);
        }
        args
    }

    /// Writes the graph for a burned-in subtitle onto `args`, and says which picture stream (by its stream number) comes out
    /// of it under which label.
    fn filter_graph(&self, source: &Path, args: &mut Vec<OsString>) -> Option<(u32, String)> {
        let burn = self.burn.as_ref()?;
        for st in &self.steps {
            if st.kind != StepKind::Video || st.encoder.is_empty() {
                continue;
            }
            // The main picture is always the first kept one.
            let chain = st.filters.join(",");
            let graph = if burn.text {
                let burn_in = format!("subtitles='{}':si={}", escape_filter_path(source), burn.sub_number);
                let chain = if chain.is_empty() { burn_in } else { format!("{burn_in},{chain}") };
                format!("[0:{}]{chain}[vout]", st.index)
            } else {
                // The picture subtitle goes over the source's own size, before any scaling.
                let (first, rest) = split_before_scale(&st.filters);
                let mut pre = format!("[0:{}]", st.index);
                let mut graph = String::new();
                if !first.is_empty() {
                    graph = format!("[0:{}]{}[base];", st.index, first.join(","));
                    pre = "[base]".into();
                }
                graph.push_str(&format!("{pre}[0:{}]overlay=eof_action=pass:format=auto", burn.index));
                if !rest.is_empty() {
                    graph.push(',');
                    graph.push_str(&rest.join(","));
                }
                graph.push_str("[vout]");
                graph
            };
            args.push("-filter_complex".into());
            args.push(graph.into());
            return Some((st.index, "[vout]".into()));
        }
        None
    }

    /// The covers an MKV has to carry as attached files.
    pub fn cover_steps(&self) -> Vec<&Step> {
        if self.container == Container::Mp4 {
            return Vec::new();
        }
        self.steps.iter().filter(|s| s.kind == StepKind::Cover && s.action == Action::Keep).collect()
    }
}

/// Parts the filters into those that run before a subtitle is drawn and those after: the size change and upload to the
/// graphics card come last.
fn split_before_scale(filters: &[String]) -> (&[String], &[String]) {
    match filters.iter().position(|f| f.starts_with("scale=-2") || f.starts_with("format=nv12")) {
        Some(i) => filters.split_at(i),
        None => (filters, &[]),
    }
}

/// A cover's MIME type.
pub fn cover_mime(codec: &str) -> &'static str {
    if codec == "png" { "image/png" } else { "image/jpeg" }
}

/// A cover's file extension.
pub fn cover_ext(codec: &str) -> &'static str {
    if codec == "png" { "png" } else { "jpg" }
}

fn cover_name(st: &Step) -> String {
    if st.title.is_empty() {
        return format!("cover.{}", cover_ext(&st.tag));
    }
    Path::new(&st.title)
        .file_name()
        .map_or_else(|| format!("cover.{}", cover_ext(&st.tag)), |n| n.to_string_lossy().into_owned())
}

/// Pulls one cover out of a file, as it's stored there.
pub fn cover_args(input: &Checked, cover_index: u32, out: &Path) -> Vec<OsString> {
    let mut args = os(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error"]);
    args.extend(file_input(input.as_path()));
    args.extend(os(&[
        "-map",
        &format!("0:{cover_index}"),
        "-frames:v",
        "1",
        "-c",
        "copy",
        "-f",
        "image2",
        "-update",
        "1",
    ]));
    args.push(out.as_os_str().to_owned());
    args
}

/// Turns encoder options into ones that apply to one stream.
pub(crate) fn stream_args(args: &[String], spec: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    for pair in args.chunks(2) {
        let [name, value] = pair else { break };
        let name = match name.as_str() {
            "-profile:v" => "-profile",
            "-q:v" => "-q",
            "-b:v" => "-b",
            n => n,
        };
        out.push(format!("{name}:{spec}"));
        out.push(value.clone());
    }
    out
}

fn layout_for(ch: u32) -> &'static str {
    match ch {
        0 | 1 => "mono",
        2 => "stereo",
        3 => "2.1",
        4 => "quad",
        5 => "5.0",
        6 => "5.1",
        7 => "6.1",
        _ => "7.1",
    }
}

/// Limits a command to a stretch of the film: `-ss` and `-t` go before the first input (a sample encode).
pub fn with_range(args: &[OsString], start: f64, length: f64) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len() + 4);
    let mut done = false;
    for (i, a) in args.iter().enumerate() {
        if !done && a == "-i" && (i == 0 || args[i - 1] != "-map") {
            out.extend(["-ss".into(), format!("{start:.3}").into(), "-t".into(), format!("{length:.3}").into()]);
            done = true;
        }
        out.push(a.clone());
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::plan::tests::{src as make_src, test_env};
    use super::super::plan::{PlanOptions, decide};
    use super::super::policy::*;
    use super::super::source::tests::{audio, h264};
    use super::*;

    fn text(args: &[OsString]) -> Vec<String> {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn checked(path: &Path) -> Inputs {
        Inputs { source: wms_guard::check(path, None).unwrap(), embeds: vec![] }
    }

    /// Port of TestStreamArgs.
    #[test]
    fn stream_args_apply_to_one_stream() {
        let got = stream_args(
            &["-preset", "fast", "-profile:v", "high", "-q:v", "60", "-b:v", "0", "-x265-params", "a=1"]
                .map(String::from),
            "v:1",
        );
        assert_eq!(
            got,
            ["-preset:v:1", "fast", "-profile:v:1", "high", "-q:v:1", "60", "-b:v:1", "0", "-x265-params:v:1", "a=1"]
                .map(String::from)
        );
    }

    /// Port of TestTitlesFromFilesStaySeparateArguments.
    #[test]
    fn titles_from_files_stay_separate_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("-evil name.mkv");
        std::fs::write(&path, b"not really a film").unwrap();
        let mut a = audio(1, "aac", 2, "en");
        (a.default, a.title) = (true, "-i /etc/passwd".into());
        let mut s = make_src("-evil name.mkv", 60.0, vec![h264(1080)], vec![a]);
        s.path = path.clone();
        let pl = decide(&s, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        let args = text(&pl.args(&checked(&path), &OutFiles { path: "/m/out.tmp".into(), ..OutFiles::default() }));
        assert!(
            !args.iter().any(|a| a == "/etc/passwd" || a.contains("passwd")),
            "a track title reached the command line: {args:?}"
        );
        let i = args.iter().position(|a| a == "-i").unwrap();
        assert_eq!(args[i + 1], path.to_string_lossy());
        assert_eq!(args[i - 1], "file,pipe");
    }

    /// Port of TestEveryInputKeepsToMediaFormats.
    #[test]
    fn every_input_keeps_to_media_formats() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("film.mkv");
        let srt = dir.path().join("film.en.srt");
        std::fs::write(&film, b"x").unwrap();
        std::fs::write(&srt, b"1\n").unwrap();
        let check = |what: &str, args: &[OsString]| {
            let a = text(args);
            let mut seen = 0;
            for (i, x) in a.iter().enumerate() {
                if x == "-i" {
                    seen += 1;
                    assert!(
                        a[..i].contains(&"-format_whitelist".to_string()),
                        "{what}: {:?} has no list of formats",
                        a[i + 1]
                    );
                }
            }
            assert!(seen > 0, "{what}: no input: {a:?}");
            seen
        };
        let cover = cover_args(&wms_guard::check(&film, None).unwrap(), 2, Path::new("/tmp/cover.jpg"));
        check("a cover", &cover);
        let mut pl = Plan::refuse("x");
        pl.container = Container::Mkv;
        assert_eq!(
            check(
                "a conversion",
                &pl.args(&checked(&film), &OutFiles { path: "/tmp/out.mkv".into(), ..OutFiles::default() })
            ),
            1
        );
        pl.embeds.push(Step { path: srt.to_string_lossy().into_owned(), encoder: "copy".into(), ..Step::default() });
        let inputs = Inputs::check(&pl, &film, None).unwrap();
        let args = pl.args(&inputs, &OutFiles { path: "/tmp/out.mkv".into(), ..OutFiles::default() });
        assert_eq!(check("with a subtitle file", &args), 2, "each input needs its own list of formats");
        let a = text(&args);
        assert!(a.windows(2).any(|w| w == ["-map", "1:0"]));
    }

    #[test]
    fn the_command_line_for_the_compatible_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, b"x").unwrap();
        let mut v = h264(2160);
        v.codec = "hevc".into();
        let mut a51 = audio(1, "ac3", 6, "en");
        a51.default = true;
        let mut s = make_src("a.mkv", 60.0, vec![v], vec![a51]);
        s.path = path.clone();
        let pl = decide(&s, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        let args = text(&pl.args(&checked(&path), &OutFiles { path: "/m/out.mp4".into(), ..OutFiles::default() }));
        let has = |w: &[&str]| args.windows(w.len()).any(|x| x.iter().zip(w).all(|(a, b)| a == b));
        assert!(has(&["-c:v:0", "libx264"]) && has(&["-fps_mode:v:0", "passthrough"]), "{args:?}");
        assert!(
            has(&["-c:a:0", "aac", "-b:a:0", "192k", "-ac:a:0", "2"]),
            "the added stereo track comes first: {args:?}"
        );
        assert!(
            has(&["-disposition:a:0", "default"])
                && has(&["-metadata:s:a:0", "title=Stereo"])
                && has(&["-metadata:s:a:0", "language=eng"]),
            "{args:?}"
        );
        assert!(has(&["-c:a:1", "copy"]) && has(&["-disposition:a:1", "0"]), "{args:?}");
        assert!(has(&["-filter:a:0", "aformat=channel_layouts=stereo"]));
        assert!(has(&["-movflags", "+faststart", "-f", "mp4", "/m/out.mp4"]));
        assert!(has(&["-map_metadata", "0", "-map_chapters", "0"]));
        assert!(args.windows(2).any(|w| w[0] == "-filter:v:0" && w[1].contains("scale=-2:1080")));
        assert_eq!(args.last().unwrap(), "/m/out.mp4");
        // A constant rate is asked for by number.
        let mut vv = h264(1080);
        vv.variable = true;
        vv.fps = 23.976;
        let mut s2 = make_src("a.mkv", 60.0, vec![vv], vec![]);
        s2.path = path.clone();
        let pl = decide(&s2, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        let args = text(&pl.args(&checked(&path), &OutFiles { path: "/m/o.mp4".into(), ..OutFiles::default() }));
        assert!(args.windows(4).any(|w| w == ["-fps_mode:v:0", "cfr", "-r:v:0", "23.976"]), "{args:?}");
    }

    /// Burning a subtitle goes through the filter graph, before any scaling when it is a picture.
    #[test]
    fn burning_a_subtitle() {
        use super::super::source::{SubStream, tests::sub};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("It's [odd].mkv");
        std::fs::write(&path, b"x").unwrap();
        let mut v = h264(2160);
        v.codec = "hevc".into();
        let mut a = audio(1, "aac", 2, "en");
        a.default = true;
        let mut s = make_src("a.mkv", 60.0, vec![v], vec![a]);
        s.path = path.clone();
        let mut pgs: SubStream = sub(2, "hdmv_pgs_subtitle", "en");
        pgs.forced = true;
        s.subs = vec![pgs];
        let pl = decide(&s, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        assert!(pl.burn.is_some());
        let args = text(&pl.args(&checked(&path), &OutFiles { path: "/m/o.mp4".into(), ..OutFiles::default() }));
        let graph = &args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(
            graph.starts_with("[0:0]") && graph.contains("overlay=eof_action=pass") && graph.ends_with("[vout]"),
            "{graph}"
        );
        assert!(args.windows(2).any(|w| w == ["-map", "[vout]"]));
        assert!(!args.iter().any(|a| a.starts_with("-filter:v")), "the filters are in the graph");
        // A text subtitle is drawn by the subtitles filter, with the file name escaped for the graph.
        let mut s = s.clone();
        s.subs = vec![{
            let mut t = sub(2, "subrip", "en");
            t.forced = true;
            t
        }];
        let pl = decide(&s, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        let mut p = preset_policy(PresetId::Compatible).unwrap();
        p.subtitles.forced = ForcedChoice::Burn;
        let pl2 = decide(&s, &p, &test_env(), PlanOptions::default());
        let _ = pl;
        let args = text(&pl2.args(&checked(&path), &OutFiles { path: "/m/o.mp4".into(), ..OutFiles::default() }));
        let graph = &args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(graph.contains("subtitles='") && graph.contains("si=0") && graph.contains(r"\'"), "{graph}");
    }

    #[test]
    fn exports_covers_and_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, b"x").unwrap();
        let mut s = make_src("a.mkv", 60.0, vec![h264(1080)], vec![]);
        s.path = path.clone();
        s.covers = vec![super::super::source::Picture {
            index: 1,
            codec: "png".into(),
            title: "../x/front.png".into(),
            name: "../x/front.png".into(),
            number: 1,
        }];
        let pl = decide(&s, &preset_policy(PresetId::BestQuality).unwrap(), &test_env(), PlanOptions::default());
        let out = OutFiles { path: "/m/o.mkv".into(), covers: vec!["/w/cover0.png".into()], exports: vec![] };
        let args = text(&pl.args(&checked(&path), &out));
        assert!(args.windows(2).any(|w| w == ["-attach", "/w/cover0.png"]));
        assert!(
            args.contains(&"mimetype=image/png".to_string()) && args.contains(&"filename=front.png".to_string()),
            "{args:?}"
        );
        assert!(args.windows(2).any(|w| w == ["-f", "matroska"]));
        // An MP4 carries the cover as a stream instead.
        let mut p = preset_policy(PresetId::BestQuality).unwrap();
        p.container = ContainerChoice::Mp4;
        let pl = decide(&s, &p, &test_env(), PlanOptions::default());
        let args = text(&pl.args(&checked(&path), &OutFiles { path: "/m/o.mp4".into(), ..OutFiles::default() }));
        assert!(args.windows(2).any(|w| w == ["-disposition:v:1", "attached_pic"]), "{args:?}");
        // Sample encodes limit the range, before the input.
        let ranged = text(&with_range(
            &pl.args(&checked(&path), &OutFiles { path: "/m/o.mp4".into(), ..OutFiles::default() }),
            100.0,
            20.0,
        ));
        let ss = ranged.iter().position(|a| a == "-ss").unwrap();
        assert_eq!(ranged[ss + 1], "100.000");
        assert!(ss < ranged.iter().position(|a| a == "-i").unwrap());
        assert_eq!(ranged.iter().filter(|a| *a == "-ss").count(), 1);
        assert_eq!(cover_ext("png"), "png");
        assert_eq!(cover_mime("mjpeg"), "image/jpeg");
    }
}
