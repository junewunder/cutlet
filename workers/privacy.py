# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["rapidocr-onnxruntime==1.4.4"]
# ///
"""Only geometry and categories leave this process. Never persist OCR text."""
import json
import re
import sys
import unicodedata

RULES = {
    "email": r"[\w.+-]+\s*@\s*[\w.-]+\s*\.\s*[a-z]{2,}",
    "home": (r"[/\\]\s*(?:home|users)\s*[/\\]\s*"
             r"(?!(?:user|you|username|your[-_]?(?:user)?name)(?=[/\\\s]|$))"
             r"[\w][\w.-]*"),
    "password": r"\b(?:pass(?:word|wd|phrase)|pwd)\b\s*[:= ]+\s*\S+",
    "token": r"\b(?:api[ _-]?key|(?:access[ _-]?|auth[ _-]?)?token|secret|bearer|authorization)\b\s*[:= ]+\s*\S+|(?:sk[-_]|gh[pousr]_|github_pat_|AKIA|xox[baprs]-|eyJ)[\w.-]{8,}|(?=[A-Za-z0-9_-]*[0-9])[A-Za-z0-9_-]{28,}",
    "account": r"\b(?:user(?:name)?|account|signed in as|logged in as|login)\s*[:= ]+\s*\S+|(?:^|\s)@[\w.-]{2,}|\b[\w.-]+@[\w.-]+[:$]",
}


def classify(text):
    text = unicodedata.normalize("NFKC", text)
    return [name for name, pattern in RULES.items() if re.search(pattern, text, re.I)]


def locate(lines, w, h):
    # Some account names are unlabelled text below a profile heading.
    headings = []
    for points, text, _ in lines:
        xs, ys = zip(*points)
        if re.fullmatch(r"(?:contributors?|signed in as|username|account)\s*\d*", text.strip(), re.I):
            headings.append((min(xs), max(ys), max(ys)-min(ys)))
    for points, text, _ in lines:
        xs, ys = zip(*points)
        box = [min(xs)/w, min(ys)/h, (max(xs)-min(xs))/w, (max(ys)-min(ys))/h]
        kinds = classify(text)
        if any(0 <= min(ys)-y < 2*size and abs(min(xs)-x) < 5*size
               for x, y, size in headings) and not re.match(r"languages?\b", text, re.I):
            kinds.append("account")
        for kind in sorted(set(kinds)):
            yield dict(kind=kind, box=box)


def scan(path, frames):
    import cv2
    from rapidocr_onnxruntime import RapidOCR

    ocr = RapidOCR(intra_op_num_threads=2, inter_op_num_threads=1, max_side_len=1920)
    cap = cv2.VideoCapture(path)
    findings = []
    samples = 0
    for frame in range(frames):
        if not cap.grab():
            raise RuntimeError("short video")
        if frame % 15 and frame != frames - 1:
            continue
        ok, image = cap.retrieve()
        if not ok:
            raise RuntimeError("decode failed")
        h, w = image.shape[:2]
        lines, _ = ocr(image)
        samples += 1
        findings.extend(dict(frame=frame, **item) for item in locate(lines or [], w, h))
    if cap.grab():
        raise RuntimeError("unexpected extra frames")
    return dict(samples=samples, findings=findings)


if __name__ == "__main__":
    result = scan(sys.argv[1], int(sys.argv[2]))
    with open(sys.argv[3], "x") as output:
        json.dump(result, output)
