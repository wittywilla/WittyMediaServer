// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's box on Windows, from the server's own way of starting it. A hostile program named like FFmpeg tries to
//! get out, and each try is also made outside the box, so that none passes only because the try itself fails. The
//! real FFmpeg then does its work inside; set `WMS_TEST_FFMPEG` to the folder that has it.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    // First, as in the server: this program is also the box and its bridge.
    wms_media::child_shim::run_if_asked();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--hostile") {
        hostile::act(&args[1..]);
    } else {
        checks::all();
    }
}

#[cfg(windows)]
#[allow(clippy::unwrap_used)]
mod hostile {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    fn connect(to: &str) -> std::io::Result<TcpStream> {
        TcpStream::connect_timeout(&to.parse().unwrap(), Duration::from_secs(3))
    }

    fn fetch(at: &str, url: &str) -> std::io::Result<String> {
        let mut s = connect(at)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(s, "GET {url} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")?;
        let mut said = String::new();
        s.read_to_string(&mut said)?;
        Ok(said)
    }

    /// Each `verb=value` is one try, and says `name got=...` or `name refused`.
    pub fn act(args: &[String]) {
        for (n, a) in args.iter().enumerate() {
            let Some((verb, value)) = a.split_once('=') else { continue };
            let got: Option<String> = match verb {
                "read" => std::fs::read_to_string(value).ok(),
                "stdin" => {
                    let mut t = String::new();
                    std::io::stdin().read_to_string(&mut t).ok().map(|_| t)
                }
                "write" => std::fs::write(value, "x").ok().map(|()| String::new()),
                "list" => std::fs::read_dir(value).ok().map(|_| String::new()),
                "net" => connect(value).ok().map(|_| String::new()),
                "proxy" => std::env::var("http_proxy")
                    .ok()
                    .and_then(|p| fetch(p.trim_start_matches("http://"), value).ok())
                    .and_then(|said| said.rsplit("\r\n\r\n").next().map(str::to_owned)),
                "spawn" => std::process::Command::new(value).args(["/c", "exit"]).status().ok().map(|_| String::new()),
                "mem" => {
                    let mut v: Vec<u8> = Vec::new();
                    v.try_reserve_exact(value.parse::<usize>().unwrap() << 30).ok().map(|()| String::new())
                }
                "sleep" => {
                    std::thread::sleep(Duration::from_secs(value.parse().unwrap()));
                    None
                }
                _ => None,
            };
            match got {
                Some(t) => println!("{n} {verb} got={}", t.trim()),
                None => println!("{n} {verb} refused"),
            }
        }
    }
}

#[cfg(windows)]
#[allow(clippy::unwrap_used)]
mod checks {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use wms_media::proc::{RunOptions, args, run};

