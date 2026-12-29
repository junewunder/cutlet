"""The workers' own programs, with stand-ins for the models and for OBS."""
import base64
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

import numpy as np

WORKERS = Path(__file__).resolve().parents[1] / "workers"


def worker(name, *args, modules=None, **options):
    """Run one worker with small modules in place of the ones that load a model."""
    with tempfile.TemporaryDirectory() as fake:
        for module, text in (modules or {}).items():
            (Path(fake) / f"{module}.py").write_text(text)
        env = {**os.environ, **options.pop("env", {}), "PYTHONPATH": fake}
        return subprocess.run([sys.executable, WORKERS / name, *map(str, args)],
                              env=env, capture_output=True, timeout=60, **options)


class Matte(unittest.TestCase):
    MODEL = """
import numpy as np
class SessionOptions: pass
class InferenceSession:
    def __init__(self, *args, **options): pass
    def run(self, _, given):
        rgb, seen = given["src"], given["r1i"].flat[0]
        assert given["downsample_ratio"].shape == (1,)
        # Alpha counts the frames the state has passed through.
        alpha = np.full((1, 1, *rgb.shape[2:]), (seen + 1) / 5, np.float32)
        return [rgb, alpha] + [given[f"r{i}i"] + 1 for i in range(1, 5)]
"""

    def test_colour_layout_and_memory_between_frames(self):
        frames = np.random.default_rng(1).integers(0, 256, (3, 4, 6, 3), np.uint8)
        done = worker("matte.py", "model", 6, 4, modules={"onnxruntime": self.MODEL}, input=frames.tobytes())
        self.assertEqual(done.returncode, 0, done.stderr)
        rgba = np.frombuffer(done.stdout, np.uint8).reshape(3, 4, 6, 4)
        np.testing.assert_array_equal(rgba[..., :3], frames)
        self.assertEqual([int(f[0, 0, 3]) for f in rgba], [51, 102, 153])


class Transcribe(unittest.TestCase):
    MODEL = """
from types import SimpleNamespace as S
def said(how):
    return iter([S(words=[S(word=how, start=0.5, end=0.9)])]), None
class WhisperModel:
    def __init__(self, *args, **options): pass
    def transcribe(self, source, word_timestamps, vad_filter, initial_prompt=None):
        assert word_timestamps
        return said("um" if initial_prompt else "ordered")
class BatchedInferencePipeline:
    def __init__(self, model): pass
    def transcribe(self, source, word_timestamps, vad_filter, batch_size):
        return said("batched")
"""

    def test_each_way_of_listening_writes_its_words(self):
        with tempfile.TemporaryDirectory() as tmp:
            out, expected = Path(tmp) / "out.json", Path(tmp) / "expected.json"
            expected.write_text(json.dumps([dict(text="missing", at=0.5, timed=True, id="a")]))
            for flags, word in [([], "batched"), (["--verbatim"], "um")]:
                done = worker("transcribe.py", "x", "--output", out, *flags, modules={"faster_whisper": self.MODEL})
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertEqual(json.loads(out.read_text()),
                                 {"segments": [{"words": [{"word": word, "start": 0.5, "end": 0.9}]}]})
                out.unlink()
            worker("transcribe.py", "x", "--output", out, "--expected", expected, modules={"faster_whisper": self.MODEL})
            found = json.loads(out.read_text())
            self.assertEqual((found["expected"], found["heard"], len(found["differences"])), (1, 1, 1))


class Privacy(unittest.TestCase):
    CAMERA = """
import numpy as np
class VideoCapture:
    def __init__(self, path): self.at, self.frames = -1, int(path)
    def grab(self): self.at += 1; return self.at < self.frames
    def retrieve(self): return True, np.full((100, 200, 3), self.at)
"""
    READER = """
class RapidOCR:
    def __init__(self, **options): pass
    def __call__(self, image):
        # Only the last frame shows an address.
        text = "me@example.org" if image[0, 0, 0] == 19 else "hello"
        return [([[20, 10], [120, 10], [120, 30], [20, 30]], text, 1)], None
"""

    def scan(self, held, asked, out):
        return worker("privacy.py", held, asked, out,
                      modules={"cv2": self.CAMERA, "rapidocr_onnxruntime": self.READER})

    def test_last_frame_is_read_and_a_short_video_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "found.json"
            done = self.scan(20, 20, out)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(json.loads(out.read_text()), {
                "samples": 3, "findings": [{"frame": 19, "kind": "email", "box": [0.1, 0.1, 0.5, 0.2]}]})
            for held in (19, 21):
                self.assertNotEqual(self.scan(held, 20, Path(tmp) / "no.json").returncode, 0)
            self.assertFalse((Path(tmp) / "no.json").exists())


