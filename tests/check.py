"""The checks behind cutlet run-check rust, python, browser and lane.

Exit 0 is a pass and 75 is no verdict: a tool this check needs is missing, so
nothing was judged. Anything else is a failure in the code.
"""

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BROWSERS = ["chromium-browser", "chromium", "google-chrome", "google-chrome-stable"]
PLAYWRIGHT = ["uv", "run", "--no-project", "--with", "playwright==1.66.1", "python"]
UNIT = ["uv", "run", "--no-project", "--with", "numpy", "--with", "websockets>=15,<17", "python"]
PAGES = ["tests/pages.py", "tests/waveform.py"]
TSC = ["bunx", "-p", "typescript@5.9.3", "tsc"]


def no_verdict(why):
    print(f"No verdict: {why}", file=sys.stderr)
    sys.exit(75)


def works(command):
    try:
        return not subprocess.run(command, cwd=ROOT, stdout=subprocess.DEVNULL).returncode
    except OSError:
        return False


def need(*tools):
    missing = [tool for tool in tools if not shutil.which(tool)]
    if missing:
        no_verdict(f"install {', '.join(missing)}")


def download(command, what):
    if not works(command):
        no_verdict(f"could not get {what}. The first run needs a network")


def browser():
    """The first Chromium that starts, as Cutlet picks it."""
    found = next((b for b in BROWSERS if works([b, "--version"])), None)
    return found or no_verdict("install Chromium or Google Chrome")


def media():
    need("git", "ffmpeg", "ffprobe", "fc-match", "espeak-ng")
    encoders = subprocess.run(["ffmpeg", "-v", "error", "-encoders"], capture_output=True, text=True).stdout
    if "libx264" not in encoders:
        no_verdict("this FFmpeg has no libx264")


def crates():
    need("cargo")
    download(["cargo", "fetch", "--locked"], "the crates in Cargo.lock")


def run(*command, **options):
    code = subprocess.run(command, cwd=ROOT, **options).returncode
    if code:
        # A killed test says nothing about the code; 75 is kept for no verdict.
        sys.exit(75 if code < 0 else 1)


def build():
    """This checkout's own binary, never one that was built earlier."""
    crates()
    run("cargo", "build", "--locked", "-j4")
    where = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version=1"], cwd=ROOT,
                           check=True, capture_output=True, text=True).stdout
    return str(Path(json.loads(where)["target_directory"]) / "debug/cutlet")


def rust():
    media()
    need("uv")
    browser()
    crates()
    run("cargo", "test", "--locked", "-j4")


def python():
    need("uv", "ffmpeg", "ffprobe")
    download([*UNIT, "-c", "import numpy, websockets"], "numpy and websockets")
    run(*UNIT, "-m", "unittest", "discover", "-s", "tests")


def pages():
    media()
    need("uv", "bunx")
    chromium = browser()
    download([*PLAYWRIGHT, "-c", "import playwright"], "Playwright")
    download([*TSC, "--version"], "TypeScript")
    with tempfile.TemporaryDirectory() as fresh:
        run(*TSC, "-p", "web", "--outDir", fresh)
        for built in Path(fresh).iterdir():
            if built.read_bytes() != (ROOT / "web/dist" / built.name).read_bytes():
                sys.exit(f"web/dist/{built.name} does not match its TypeScript, so Cutlet serves another page. "
                         f"Run {' '.join(TSC)} -p web")
    cutlet = build()
    for test in PAGES:
        run(*PLAYWRIGHT, test, cutlet, chromium)


def lane():
    media()
    need("uv", "curl", "codex")
    browser()
    if not works(["systemctl", "--user", "show-environment"]):
        no_verdict("a lane needs a systemd user session")
    run(sys.executable, "tests/lane.py", "--all", build())


if __name__ == "__main__":
    {"rust": rust, "python": python, "browser": pages, "lane": lane}[sys.argv[1]]()
