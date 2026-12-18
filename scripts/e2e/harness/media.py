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
EPISODES = [(1, 1, 6), (1, 2, 6)]
SONGS = [("Witty Test Band", "Witty Test Album", 1, "Witty Test Song", 4)]


def ffmpeg_video(ffmpeg, out, seconds, colour_shift=0):
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        return
    cmd = [
        ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "lavfi", "-i", f"testsrc2=size=320x180:rate=25,hue=h={colour_shift}",
        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo",
        "-t", str(seconds),
        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "50",
        "-c:a", "aac", "-b:a", "64k",
        "-metadata", f"title={out.stem}",
    ]
    if out.suffix == ".mp4":
        cmd += ["-movflags", "+faststart"]
    subprocess.run(cmd + [str(out)], check=True)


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
