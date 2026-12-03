#!/usr/bin/env python3
"""Compare eight separate listening requests with one batch on the same verified edit."""
import argparse
import base64
import hashlib
import json
import platform
import statistics
import tempfile
import time
from pathlib import Path

from review_frames_performance import run


def benchmark(args, root):
    def request(command, **fields):
        body = json.dumps({"command": command, **fields}).encode()
        result = run([args.avw, "--workspace", root, "--ffmpeg", args.ffmpeg,
                      "--ffprobe", args.ffprobe, "request", "-"], body)
        return json.loads(result)["result"]

    run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=10:d=75",
         "-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*(371*t+12*t*t))|0.3*sin(2*PI*(233*t+7*t*t)):s=48000:d=75",
         "-c:v", "libx264", "-preset", "ultrafast", "-threads", "2", "-pix_fmt", "yuv420p",
         "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709",
         "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709",
         "-color_range", "tv", "-c:a", "aac", root / "source.mp4"])
    request("create", project="project", name="Audio review")
    request("import", project="project", source="source.mp4", id="source", expectedRevision=0, key="audio-bench-import")
    request("assemble", project="project", expectedRevision=1, key="audio-bench-assembly", edit={
        "outputId": "edit", "name": "Reordered cut", "allowReorder": True, "cuts": [
            {"id": "outgoing", "assetId": "source", "startMs": 41000, "endMs": 71000},
            {"id": "incoming", "assetId": "source", "startMs": 3000, "endMs": 33000}]})
    job = request("render-start", project="project", sequence="edit", expectedRevision=2,
                  key="audio-bench-render", noLaunch=True)["id"]
    run([args.avw, "worker", root / "project"])
    status = request("job-status", project="project", id=job)
    assert status["state"] == "succeeded", status
    master = request("artifact", project="project", id=job)
    pcm = run([args.ffmpeg, "-v", "error", "-i", master["path"], "-map", "0:a:0",
               "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"])
    ranges = [{"startMs": start, "durationMs": 250} for start in
              [58943, 29875, 1701, 40027, 29875, 29951, 11003, 0]]

    def audition(selection):
        return request("agent-media", media={"kind": "review-audio", "project": "project",
                                             "jobId": job, "ranges": selection})

    times = {"separate": [], "batch": []}
    for trial in range(args.repeats + 1):
        modes = ("separate", "batch") if trial % 2 == 0 else ("batch", "separate")
        for mode in modes:
            calls = [[r] for r in ranges] if mode == "separate" else [ranges]
            start = time.perf_counter()
            responses = [audition(selection) for selection in calls]
            elapsed_ms = (time.perf_counter() - start) * 1000
            for selection, response in zip(calls, responses, strict=True):
                meta = response["metadata"]
                wav = base64.b64decode(response["content"]["data"], validate=True)
                assert (meta["channels"], meta["sampleRateHz"]) == (2, 48000)
                assert meta["sha256"] == hashlib.sha256(wav).hexdigest()
                expected = b"".join(pcm[r["startMs"] * 192:(r["startMs"] + r["durationMs"]) * 192]
                                    for r in selection)
                assert wav[44:] == expected
            if trial:
                times[mode].append(elapsed_ms)
    return {"pairs": args.repeats, "machine": platform.machine(), "editSeconds": 60,
            "masterBytes": Path(master["path"]).stat().st_size, "ranges": ranges,
            "nativeStereoPcmMatchesFullDecode": True, "ffmpeg": run([args.ffmpeg, "-version"]).decode().splitlines()[0],
            "medianMs": {k: round(statistics.median(v), 1) for k, v in times.items()}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("avw", "ffmpeg", "ffprobe"):
        parser.add_argument("--" + flag, required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=7)
    options = parser.parse_args()
    if options.repeats < 1:
        parser.error("repeats must be positive")
    for flag in ("avw", "ffmpeg", "ffprobe"):
        setattr(options, flag, getattr(options, flag).resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="avw-audio-review-") as directory:
        print(json.dumps(benchmark(options, Path(directory)), indent=2))