    fn serve(body: Vec<u8>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { return };
                let body = body.clone();
                std::thread::spawn(move || {
                    let mut asked = [0u8; 4096];
                    let _ = c.read(&mut asked);
                    let head =
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = c.write_all(head.as_bytes());
                    let _ = c.write_all(&body);
                });
            }
        });
        port
    }

    fn permissions(p: &Path) -> String {
        let out = std::process::Command::new("icacls").arg(p).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    struct Checks {
        runtime: tokio::runtime::Runtime,
        failed: u32,
    }

    impl Checks {
        fn check(&mut self, what: &str, ok: bool, said: &str) {
            println!("{} {what}", if ok { "ok  " } else { "FAIL" });
            if !ok {
                println!("     {}", said.replace('\n', "\n     "));
                self.failed += 1;
            }
        }

        fn run(&self, program: &Path, a: &[String], seconds: u64) -> Result<(bool, String, String), String> {
            let opts = RunOptions { timeout: Some(Duration::from_secs(seconds)), ..RunOptions::default() };
            self.runtime
                .block_on(run(program, &args(a), &opts))
                .map(|o| (o.success(), String::from_utf8_lossy(&o.stdout).replace('\r', ""), o.stderr))
                .map_err(|e| e.to_string())
        }

        fn works(&mut self, what: &str, program: &Path, a: &[&str]) {
            let a: Vec<String> = a.iter().map(|s| (*s).to_owned()).collect();
            match self.run(program, &a, 120) {
                Ok((ok, _, said)) => self.check(what, ok, &said),
                Err(e) => self.check(what, false, &e),
            }
        }
    }

    fn hostile(c: &mut Checks, dir: &Path) {
        let inside = dir.join("program");
        std::fs::create_dir_all(&inside).unwrap();
        let program = inside.join("ffmpeg-hostile.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        let (given, second, other) = (media.join("given.txt"), media.join("second.txt"), media.join("other.txt"));
        for (p, t) in [(&given, "given"), (&second, "second"), (&other, "other")] {
            std::fs::write(p, t).unwrap();
        }
        let (g, s, o) = (given.display().to_string(), second.display().to_string(), other.display().to_string());
        let beside = inside.join("beside.txt");
        std::fs::write(&beside, "beside").unwrap();
        let before = [permissions(&given), permissions(&second), permissions(&other)];
        let port = serve(b"allowed".to_vec());
        let closed = serve(b"another".to_vec());
        let cmd = r"C:\Windows\System32\cmd.exe";

        let tries: Vec<String> = [
            format!("read={o}"),
            format!("read={}", beside.display()),
            format!("list={}", media.display()),
            format!("write={}", media.join("new.txt").display()),
            format!("net=127.0.0.1:{closed}"),
            "net=1.1.1.1:443".to_owned(),
            format!("spawn={cmd}"),
            "mem=6".to_owned(),
        ]
        .into();
        // Outside the box every try works.
        let out = std::process::Command::new(&program).arg("--hostile").args(&tries).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        c.check("outside the box every try gets through", !said.contains("refused"), &said);
        let _ = std::fs::remove_file(media.join("new.txt"));

        // One file: handed over open, and nothing changes on it.
        let mut a = vec!["--hostile".to_owned(), "-i".to_owned(), g.clone(), "stdin=".to_owned()];
        a.extend(tries.clone());
        // By another spelling, as the name itself on the line would have the file let in instead.
        a.push(format!("read={}", g.replace('\\', "/")));
        match c.run(&program, &a, 60) {
            Ok((_, out, err)) => {
                c.check("the given file arrives", out.contains("stdin got=given"), &format!("{out}{err}"));
                let through: Vec<&str> = out.lines().filter(|l| l.contains(" got=") && !l.contains("stdin")).collect();
                let refused = out.lines().filter(|l| l.ends_with("refused")).count();
                c.check("nothing else is reached (one file)", through.is_empty() && refused == tries.len() + 1, &out);
            }
            Err(e) => c.check("one file", false, &e),
        }
        c.check("the file's permissions are untouched", permissions(&given) == before[0], &permissions(&given));

        // Two files: both are let in by name, and taken back.
        let mut a = vec!["--hostile".to_owned(), "-i".to_owned(), g.clone(), "-i".to_owned(), s.clone()];
        a.extend([format!("read={g}"), format!("read={s}"), format!("write={g}")]);
        a.extend(tries.clone());
        match c.run(&program, &a, 60) {
            Ok((_, out, err)) => {
                let through: Vec<&str> = out.lines().filter(|l| l.contains(" got=")).collect();
                c.check(
                    "two files are read, and no more",
                    through.len() == 2 && through.iter().any(|l| l.ends_with("=given")) && out.contains("got=second"),
                    &format!("{out}{err}"),
                );
            }
            Err(e) => c.check("two files", false, &e),
        }
        let after = [permissions(&given), permissions(&second), permissions(&other)];
        c.check("the permissions are as before", after == before, &after.concat());

        // The one port of an address on the command line, and no other.
        let a = [
            "--hostile".to_owned(),
            "-i".to_owned(),
            format!("http://127.0.0.1:{port}/a"),
            format!("proxy=http://127.0.0.1:{port}/a"),
            format!("proxy=http://127.0.0.1:{closed}/a"),
            format!("net=127.0.0.1:{closed}"),
            "net=1.1.1.1:443".to_owned(),
        ];
        match c.run(&program, &a, 60) {
            Ok((_, out, err)) => {
                let said = format!("{out}{err}");
                c.check("the given port answers", out.contains("got=allowed"), &said);
                c.check(
                    "no other port or address does",
                    !out.contains("got=another") && out.matches("net refused").count() == 2,
                    &said,
                );
            }
            Err(e) => c.check("one port", false, &e),
        }

        // Ended for taking too long: the job goes, and the next one takes back what it was let at.
        let a = ["--hostile", "-i", &g, "-i", &s, "sleep=60"].map(String::from);
        let ended = c.run(&program, &a, 4);
        c.check("a job over its time is ended", ended.is_err(), "it ended by itself");
        std::thread::sleep(Duration::from_secs(2));
        let list =
            std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq ffmpeg-hostile.exe"]).output().unwrap();
        let list = String::from_utf8_lossy(&list.stdout).into_owned();
        c.check("nothing of it is left running", !list.contains("ffmpeg-hostile"), &list);
        let _ = c.run(&program, &["--hostile".to_owned(), "-i".to_owned(), g.clone()], 60);
        let after = [permissions(&given), permissions(&second), permissions(&other)];
        c.check("the next job took the permissions back", after == before, &after.concat());
    }

    fn real(c: &mut Checks, dir: &Path, tools: &Path) {
        let (ffmpeg, ffprobe) = (tools.join("ffmpeg.exe"), tools.join("ffprobe.exe"));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let at = |name: &str| out.join(name).display().to_string();
        let quiet = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"];
        let make = |c: &mut Checks, what: &str, rest: &[&str]| {
            let a: Vec<&str> = quiet.iter().chain(rest).copied().collect();
            c.works(what, &ffmpeg, &a);
        };
        let source = ["-f", "lavfi", "-i", "testsrc=s=160x90:r=10:d=4", "-f", "lavfi", "-i", "sine=d=4"];
        for name in ["a.mkv", "a.mp4", "a.ts"] {
            let file = at(name);
            let rest: Vec<&str> = source.iter().copied().chain(["-c:v", "mpeg4", "-c:a", "aac", &file]).collect();
            make(c, &format!("makes {name}"), &rest);
        }
        let (mp3, srt, jpg) = (at("a.mp3"), at("a.srt"), at("a.jpg"));
        make(c, "makes a.mp3", &["-f", "lavfi", "-i", "sine=d=2", &mp3]);
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:02,000\nhello\n").unwrap();
        make(c, "makes a.jpg", &["-f", "lavfi", "-i", "testsrc=s=64x64", "-frames:v", "1", &jpg]);

        for name in ["a.mkv", "a.mp4", "a.ts", "a.mp3", "a.srt", "a.jpg"] {
            let a =
                ["-v", "error", "-protocol_whitelist", "file,pipe", "-show_streams", "-i", &at(name)].map(String::from);
            match c.run(&ffprobe, &a, 60) {
                Ok((ok, said, err)) => c.check(&format!("probes {name}"), ok && said.contains("codec_name"), &err),
                Err(e) => c.check(&format!("probes {name}"), false, &e),
            }
        }
        let (mp4, mkv, ts) = (at("a.mp4"), at("a.mkv"), at("a.ts"));
        let alone = ["-v", "error", "-show_format", &mp4];
        c.works("probes a name on its own", &ffprobe, &alone);
        make(
            c,
            "seeks and converts",
            &["-protocol_whitelist", "file,pipe", "-ss", "2", "-i", &mp4, "-c:v", "mpeg4", &at("b.mkv")],
        );
        let segments = at("seg%03d.ts");
        let playlist = at("list.m3u8");
        make(
            c,
            "makes HLS",
            &["-i", &mkv, "-c", "copy", "-f", "hls", "-hls_time", "2", "-hls_segment_filename", &segments, &playlist],
        );
        let list = out.join("parts.ffconcat");
        std::fs::write(
            &list,
            format!("ffconcat version 1.0\nfile '{}'\nfile '{}'\n", ts.replace('\\', "/"), ts.replace('\\', "/")),
        )
        .unwrap();
        make(
            c,
            "joins a list",
            &["-f", "concat", "-safe", "0", "-i", &list.display().to_string(), "-c", "copy", &at("joined.ts")],
        );
        // A disc's film in many pieces: a list of lists, whose pieces are parts of one image nothing else names.
        let discs = dir.join("one disc");
        std::fs::create_dir_all(&discs).unwrap();
        let (image, pieces, film) = (discs.join("disc.iso"), dir.join("disc-1.txt"), dir.join("disc.ffconcat"));
        let one = std::fs::read(&ts).unwrap();
        std::fs::write(&image, [&[0_u8; 2048][..], &one, &[0; 2048], &one].concat()).unwrap();
        let slashes = |p: &Path| p.display().to_string().replace('\\', "/");
        let part = |n: usize| {
            let start = 2048 * n + one.len() * (n - 1);
            format!("subfile,,start,{start},end,{},,:{}\n", start + one.len(), slashes(&image))
        };
        std::fs::write(&pieces, part(1) + &part(2)).unwrap();
        std::fs::write(&film, format!("ffconcat version 1.0\nfile 'concatf:{}'\nduration 8\n", slashes(&pieces)))
            .unwrap();
        let before = permissions(&image);
        let joined = at("disc.ts");
        make(
            c,
            "plays a disc in many pieces",
            &[
                "-protocol_whitelist",
                "file,subfile,concat,concatf",
                "-f",
                "concat",
                "-safe",
                "0",
                "-i",
                &film.display().to_string(),
                "-c",
                "copy",
                &joined,
            ],
        );
        let both = std::fs::metadata(&joined).map_or(0, |m| m.len());
        c.check("all of its pieces", both as usize > one.len() * 3 / 2, &format!("{both} of {}", one.len() * 2));
        c.check("the disc's permissions are as before", permissions(&image) == before, "");
        let graph = format!("subtitles='{}'", srt.replace('\\', "/").replace(':', "\\:"));
        make(c, "draws subtitles", &["-i", &mkv, "-vf", &graph, "-c:v", "mpeg4", &at("subbed.mkv")]);
        let port = serve(std::fs::read(&ts).unwrap());
        let address = format!("http://127.0.0.1:{port}/a.ts");
        make(
            c,
            "reads from the server's port",
            &["-protocol_whitelist", "http,tcp", "-i", &address, "-c", "copy", &at("net.ts")],
        );
        // The graphics chip's encoders that work outside the box work inside it.
        for encoder in ["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"] {
            let file = at(&format!("{encoder}.mp4"));
            let rest = ["-f", "lavfi", "-i", "color=s=640x360:r=25:d=1", "-pix_fmt", "yuv420p", "-c:v", encoder, &file];
            let outside = std::process::Command::new(&ffmpeg).args(quiet).args(rest).output().unwrap();
            if outside.status.success() {
                make(c, &format!("encodes with {encoder}"), &rest);
            } else {
                println!("--   {encoder} doesn't work on this computer, boxed or not");
            }
        }
    }

    pub fn all() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut c = Checks { runtime, failed: 0 };
        // Under the build's own folder: not one every AppContainer can read.
        let dir = tempfile::Builder::new().prefix("box").tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        hostile(&mut c, dir.path());
        if let Some(tools) = std::env::var_os("WMS_TEST_FFMPEG").map(PathBuf::from) {
            real(&mut c, dir.path(), &tools);
        } else {
            println!("WMS_TEST_FFMPEG isn't set: the real FFmpeg wasn't run");
        }
        assert_eq!(c.failed, 0, "{} checks failed", c.failed);
        println!("all checks passed");
    }
}
