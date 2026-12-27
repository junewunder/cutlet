"""Integration tests run in an isolated repository with real FFmpeg encodes."""

import hashlib
import json
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent


class Workflow(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.dir = Path(cls.tmp.name)
        for file in ["cut.py", "review.html", "player.html"]:
            shutil.copy(ROOT / file, cls.dir / file)
        (cls.dir / "media").symlink_to(ROOT / "media")
        subprocess.run(["git", "init", "-q"], cwd=cls.dir, check=True)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def setUp(self):
        self.edit = self.dir / "edit.json"
        self.p = json.loads((ROOT / "examples/demo.json").read_text())
        self.write()

    def write(self):
        self.edit.write_text(json.dumps(self.p))

    def cli(self, *args, fail=False):
        r = subprocess.run(
            ["uv", "run", "cut.py", *args], cwd=self.dir, text=True, capture_output=True
        )
        self.assertEqual(r.returncode != 0, fail, r.stderr + r.stdout)
        return r.stderr + r.stdout

    def report(self):
        return json.loads((self.dir / "out/report.json").read_text())

    def test_incremental(self):
        self.cli("build")
        old = self.report()
        self.p["scenes"]["a"]["title"] = "CHANGE"
        self.write()
        log = self.cli("build")
        self.assertEqual(
            [l for l in log.splitlines() if l.startswith("render ")], ["render a"]
        )
        new = self.report()
        self.assertEqual(
            old["versions"]["direct"]["sha256"], new["versions"]["direct"]["sha256"]
        )
        a, b = [r["versions"]["question"]["joins"] for r in (old, new)]
        self.assertNotEqual(a[0]["clip"], b[0]["clip"])
        self.assertEqual(a[1]["clip"], b[1]["clip"])
        Path(new["scenes"]["body"]["clip"]).write_bytes(b"corrupt")
        self.assertIn("render body", self.cli("build"))

    def test_wrong_order_same_length(self):
        self.p["versions"] = {"wrong": ["a", "body", "end"]}
        self.write()
        self.cli("build")
        old = self.report()["versions"]["wrong"]["sha256"]
        self.p["versions"]["wrong"].reverse()
        self.write()
        self.cli("build")
        new = self.report()["versions"]["wrong"]["sha256"]
        cache = self.dir / ".git/cutlet"
        targets = {
            hashlib.sha256(f.read_bytes()).hexdigest(): f for f in cache.glob("*.mp4")
        }
        # Simulate a muxer assembling the right duration from the wrong clips.
        shutil.copyfile(targets[old], targets[new])
        targets[new].with_suffix(".sha256").write_text(old)
        self.assertIn("assembled frames differ", self.cli("build", fail=True))

    def test_release(self):
        msg = self.cli("release", fail=True)
        token = re.search("release ([0-9a-f]{16})", msg)[1]
        self.cli("release", token)
        self.p["scenes"]["b"]["gain"] = -5
        self.write()
        self.assertIn("Review the masters", self.cli("release", token, fail=True))

    def test_bad_edit(self):
        self.p["scenes"]["a"]["end"] = 1.3
        self.write()
        self.assertIn("cuts through", self.cli("build", fail=True))
        self.p["scenes"]["a"]["end"] = 300
        self.write()
        self.assertIn("invalid range", self.cli("plan", fail=True))

    def test_rough(self):
        self.edit.unlink()
        self.cli("init", "media/demo.mp4", "--vertical")
        rough = json.loads(self.edit.read_text())
        self.assertTrue(any(not s["keep"] for s in rough["scenes"].values()))
        self.assertTrue(any(s["keep"] for s in rough["scenes"].values()))
        self.assertEqual(rough["size"], [1080, 1920])
        rough["size"] = [360, 640]
        self.p = rough
        self.write()
        self.cli("build")

    def test_notes(self):
        self.cli("build")
        sha = self.report()["versions"]["question"]["sha256"]
        notes = self.dir / "notes.json"
        notes.write_text(
            json.dumps(
                [
                    dict(
                        version="question",
                        sha256=sha,
                        id="a",
                        at=0.25,
                        sceneTime=0.25,
                        text="Trim",
                    )
                ]
            )
        )
        self.cli("notes", "notes.json")
        self.assertEqual(json.loads(self.edit.read_text())["notes"][0]["text"], "Trim")
        self.assertIn("edit changed", self.cli("notes", "notes.json", fail=True))

    def test_mix(self):
        self.p["scenes"]["a"].update(
            broll=dict(path="media/demo.mp4", start=5),
            sfx=dict(path="media/1.wav", at=0.2, gain=-25),
        )
        self.p["bed"] = dict(path="media/2.wav", gain=-35)
        self.write()
        self.cli("build")

    def test_black_and_silence(self):
        subprocess.run(
            [
                "ffmpeg",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=640x360:r=30",
                "-f",
                "lavfi",
                "-i",
                "anullsrc",
                "-t",
                "3",
                "bad.mp4",
            ],
            cwd=self.dir,
            check=True,
        )
        self.p.update(
            source="bad.mp4",
            words=[],
            scenes={"a": dict(self.p["scenes"]["a"], title="")},
            versions={"bad": ["a"]},
        )
        self.write()
        msg = self.cli("build", fail=True)
        self.assertIn("black for", msg)
        self.assertIn("silent", msg)


if __name__ == "__main__":
    unittest.main()
