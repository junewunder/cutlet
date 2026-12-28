# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Match OBS mic tracks and optionally make a camera-timed 16:9 screen insert."""
import argparse
import json
import subprocess
from pathlib import Path

import numpy as np

RATE = 8000


def duration(path):
    return float(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "format=duration",
        "-of", "csv=p=0", path,
    ]))


def mic(path, track, start, length):
    data = subprocess.check_output([
        "ffmpeg", "-v", "error", "-ss", str(start), "-i", path, "-t", str(length),
        "-map", f"0:a:{track}", "-ac", "1", "-af", f"aresample={RATE}:async=1:first_pts=0",
        "-f", "f32le", "-",
    ])
    return np.frombuffer(data, dtype="<f4").astype(float)


def offset(a, b):
    # Positive means the screen recording started later than the camera.
    n = min(len(a), len(b))
    if n < RATE:
        raise ValueError("Need at least one second of shared mic audio")
    a, b = a[:n] - a[:n].mean(), b[:n] - b[:n].mean()
    norm = np.linalg.norm(a) * np.linalg.norm(b)
    if norm < 1e-9:
        raise ValueError("Silent reference track")
    corr = np.fft.irfft(np.fft.rfft(a, 2*n) * np.fft.rfft(b, 2*n).conj()) / norm
    limit = min(RATE * 2, n // 3)
    peaks = np.concatenate((corr[-limit:], corr[:limit+1]))
    i = int(peaks.argmax())
    score = peaks[i]
    peaks[max(0, i-80):i+81] = 0
    if score < 0.35 or peaks.max() > 0.95 * score:
        raise ValueError("Ambiguous microphone match. Check tracks and sync marks.")
    return (i - limit) / RATE, round(float(score), 3)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("camera", type=Path)
    parser.add_argument("screen", type=Path)
    parser.add_argument("--output", type=Path, help="New video-only 1080p MP4")
    args = parser.parse_args()
    length = duration(args.camera)
    screen_length = duration(args.screen)
    common = min(length, screen_length)
    window = min(12, common / 2)
    matches = [
        offset(mic(args.camera, 1, t, window), mic(args.screen, 0, t, window))
        for t in (0, common-window)
    ]
    print(json.dumps(dict(head=matches[0], tail=matches[1])))
    delay = matches[0][0]
    if abs(delay - matches[1][0]) > 1/30:
        raise SystemExit("Sync varies by more than one frame. Inspect before editing.")
    if abs(length - screen_length - delay) > 0.5:
        raise SystemExit("Recording endpoints differ by over half a second. Check the file pair.")
    if args.output:
        filters = (
            f"trim=start={max(0,-delay)},setpts=PTS-STARTPTS,fps=30,"
            f"tpad=start_mode=clone:start_duration={max(0,delay)}:stop_mode=clone:stop=-1,"
            "scale=1920:1080:force_original_aspect_ratio=decrease:force_divisible_by=2,"
            "pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1"
        )
        subprocess.run([
            "ffmpeg", "-v", "error", "-n", "-i", args.screen, "-an", "-vf", filters,
            "-t", str(length), "-c:v", "libx264", "-crf", "17", "-preset", "veryfast",
            "-pix_fmt", "yuv420p", args.output,
        ], check=True)


if __name__ == "__main__":
    main()
