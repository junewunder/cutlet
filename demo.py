# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=11"]
# ///
"""Generate a small narrated motion-graphics test source. No network or music."""

import math
import subprocess as sp
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

folder = Path("media")
folder.mkdir(exist_ok=True)
lines = [
    "How much can you change with a single cut?",
    "Try a different opening.",
    "Keep the rest of your story.",
    "Listen closely at the join.",
]
clips = []
font = ImageFont.truetype(
    sp.check_output(["fc-match", "-f", "%{file}", "Noto Sans:bold"]).decode(), 13
)


def frame(i, n):
    bg = ["#172329", "#29203a", "#172329", "#172329"][i]
    accent = ["#bcf58b", "#ffab83", "#63dad6", "#bcf58b"][i]
    im = Image.new("RGB", (640, 360), bg)
    d = ImageDraw.Draw(im)
    for x in range(0, 640, 20):
        for y in range(0, 360, 20):
            d.point((x, y), "#547079")
    d.text((40, 26), "CUTLET    /    0" + str(i + 1), font=font, fill="#d5e6e7")
    d.text(
        (602, 26), f"{n // 30:02} : {n % 30:02}", font=font, fill=accent, anchor="ra"
    )
    if i == 3:
        for x in range(84, 560, 5):
            y = (8 + 50 * abs(math.sin(x * 0.024 + n * 0.04))) * (
                0.62 + 0.38 * math.sin(x * 0.34 - n * 0.12)
            )
            d.rounded_rectangle(
                (x, 178 - y, x + 2, 178 + y), 1, fill=accent if x < 320 else "#63dad6"
            )
    else:
        gap = round(32 * math.exp(-n / 14))
        for j in range(3):
            x = 94 + 154 * j + (j - 1) * gap
            y = 122 + round(6 * math.sin(n * 0.075 + j))
            col = accent if (j == 0 if i < 2 else j > 0) else "#334750"
            d.rounded_rectangle((x, y, x + 144, y + 110), 12, fill=col)
            ink = bg if col == accent else "#d9eaec"
            if j == 0:
                r = 20 + 5 * math.sin(n * 0.08)
                d.ellipse(
                    (x + 72 - r, y + 53 - r, x + 72 + r, y + 53 + r),
                    outline=ink,
                    width=5,
                )
                d.ellipse((x + 67, y + 48, x + 77, y + 58), fill=ink)
            elif j == 1:
                for m in range(3):
                    a = x + 43 + 21 * m
                    h = 16 + 14 * math.sin(n * 0.12 + m)
                    d.rounded_rectangle(
                        (a, y + 54 - h, a + 10, y + 54 + h), 4, fill=ink
                    )
            else:
                for m in range(3):
                    a = x + 38 + 20 * m
                    d.line((a, y + 36, a + 16, y + 55, a, y + 74), fill=ink, width=5)
    d.line((76, 265, 564, 265), fill="#51646c", width=2)
    d.line((76, 265, 76 + n * 4, 265), fill=accent, width=3)
    return im.tobytes()


for i, line in enumerate(lines):
    wav = folder / f"{i}.wav"
    sp.run(["espeak-ng", "-s", "155", "-w", wav, line], check=True)
    vid = folder / f"{i}.mp4"
    with sp.Popen(
        [
            "ffmpeg",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-video_size",
            "640x360",
            "-framerate",
            "30",
            "-i",
            "-",
            "-i",
            wav,
            "-af",
            "adelay=250:all=1,apad",
            "-t",
            "4",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            vid,
        ],
        stdin=sp.PIPE,
    ) as proc:
        for n in range(120):
            proc.stdin.write(frame(i, n))
    if proc.returncode:
        raise SystemExit("demo encode failed")
    clips.append(f"file '{vid.name}'\n")
(folder / "demo.txt").write_text("".join(clips))
sp.run(
    [
        "ffmpeg",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "concat",
        "-i",
        folder / "demo.txt",
        "-c",
        "copy",
        folder / "demo.mp4",
    ],
    check=True,
)
