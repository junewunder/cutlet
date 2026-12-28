# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["faster-whisper>=1.1", "av<17"]
# ///
import argparse
import json
import os
import unicodedata
from difflib import SequenceMatcher

PROMPT = "Um, I, I mean, uh, well, we were, we were just talking."
NUMBERS = "zero one two three four five six seven eight nine ten".split()


def tokens(rows):
    for row in rows:
        for word in row["text"].split():
            text = unicodedata.normalize("NFKC", word).casefold()
            key = "".join(c for c in text if c.isalnum())
            if key:
                yield (str(NUMBERS.index(key)) if key in NUMBERS else key), row


def compare(expected, heard):
    intended = list(tokens(expected))
    actual = list(tokens(heard))
    a = [k for k, _ in intended]
    b = [k for k, _ in actual]
    if not a:
        raise ValueError("no words to compare")
    changes = []
    for op, i, j, k, m in SequenceMatcher(None, a, b, autojunk=False).get_opcodes():
        if op == "equal":
            # Ignore timestamp jitter and coarse scene-text fallback.
            drift = [n for n in range(j-i) if intended[i+n][1]["timed"] and
                     abs(intended[i+n][1]["at"] - actual[k+n][1]["at"]) > 0.8]
            if not drift:
                continue
            j, m = i + drift[-1]+1, k + drift[-1]+1
            i, k = i + drift[0], k + drift[0]
            op = "timing"
        if op == "replace":
            left, right = "".join(a[i:j]), "".join(b[k:m])
            if left == right or (j-i == m-k == 1 and len(left) >= 6 and
                                 SequenceMatcher(None, left, right).ratio() >= .88):
                continue
        row = intended[min(i, len(a)-1)][1]
        changes.append(dict(kind={"delete": "missing", "insert": "extra",
                                  "replace": "different", "timing": "timing"}[op],
                            scene=row["id"], at=actual[k][1]["at"] if op == "insert" else row["at"],
                            expected_at=row["at"] if i < j else None,
                            heard_at=actual[k][1]["at"] if k < m else None,
                            expected_words=j-i, heard_words=m-k))
    return dict(expected=len(a), heard=len(b), differences=changes)


def main():
    from faster_whisper import BatchedInferencePipeline, WhisperModel

    parser = argparse.ArgumentParser(description="Transcribe locally with word timings")
    parser.add_argument("source")
    parser.add_argument("--model", default="small")
    parser.add_argument("--output", default="media/words.json")
    parser.add_argument("--verbatim", action="store_true")
    parser.add_argument("--expected")
    args = parser.parse_args()
    model = WhisperModel(args.model, device="cpu", compute_type="int8",
                         cpu_threads=min(12, max(4, (os.cpu_count() or 8) // 2)))
    options = dict(word_timestamps=True, vad_filter=True)
    if args.verbatim or args.expected:
        # Batching is about twice as fast but drops the odd word, so audits go in order.
        segments, _ = model.transcribe(args.source, initial_prompt=PROMPT if args.verbatim else None,
                                       **options)
    else:
        segments, _ = BatchedInferencePipeline(model).transcribe(args.source, batch_size=8, **options)
    if args.expected:
        with open(args.expected) as f:
            expected = json.load(f)
        result = compare(expected, (dict(text=w.word, at=w.start) for s in segments for w in s.words))
    else:
        result = {"segments": [
            {"words": [dict(word=w.word, start=w.start, end=w.end) for w in s.words]}
            for s in segments
        ]}
    with open(args.output, "x") as f:
        json.dump(result, f, indent=2)


if __name__ == "__main__":
    main()
