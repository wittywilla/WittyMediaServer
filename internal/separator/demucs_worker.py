# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Demucs kept ready between songs.

Starting Python, importing PyTorch and loading the model takes far longer than separating a
song on a graphics card does (measured: over a minute against 8 seconds, on a busy machine).
So the server starts this once, the first time a song is to be separated, and gives it one
song after another. It leaves by itself after a while with nothing to do, so the memory it
holds (the model, and the card's) comes back.

    python demucs_worker.py --model htdemucs --device cuda [--idle 600]
    python demucs_worker.py --model htdemucs --onnx htdemucs.onnx --provider dml

What it reads and says, a line each:

    stdout  READY                       the model is loaded
    stdin   {"input": "...", "output": "..."}   one song, and an empty folder for its parts
    stderr  the progress bar Demucs draws ("40%|####"), which the server reads the percent from
    stdout  DONE 8.2                    the parts are in <output>/<model>/<song>/, as Demucs writes them
    stdout  FAIL <why>                  that song failed; the server does it again its other way

Nothing here downloads anything: the model is the one the install fetched. It ends when
its input closes (the server stopped), on a line it can't read, or after --idle seconds.
"""
import argparse
import json
import os
import sys
import threading
import time


def say(line):
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


def main():
    p = argparse.ArgumentParser(prog="demucs_worker")
    p.add_argument("--model", default="htdemucs")
    p.add_argument("--device", default="cpu")
    p.add_argument("--onnx", help="the model converted for ONNX Runtime (demucs_onnx.py), for DirectML")
    p.add_argument("--provider", choices=["dml", "cpu"], default="dml")
    p.add_argument("--idle", type=float, default=600.0, help="seconds with nothing to do before leaving")
    a = p.parse_args()

    from pathlib import Path

    import torch
    from demucs.apply import apply_model
    from demucs.audio import save_audio
    from demucs.pretrained import get_model
    from demucs.separate import load_track

    if a.onnx:
        # The network runs through ONNX Runtime on the card; PyTorch keeps the spectrogram steps, on the processor.
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import demucs_onnx

        torch.set_num_threads(max(1, (os.cpu_count() or 2) - 1))
        model, inner = demucs_onnx.load_htdemucs()
        inner.forward = demucs_onnx.onnx_forward(inner, demucs_onnx.session(a.onnx, a.provider))
        device, where = "cpu", a.provider
    else:
        model = get_model(a.model)
        model.cpu()
        model.eval()
        device, where = a.device, a.device
        if device != "cpu":
            # The card's first use is slow (its libraries load); done now, it isn't part of the first song.
            with torch.no_grad():
                torch.zeros(1, device=device).sum().item()

    last = [time.time()]
    busy = [False]

    def watch():
        while True:
            time.sleep(5)
            if not busy[0] and time.time() - last[0] > a.idle:
                os._exit(0)

    threading.Thread(target=watch, daemon=True).start()
    say("READY")

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            job = json.loads(line)
            track, out = Path(job["input"]), Path(job["output"])
        except Exception:  # not a job: the server and this file disagree, so leave it to start again
            return 2
        busy[0] = True
        t0 = time.time()
        try:
            wav = load_track(track, model.audio_channels, model.samplerate)
            ref = wav.mean(0)
            wav = wav - ref.mean()
            wav = wav / ref.std().clamp_min(1e-8)
            with torch.no_grad():
                sources = apply_model(model, wav[None], device=device, shifts=1, split=True, overlap=0.25, progress=True, num_workers=0)[0]
            sources = sources * ref.std() + ref.mean()
            folder = out / a.model / track.name.rsplit(".", 1)[0]
            folder.mkdir(parents=True, exist_ok=True)
            for source, name in zip(sources, model.sources):
                save_audio(source.cpu(), str(folder / f"{name}.wav"), samplerate=model.samplerate, clip="rescale", as_float=False, bits_per_sample=16)
            del sources, wav
            if device not in ("cpu", "mps") and torch.cuda.is_available():
                torch.cuda.empty_cache()
            say(f"DONE {time.time() - t0:.1f} {where}")
        except BaseException as e:  # a full card, a song that can't be read: said, and the next song still gets its turn
            if isinstance(e, (KeyboardInterrupt, SystemExit)):
                raise
            say("FAIL " + " ".join(str(e).split())[:400])
        finally:
            busy[0] = False
            last[0] = time.time()
    return 0


if __name__ == "__main__":
    sys.exit(main())
