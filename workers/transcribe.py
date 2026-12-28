# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["faster-whisper>=1.1", "av<17"]
# ///
import argparse
import json

from faster_whisper import WhisperModel

parser = argparse.ArgumentParser(description="Transcribe locally with word timings")
parser.add_argument("source")
parser.add_argument("--model", default="small")
parser.add_argument("--output", default="media/words.json")
args = parser.parse_args()
model = WhisperModel(args.model, device="cpu", compute_type="int8")
segments, _ = model.transcribe(args.source, word_timestamps=True, vad_filter=True)
data = [
    {"words": [dict(word=w.word, start=w.start, end=w.end) for w in s.words]}
    for s in segments
]
with open(args.output, "x") as f:
    json.dump({"segments": data}, f, indent=2)