class Sync(unittest.TestCase):
    def test_a_late_screen_recording_is_lined_up_with_the_camera(self):
        with tempfile.TemporaryDirectory() as tmp:
            camera, screen, made = (Path(tmp) / f for f in ("camera.mkv", "screen.mkv", "made.mp4"))
            noise = "anoisesrc=d=7:seed=4:r=48000"
            # The screen turns white four seconds into the camera's time, and starts half a second late.
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=black:s=320x180:r=30:d=6",
                            "-f", "lavfi", "-i", "anullsrc", "-f", "lavfi", "-i", noise,
                            "-map", "0", "-map", "1", "-map", "2", "-t", "6", camera], check=True)
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                            "color=black:s=320x180:r=30:d=5.5,drawbox=c=white:t=fill:enable='gte(t,3.5)'",
                            "-f", "lavfi", "-i", noise + ",atrim=start=0.5,asetpts=PTS-STARTPTS", "-t", "5.5",
                            screen], check=True)
            done = worker("sync_screen.py", camera, screen, "--output", made)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertAlmostEqual(json.loads(done.stdout)["head"][0], 0.5, delta=0.01)
            grey = subprocess.run(["ffmpeg", "-v", "error", "-i", made, "-vf", "scale=1:1,format=gray",
                                   "-f", "rawvideo", "-"], check=True, capture_output=True).stdout
            self.assertEqual(len(grey), 180)
            self.assertAlmostEqual(next(i for i, v in enumerate(grey) if v > 128) / 30, 4, delta=0.05)


class Obs(unittest.TestCase):
    PASSWORD, SALT, CHALLENGE = "example", "salt", "challenge"

    def serve(self, profile, action):
        from websockets.sync.server import serve

        asked, recording = [], [action == "stop"]
        digest = lambda text: base64.b64encode(hashlib.sha256(text.encode()).digest()).decode()

        def obs(ws):
            ws.send(json.dumps({"op": 0, "d": {"authentication": {"salt": self.SALT, "challenge": self.CHALLENGE}}}))
            right = digest(digest(self.PASSWORD + self.SALT) + self.CHALLENGE)
            if json.loads(ws.recv())["d"]["authentication"] != right:
                return
            ws.send(json.dumps({"op": 2, "d": {}}))
            for message in ws:
                name = json.loads(message)["d"]["requestType"]
                asked.append(name)
                if name in ("StartRecord", "StopRecord"):
                    recording[0] = name == "StartRecord"
                reply = {"GetProfileList": {"currentProfileName": profile},
                         "GetSceneCollectionList": {"currentSceneCollectionName": "Cutlet"},
                         "StopRecord": {"outputPath": "/made/take.mkv"},
                         "GetRecordStatus": {"outputActive": recording[0]}}.get(name, {})
                ws.send(json.dumps({"op": 7, "d": {"requestStatus": {"result": True}, "responseData": reply}}))

        with serve(obs, "127.0.0.1", 0) as server, tempfile.TemporaryDirectory() as home:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            config = Path(home) / ".var/app/com.obsproject.Studio/config/obs-studio/plugin_config/obs-websocket"
            config.mkdir(parents=True)
            (config / "config.json").write_text(json.dumps(
                {"server_port": server.socket.getsockname()[1], "server_password": self.PASSWORD}))
            done = worker("obs.py", action, env={"HOME": home}, text=True)
            server.shutdown()
        return done, asked

    def test_records_only_in_the_cutlet_profile(self):
        for action, request in [("start", "StartRecord"), ("stop", "StopRecord")]:
            done, asked = self.serve("Cutlet", action)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn(request, asked)
            self.assertEqual("/made/take.mkv" in done.stdout, action == "stop")
            done, asked = self.serve("Streaming", action)
            self.assertNotEqual(done.returncode, 0)
            self.assertNotIn(request, asked)
        done, asked = self.serve("Streaming", "status")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse({"StartRecord", "StopRecord"} & set(asked))


if __name__ == "__main__":
    unittest.main()
