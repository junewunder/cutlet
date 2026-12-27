# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["numpy>=2", "onnxruntime>=1.20"]
# ///
"""Stream RGB24 to straight-alpha RGBA, retaining temporal state between frames."""
import sys

import numpy as np
import onnxruntime as ort

model, width, height = sys.argv[1:]
w, h = int(width), int(height)
options = ort.SessionOptions()
options.intra_op_num_threads = 4
session = ort.InferenceSession(model, options, providers=["CPUExecutionProvider"])
state = [np.zeros((1, 1, 1, 1), np.float32) for _ in range(4)]
ratio = np.array([min(1.0, 512 / max(w, h))], dtype=np.float32)
while data := sys.stdin.buffer.read(w * h * 3):
    frame = np.frombuffer(data, np.uint8).reshape(h, w, 3)
    rgb = frame.transpose(2, 0, 1)[None].astype(np.float32) / 255
    inputs = {f"r{i}i": tensor for i, tensor in enumerate(state, 1)}
    fgr, alpha, *state = session.run(None, dict(inputs, src=rgb, downsample_ratio=ratio))
    rgba = np.concatenate((fgr[0], alpha[0])).transpose(1, 2, 0)
    sys.stdout.buffer.write((rgba.clip(0, 1) * 255).round().astype(np.uint8).tobytes())
