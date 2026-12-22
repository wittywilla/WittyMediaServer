# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Demucs kept ready between songs: loading PyTorch and the model costs far more than separating a
song on a graphics card does, so the server starts this once and gives it one song after another.

    python demucs_worker.py --model htdemucs --device cpu|cuda|mps
    python demucs_worker.py --model htdemucs --onnx htdemucs.onnx --provider dml

    stdout  READY                       the model is loaded
    stdin   {"input": "...", "output": "..."}   one song, and an empty folder for its parts
    stderr  the progress bar Demucs draws ("40%|####")
    stdout  DONE                        the parts are in <output>/<model>/<song>/
    stdout  FAIL <why>                  that song failed; the next one still gets its turn

Nothing here downloads anything: the model is the one the install fetched. It ends when its input
closes (the server stops it after a while with nothing to do, or is stopping itself).
"""
import argparse
import json
import os
import sys


def say(line):
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


def main():
    p = argparse.ArgumentParser(prog="demucs_worker")
    p.add_argument("--model", default="htdemucs")
    p.add_argument("--device", default="cpu")
    p.add_argument("--onnx", help="the model converted for ONNX Runtime (demucs_onnx.py), for DirectML")
    p.add_argument("--provider", choices=["dml", "cpu"], default="dml")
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
        device = "cpu"
    else:
        model = get_model(a.model)
        model.cpu()
        model.eval()
        device = a.device
        if device != "cpu":
            # The card's first use is slow (its libraries load); done now, it isn't part of the first song.
            with torch.no_grad():
                torch.zeros(1, device=device).sum().item()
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
        try:
            wav = load_track(track, model.audio_channels, model.samplerate)
            ref = wav.mean(0)
            wav = (wav - ref.mean()) / ref.std().clamp_min(1e-8)
            with torch.no_grad():
                sources = apply_model(model, wav[None], device=device, shifts=1, split=True, overlap=0.25, progress=True, num_workers=0)[0]
            sources = sources * ref.std() + ref.mean()
            folder = out / a.model / track.name.rsplit(".", 1)[0]
            folder.mkdir(parents=True, exist_ok=True)
            for source, name in zip(sources, model.sources):
                save_audio(source.cpu(), str(folder / f"{name}.wav"), samplerate=model.samplerate, clip="rescale", as_float=False, bits_per_sample=16)
            del sources, wav
            if device == "cuda":
                torch.cuda.empty_cache()
            say("DONE")
        except BaseException as e:  # a full card, a song that can't be read: said, and the next song still gets its turn
            if isinstance(e, (KeyboardInterrupt, SystemExit)):
                raise
            say("FAIL " + " ".join(str(e).split())[:400])
    return 0


if __name__ == "__main__":
    sys.exit(main())
