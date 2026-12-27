# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2.0", "pillow>=11"]
# ///
"""Cutlet's deterministic media operations. Times in seconds, half-open intervals."""

import argparse
import hashlib
import json
import math
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

EDIT = Path("edit.json")
OUT = Path("out")
FPS = 30


def run(*args):
    return subprocess.check_output(list(map(str, args)))


def ff(*args):
    return run(
        "ffmpeg",
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-y",
        *args,
    )


def probe(path):
    return json.loads(
        run(
            "ffprobe",
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
            path,
        )
    )


def digest(x):
    return hashlib.sha256(
        json.dumps(x, sort_keys=True, allow_nan=False).encode()
    ).hexdigest()


def fingerprint(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def save(path, obj):
    path.write_text(
        json.dumps(obj, indent=2, ensure_ascii=False, allow_nan=False) + "\n"
    )


def require(test, msg):
    if not test:
        raise ValueError(msg)


def audio(path):
    data = ff("-i", path, "-vn", "-ac", 1, "-ar", 16000, "-f", "s16le", "-")
    return np.frombuffer(data, dtype="<i2").astype(np.float32) / 32768


def rough(path, words):
    a = audio(path)
    duration = float(probe(path)["format"]["duration"])
    blocks = a[: len(a) // 320 * 320].reshape(-1, 320)
    rms = np.sqrt(np.mean(blocks**2, axis=1))
    quiet = rms < 10 ** (-38 / 20)
    changes = np.flatnonzero(np.diff(np.r_[False, quiet, False])).reshape(-1, 2) * 0.02
    gaps = [
        (max(0, x + 0.14), min(duration, y - 0.18)) for x, y in changes if y - x >= 0.65
    ]
    # Snap to speech-safe boundaries. A transcript always wins over silence.
    spans = []
    last = 0
    for x, y in gaps:
        if any(w["start"] < y and w["end"] > x for w in words):
            continue
        if x - last >= 0.35:
            spans.append((last, x, True, "speech"))
        else:
            x = last
        spans.append((x, y, False, "pause"))
        last = y
    if duration - last >= 0.35:
        spans.append((last, duration, True, "speech"))
    elif spans:
        spans[-1] = (spans[-1][0], duration, False, "pause")
    # Bound the number of caption layers even for uninterrupted narration.
    pieces = []
    for x, y, keep, why in spans:
        while keep and y - x > 15 and words:
            boundaries = [w["end"] for w in words if x + 6 < w["end"] <= x + 12]
            if not boundaries:
                break
            t = boundaries[-1]
            pieces.append((x, t, keep, why))
            x = t
        pieces.append((x, y, keep, why))
    spans = pieces
    scenes = {}
    seen = {}
    for i, (x, y, keep, reason) in enumerate(spans):
        line = " ".join(w["text"] for w in words if x <= w["start"] < y)
        norm = re.findall(r"\w+", line.lower())
        key = f"s{i + 1:03}"
        if keep and len(norm) >= 4:
            prefix = tuple(norm[:4])
            if prefix in seen:
                earlier = scenes[seen[prefix]]
                if norm[: len(earlier["text"].split())] == re.findall(
                    r"\w+", earlier["text"].lower()
                ):
                    earlier.update(keep=False, reason="possible retake")
            seen[prefix] = key
        scenes[key] = dict(
            start=round(x, 4),
            end=round(y, 4),
            keep=keep,
            reason=reason,
            text=line,
            intent=line or reason,
            title="",
            gain=0,
            zoom=1,
        )
    return scenes


def init(path, transcript, vertical):
    require(
        not EDIT.exists(),
        "edit.json exists. Use a new project or move the current edit first.",
    )
    words = []
    if transcript:
        data = json.loads(Path(transcript).read_text())
        if "segments" in data:
            words = [w for s in data["segments"] for w in s["words"]]
            words = [
                dict(text=w["word"].strip(), start=w["start"], end=w["end"])
                for w in words
            ]
        else:
            words = [
                dict(text=w["text"], start=w["start"] / 1000, end=w["end"] / 1000)
                for w in data["words"]
            ]
    scenes = rough(path, words)
    save(
        EDIT,
        dict(
            source=str(Path(path).resolve()),
            size=[1080, 1920] if vertical else [1920, 1080],
            words=words,
            scenes=scenes,
            versions={"main": list(scenes)},
            notes=[],
        ),
    )


def validate(p):
    w, h = p["size"]
    require(
        all(isinstance(x, int) and 240 <= x <= 4096 and x % 2 == 0 for x in (w, h)),
        "invalid canvas",
    )
    info = probe(p["source"])
    require(
        {"video", "audio"} <= {s["codec_type"] for s in info["streams"]},
        "need video and audio",
    )
    duration = float(info["format"]["duration"])
    require(p["versions"], "no versions")
    for name, ids in p["versions"].items():
        require(name.lower() != "source", "source is reserved for the player proxy")
        require(
            Path(p["source"]).resolve() != (OUT / (name + ".mp4")).resolve(),
            "source cannot be an output file",
        )
        require(
            re.fullmatch("[a-zA-Z0-9_-]+", name) and len(ids) == len(set(ids)),
            f"invalid version or duplicate scene in {name}",
        )
        require(any(p["scenes"][k]["keep"] for k in ids), f"{name} has no kept scenes")
    for key, s in p["scenes"].items():
        require(re.fullmatch("[a-zA-Z0-9_-]+", key), f"bad ID {key}")
        x, y = s["start"], s["end"]
        require(
            0 <= x < y <= duration + 0.001 and y - x >= 0.2,
            f"{key} invalid range {x}–{y}",
        )
        require(
            -30 <= s["gain"] <= 18 and 1 <= s["zoom"] <= 2,
            f"{key} gain or zoom outside limits",
        )
        if s.get("broll"):
            b = s["broll"]
            require(
                0 <= b.get("start", 0)
                and b.get("start", 0) + y - x
                <= float(probe(b["path"])["format"]["duration"]) + 0.001,
                f"{key} B-roll too short",
            )
        if s.get("sfx"):
            e = s["sfx"]
            require(
                0 <= e["at"] < y - x
                and -60 <= e["gain"] <= 0
                and Path(e["path"]).is_file(),
                f"{key} invalid sound cue",
            )
        if s.get("art"):
            require(Path(s["art"]).is_file(), f"{key} missing art")
        if s["keep"]:
            for word in p["words"]:
                if any(word["start"] + 0.045 < t < word["end"] - 0.045 for t in (x, y)):
                    raise ValueError(
                        f"{key} cuts through {word['text']} at {word['start']}s"
                    )
    return duration


def cues(p, s):
    items = [w for w in p["words"] if s["start"] <= w["start"] < s["end"]]
    groups = []
    for w in items:
        if (
            not groups
            or len(groups[-1][2]) + len(w["text"]) > 25
            or w["start"] - groups[-1][1] > 0.35
        ):
            groups.append([w["start"], w["end"], w["text"]])
        else:
            groups[-1][1] = w["end"]
            groups[-1][2] += " " + w["text"]
    return [[max(0, x - s["start"]), y - s["start"], t] for x, y, t in groups]


def card(size, text, font, caption=False):
    w, h = size
    img = Image.new("RGBA", size)
    draw = ImageDraw.Draw(img)
    for n in range(int(min(size) * 0.068), 10, -1):
        face = ImageFont.truetype(font, n)
        if draw.textlength(text, font=face) < w * 0.84:
            break
    require(
        draw.textlength(text, font=face) < w * 0.86 and "\n" not in text,
        f"text too wide: {text}",
    )
    pos = (w // 2, int(h * (0.79 if caption else 0.15)))
    x, y, r, b = draw.textbbox(pos, text, font=face, anchor="mm")
    draw.rounded_rectangle(
        (x - 16, y - 10, r + 16, b + 10), 9, fill="#101724ee" if caption else "#c8ff76"
    )
    draw.text(pos, text, font=face, anchor="mm", fill="white" if caption else "#101724")
    return img


def render(p, s, sub, font, dest, tmp):
    w, h = p["size"]
    frames = round((s["end"] - s["start"]) * FPS)
    d = frames / FPS
    zw, zh = [2 * math.ceil(i * s["zoom"] / 2) for i in (w, h)]
    args = ["-ss", s["start"], "-t", s["end"] - s["start"], "-i", p["source"]]
    visual = 0
    if s.get("broll"):
        visual = 1
        args += [
            "-ss",
            s["broll"].get("start", 0),
            "-t",
            s["end"] - s["start"],
            "-i",
            s["broll"]["path"],
        ]
    filters = [
        f"[{visual}:v]fps={FPS},scale={zw}:{zh}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1,tpad=stop_mode=clone:stop_duration=0.1,trim=end_frame={frames},setpts=PTS-STARTPTS[v0]"
    ]
    layers = []
    if s.get("art"):
        with Image.open(s["art"]) as im:
            layers.append((0, d, im.convert("RGBA").resize((w, h))))
    if s["title"]:
        layers.append((0, d, card((w, h), s["title"], font)))
    for x, y, t in sub:
        layers.append((x, y, card((w, h), t, font, True)))
    for i, (x, y, img) in enumerate(layers, 1):
        file = tmp / f"{i}.png"
        img.save(file)
        args.extend(["-i", file])
        filters.append(
            f"[v{i - 1}][{i + visual}:v]overlay=enable='gte(t,{x})*lt(t,{y})'[v{i}]"
        )
    af = f"aresample=48000,volume={s['gain']}dB,apad,atrim=end_sample={frames * 1600},afade=in:d=0.008,afade=out:st={d - 0.008}:d=0.008"
    filters.append(f"[0:a:0]{af}[voice]")
    track = "voice"
    if s.get("sfx"):
        e = s["sfx"]
        args += ["-i", e["path"]]
        filters.append(
            f"[{visual + len(layers) + 1}:a]volume={e['gain']}dB,adelay={round(1000 * e['at'])}:all=1[cue]"
        )
        filters.append("[voice][cue]amix=duration=first:normalize=0[mix]")
        track = "mix"
    ff(
        *args,
        "-filter_complex",
        ";".join(filters),
        "-map",
        f"[v{len(layers)}]",
        "-map",
        f"[{track}]",
        "-ac",
        2,
        "-c:a",
        "pcm_s16le",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        17,
        "-pix_fmt",
        "yuv420p",
        dest,
    )


def db(a):
    return round(20 * math.log10(max(1e-7, float(np.sqrt(np.mean(a * a))))), 1)


def longest(mask):
    edges = np.flatnonzero(np.diff(np.r_[False, mask, False])).reshape(-1, 2)
    return max((int(b - a) for a, b in edges), default=0)


def thumbnails(path):
    return np.frombuffer(
        ff("-i", path, "-an", "-vf", "scale=40:24,format=gray", "-f", "rawvideo", "-"),
        np.uint8,
    ).reshape(-1, 960)


def scene_signatures(clip):
    """Hash the display-order luma proxy for every frame before muxing."""
    stamp = clip.with_suffix(".frames")
    if not stamp.exists():
        signature = hashlib.sha256(thumbnails(clip)).hexdigest()
        with tempfile.NamedTemporaryFile(
            dir=clip.parent, delete=False, mode="w"
        ) as tmp:
            tmp.write(signature)
        Path(tmp.name).replace(stamp)
    return stamp.read_text()


def inspect(path, frames, size, joins, timeline, clips):
    streams = probe(path)["streams"]
    v = next(t for t in streams if t["codec_type"] == "video")
    a = next(t for t in streams if t["codec_type"] == "audio")
    errors = []
    warnings = []
    if [v["width"], v["height"]] != size or int(v["nb_frames"]) != frames:
        errors.append("wrong size or frame count")
    if abs(float(a["duration"]) - frames / FPS) > 0.05:
        errors.append("audio drift >50ms")
    gray = thumbnails(path)
    require(len(gray) == frames, "decoded frame count mismatch")
    for item, clip in zip(timeline, clips, strict=True):
        start = round(item["at"] * FPS)
        end = start + round(item["duration"] * FPS)
        actual = hashlib.sha256(gray[start:end]).hexdigest()
        if actual != scene_signatures(clip):
            errors.append(
                f"{item['id']} at frame {start}: assembled frames differ from rendered scene"
            )
        if longest(gray[start:end].mean(axis=1) < 5) >= 6:
            errors.append(f"{item['id']} at frame {start}: black for >=200ms")
    delta = np.abs(np.diff(gray.astype(np.int16), axis=0)).mean(axis=1)
    black = gray.mean(axis=1) < 5
    if longest(black) >= 6 and not any("black for" in e for e in errors):
        errors.append("black for >=200ms across a join")
    if longest(delta < 0.12) >= 45:
        warnings.append("possible freeze >=1.5s")
    for i in np.where((delta[:-1] > 40) & (delta[1:] > 40))[0][:8]:
        warnings.append(f"possible flash at {(i + 1) / FPS:.3f}s")
    samples = audio(path)
    level = db(samples)
    if level < -43:
        errors.append("program silent or too quiet")
    if np.mean(np.abs(samples) > 0.999) > 0.0001:
        errors.append("repeated clipping")
    if longest(np.abs(samples) < 0.001) > 32000:
        warnings.append("quiet interval >2s")
    for join in joins:
        frame = join["frame"]
        n = round(frame * 16000 / FPS)
        l, r = db(samples[max(0, n - 4800) : n]), db(samples[n : n + 4800])
        join.update(
            left_db=l, right_db=r, visual_delta=round(float(delta[frame - 1]), 2)
        )
        if min(l, r) < -55:
            join["quiet_edge"] = True
        elif abs(l - r) > 12:
            warnings.append(f"{join['pair']} level step {l} → {r} dBFS")
        if black[frame - 1] or black[frame]:
            warnings.append(f"{join['pair']} black edge")
        if delta[frame - 1] < 0.15:
            warnings.append(f"{join['pair']} visually repeated edge")
    meter = subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-hide_banner",
            "-i",
            str(path),
            "-vn",
            "-af",
            "loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json",
            "-f",
            "null",
            "-",
        ],
        stderr=subprocess.PIPE,
        text=True,
        check=True,
    ).stderr
    stats = json.loads(meter[meter.rindex("{") : meter.rindex("}") + 1])
    loudness, peak = stats["input_i"], stats["input_tp"]
    if float(peak) > -0.5:
        warnings.append(f"true peak {peak} dBTP")
    if not -24 <= float(loudness) <= -12:
        warnings.append(f"program loudness {loudness} LUFS")
    return dict(
        lufs=loudness,
        true_peak=peak,
        errors=errors,
        warnings=warnings,
        rms_db=level,
        joins=joins,
        frames=frames,
    )


def cached(path, produce):
    stamp = path.with_suffix(".sha256")
    if path.exists() and stamp.exists() and stamp.read_text() == fingerprint(path):
        return False
    with tempfile.TemporaryDirectory(dir=path.parent) as folder:
        tmp = Path(folder)
        video = tmp / path.name
        produce(video, tmp)
        check = tmp / "sha"
        check.write_text(fingerprint(video))
        video.replace(path)
        check.replace(stamp)
    return True


def assemble(clips, dest, tmp, bed):
    listing = tmp / "clips.txt"
    listing.write_text(
        "".join("file '" + str(f).replace("'", "'\\''") + "'\n" for f in clips)
    )
    args = ["-f", "concat", "-safe", 0, "-i", listing]
    if bed:
        args += [
            "-stream_loop",
            -1,
            "-i",
            bed["path"],
            "-filter_complex",
            f"[1:a]volume={float(bed['gain'])}dB[bed];[0:a][bed]amix=duration=first:normalize=0,alimiter=limit=0.94:latency=1[m]",
            "-map",
            "0:v",
            "-map",
            "[m]",
        ]
    ff(
        *args,
        "-c:v",
        "copy",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-movflags",
        "+faststart",
        dest,
    )


def build(p, output=OUT):
    validate(p)
    output.mkdir(parents=True, exist_ok=True)
    cache = (
        Path(
            run("git", "rev-parse", "--path-format=absolute", "--git-common-dir")
            .decode()
            .strip()
        )
        / "cutlet"
    )
    cache.mkdir(exist_ok=True)
    font = run("fc-match", "-f", "%{file}", p.get("font", "Noto Sans:bold")).decode()
    base = [
        fingerprint(p["source"]),
        p["size"],
        fingerprint(__file__),
        fingerprint(font),
        run("ffmpeg", "-version").decode(),
    ]
    bed = p.get("bed")
    if bed:
        require(-60 <= bed["gain"] <= 0, "bed gain must be -60 to 0 dB")
    mix = [bed, fingerprint(bed["path"])] if bed else None
    report = {"scenes": {}, "versions": {}, "edit": digest(p)}
    failed = []
    for name, order in p["versions"].items():
        timeline = []
        clips = []
        joins = []
        total = 0
        for k in order:
            s = p["scenes"][k]
            if not s["keep"]:
                continue
            sub = cues(p, s) if p.get("captions", True) else []
            art = fingerprint(s["art"]) if s.get("art") else None
            assets = [
                [s[a], fingerprint(s[a]["path"])] for a in ("broll", "sfx") if s.get(a)
            ]
            key = digest(
                [
                    base,
                    assets,
                    {a: s[a] for a in ["start", "end", "title", "gain", "zoom"]},
                    art,
                    sub,
                ]
            )
            clip = cache / (key + ".mov")
            if k not in report["scenes"]:
                made = cached(
                    clip, lambda dest, tmp: render(p, s, sub, font, dest, tmp)
                )
                if made:
                    clip.with_suffix(".frames").unlink(missing_ok=True)
                print("render" if made else "reuse", k, flush=True)
                report["scenes"][k] = dict(
                    key=key, clip=str(clip), intent=s["intent"], captions=sub
                )
            if timeline:
                joins.append(dict(pair=timeline[-1]["id"] + " → " + k, frame=total))
            length = round((s["end"] - s["start"]) * FPS)
            timeline.append(dict(id=k, at=total / FPS, duration=length / FPS))
            total += length
            clips.append(clip)
        key = digest([[c.name for c in clips], mix])
        master = cache / (key + ".mp4")
        cached(master, lambda dest, tmp: assemble(clips, dest, tmp, bed))
        local = output / (name + ".mp4")
        shutil.copyfile(master, local)
        metrics = inspect(local, total, p["size"], joins, timeline, clips)
        for i, j in enumerate(joins):
            cut = j["frame"] / FPS
            start = max(0, cut - min(1.25, timeline[i]["duration"]))
            length = cut - start + min(1.25, timeline[i + 1]["duration"])
            pair = digest([clips[i].name, clips[i + 1].name, mix, cut if mix else None])
            window = cache / ("join-" + pair + ".mp4")
            cached(
                window,
                lambda dest, tmp: ff(
                    "-ss",
                    start,
                    "-i",
                    local,
                    "-t",
                    length,
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-c:a",
                    "aac",
                    dest,
                ),
            )
            j.update(clip=str(window), at=cut, offset=cut - start)
        report["versions"][name] = dict(
            **metrics,
            timeline=timeline,
            file=str(local.resolve()),
            master=str(master),
            sha256=fingerprint(local),
        )
        failed.extend(metrics["errors"])
        for msg in metrics["errors"] + metrics["warnings"]:
            print(name, msg)
    # The reviewer may be in a read-only worktree with no local out/ directory.
    if output == OUT and not failed:
        with tempfile.NamedTemporaryFile(dir=cache, delete=False, mode="w") as tmp:
            json.dump(report, tmp, indent=2)
        Path(tmp.name).replace(cache / (fingerprint(EDIT) + ".review.json"))
    save(output / "report.json", report)
    print((output / "report.json").resolve())
    data = json.dumps(report, ensure_ascii=False).replace("<", "\\u003c")
    (output / "review.html").write_text(
        Path("review.html").read_text().replace("/*DATA*/", data)
    )
    require(not failed, "QC failed: " + ", ".join(failed))
    return report


def release(p, code):
    report = build(p)
    token = digest(
        [report["edit"], [v["sha256"] for v in report["versions"].values()]]
    )[:16]
    require(
        code == token,
        f"Review the masters and report first. To approve these exact bytes use: uv run cut.py release {token}",
    )
    folder = OUT / "approved" / token
    folder.mkdir(parents=True, exist_ok=True)
    for name, v in report["versions"].items():
        target = folder / (name + ".mp4")
        shutil.copyfile(v["file"], target)
        require(fingerprint(target) == v["sha256"], "master changed during approval")
    save(folder / "report.json", report)
    save(folder / "edit.json", p)
    print(folder.resolve())


def player(p):
    duration = validate(p)
    OUT.mkdir(exist_ok=True)
    proxy = OUT / "source.mp4"
    stamp = OUT / "source.sha256"
    require(
        proxy.resolve() != Path(p["source"]).resolve(),
        "choose an input outside the proxy path",
    )
    source = fingerprint(p["source"])
    if not stamp.exists() or stamp.read_text() != source or not proxy.exists():
        ff(
            "-i",
            p["source"],
            "-vf",
            "scale='min(iw,960)':-2",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-g",
            15,
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            proxy,
        )
        stamp.write_text(source)
    samples = audio(proxy)
    step = max(1, len(samples) // round(duration * 50))
    peaks = np.max(
        np.abs(samples[: len(samples) // step * step].reshape(-1, step)), axis=1
    )
    data = json.dumps(
        [p, duration, peaks.round(3).tolist()], ensure_ascii=False
    ).replace("<", "\\u003c")
    page = Path("player.html").read_text().replace("/*DATA*/", data)
    (OUT / "index.html").write_text(page)
    print((OUT / "index.html").resolve())


def main():
    parser = argparse.ArgumentParser()
    cmds = parser.add_subparsers(dest="cmd", required=True)
    start = cmds.add_parser("init")
    start.add_argument("source")
    start.add_argument("--words")
    start.add_argument("--vertical", action="store_true")
    for name in ("plan", "build", "player", "evidence"):
        cmds.add_parser(name)
    cmds.add_parser("focus").add_argument("scene")
    cmds.add_parser("notes").add_argument("file")
    cmds.add_parser("release").add_argument("approval", nargs="?")
    args = parser.parse_args()
    if args.cmd == "init":
        return init(args.source, args.words, args.vertical)
    p = json.loads(EDIT.read_text())
    if args.cmd == "notes":
        report = json.loads((OUT / "report.json").read_text())
        incoming = json.loads(Path(args.file).read_text())
        for note in incoming:
            v = report["versions"][note["version"]]
            require(
                note["sha256"] == v["sha256"]
                and note["id"] in p["versions"][note["version"]],
                "notes belong to a different cut",
            )
            require(
                any(
                    row["id"] == note["id"]
                    and row["at"] <= note["at"] <= row["at"] + row["duration"]
                    for row in v["timeline"]
                ),
                "invalid timestamp",
            )
            if note not in p["notes"]:
                p["notes"].append(note)
        original = json.loads(EDIT.read_text())
    # Resolve ignored media in a lane worktree against the main checkout.
    root = Path(
        run("git", "rev-parse", "--path-format=absolute", "--git-common-dir")
        .decode()
        .strip()
    ).parent
    for obj, field in [(p, "source"), (p.get("bed", {}), "path")] + [
        (s, "art") for s in p["scenes"].values()
    ]:
        if obj.get(field) and not Path(obj[field]).is_absolute():
            obj[field] = str(root / obj[field])
    for scene in p["scenes"].values():
        for key in ("broll", "sfx"):
            if scene.get(key):
                scene[key]["path"] = str(root / scene[key]["path"])
    if args.cmd == "notes":
        check = dict(p, notes=original["notes"])
        require(
            digest(check) == report["edit"],
            "edit changed since screening. Rebuild before importing.",
        )
        original["notes"] = p["notes"]
        save(EDIT, original)
        return
    if args.cmd == "evidence":
        cache = root / ".git" / "cutlet"
        report = json.loads((cache / (fingerprint(EDIT) + ".review.json")).read_text())
        require(report["edit"] == digest(p), "candidate changed since render")
        for v in report["versions"].values():
            require(
                fingerprint(v["master"]) == v["sha256"], "master changed since render"
            )
            v["file"] = v["master"]
        print(json.dumps(report, indent=2))
        return
    if args.cmd == "plan":
        validate(p)
        for k, s in p["scenes"].items():
            print(k, s["start"], s["end"], "keep" if s["keep"] else "skip", s["intent"])
    if args.cmd == "focus":
        validate(p)
        versions = {}
        for name, order in p["versions"].items():
            active = [k for k in order if p["scenes"][k]["keep"]]
            if args.scene in active:
                i = active.index(args.scene)
                versions[name] = active[max(0, i - 1) : i + 2]
        require(versions, "no active scene with that ID")
        if p.pop("bed", None):
            print(
                "Focus auditions dialogue and cues only. Check bed timing in the master."
            )
        build(dict(p, versions=versions), OUT / "focus" / args.scene)
    if args.cmd == "build":
        build(p)
    if args.cmd == "player":
        player(p)
    if args.cmd == "release":
        release(p, args.approval)


if __name__ == "__main__":
    try:
        main()
    except (
        ValueError,
        KeyError,
        TypeError,
        OSError,
        subprocess.CalledProcessError,
    ) as err:
        sys.exit(f"cutlet: {err}")
