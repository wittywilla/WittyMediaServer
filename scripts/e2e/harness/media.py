# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""A tiny media set made with FFmpeg on the spot: test pictures and silence, with made-up names.

Never anyone's real media, and nothing to hear: every sound track is digital silence.
"""
import pathlib
import subprocess

FILMS = [
    # (folder and file name, year, seconds, container)
    ("Witty Test Film One", 2001, 8, "mp4"),
    ("Witty Test Film Two", 2003, 6, "mkv"),
]
SHOW = "Witty Test Show"
# The first episode is long enough to resume: the server picks up from 60 s, until 92% is watched
# (wms-library's RESUME_FLOOR_MS and WATCHED_SHARE). Its file stays the same size: the bitrate follows the length.
EPISODES = [(1, 1, 90), (1, 2, 6)]
SONGS = [("Witty Test Band", "Witty Test Album", 1, "Witty Test Song", 4)]


# A video file under 5 MB is a sample to the scanner and never a title (LIB-016), as it was in Go. Each test video is
# made a little over that: a test picture with moving grain, which doesn't compress, at a fixed rate.
VIDEO_BYTES = 5 * 1024 * 1024


def ffmpeg_video(ffmpeg, out, seconds, colour_shift=0):
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists() and out.stat().st_size > VIDEO_BYTES:
        return
    rate = (VIDEO_BYTES * 8 * 13 // 10) // seconds  # bits a second for 30% over, before the sound and the container
    cmd = [
        ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "lavfi", "-i", f"testsrc2=size=640x360:rate=25,hue=h={colour_shift},noise=alls=60:allf=t+u",
        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo",
        "-t", str(seconds),
        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "50",
        "-b:v", str(rate), "-minrate", str(rate), "-maxrate", str(rate), "-bufsize", str(rate),
        "-x264-params", "nal-hrd=cbr",
        "-c:a", "aac", "-b:a", "64k",
        "-metadata", f"title={out.stem}",
    ]
    if out.suffix == ".mp4":
        cmd += ["-movflags", "+faststart"]
    subprocess.run(cmd + [str(out)], check=True)
    size = out.stat().st_size
    assert size > VIDEO_BYTES, f"{out.name} came out {size} bytes: the scanner would take it for a sample"


def ffmpeg_song(ffmpeg, out, seconds, artist, album, title, track):
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        return
    subprocess.run([
        ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", str(seconds),
        "-c:a", "flac",
        "-metadata", f"artist={artist}", "-metadata", f"album_artist={artist}", "-metadata", f"album={album}",
        "-metadata", f"title={title}", "-metadata", f"track={track}",
        str(out),
    ], check=True)


def make(root, ffmpeg):
    """Makes the set under root (kept between runs: it is only made once) and says what is where."""
    root = pathlib.Path(root)
    films = root / "films"
    for i, (name, year, seconds, ext) in enumerate(FILMS):
        ffmpeg_video(ffmpeg, films / f"{name} ({year})" / f"{name} ({year}).{ext}", seconds, colour_shift=i * 90)
    shows = root / "shows"
    for season, episode, seconds in EPISODES:
        ffmpeg_video(
            ffmpeg,
            shows / SHOW / f"Season {season:02d}" / f"{SHOW} - S{season:02d}E{episode:02d}.mkv",
            seconds,
            colour_shift=180 + episode * 20,
        )
    music = root / "music"
    for artist, album, track, title, seconds in SONGS:
        ffmpeg_song(ffmpeg, music / artist / album / f"{track:02d} {title}.flac", seconds, artist, album, title, track)
    return {
        "root": str(root),
        "films": str(films),
        "shows": str(shows),
        "music": str(music),
        "discs": str(root / "discs"),
        "filmTitles": [n for n, *_ in FILMS],
        "show": SHOW,
        "episodes": len(EPISODES),
    }
