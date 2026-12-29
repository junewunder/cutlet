"""Use the rough cut and screening pages as files in a real browser. Run with cutlet run-check browser."""

import copy
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def embedded(page):
    return json.loads(page.locator("#data").text_content())


def exported(page):
    with page.expect_download() as download:
        page.locator("#save").click()
    return json.loads(Path(download.value.path()).read_text())


def same(now, before, why):
    """Compare what a page can change, naming the part that differs."""
    for part in ["scenes", "versions", "notes"]:
        if isinstance(before[part], dict):
            wrong = [k for k in {**before[part], **now[part]} if now[part].get(k) != before[part].get(k)]
        else:
            wrong = now[part] if now[part] != before[part] else []
        assert not wrong, f"{why}, and {part} came out wrong: {wrong}"


def rough_cut(page):
    want = copy.deepcopy(embedded(page)[0])
    want.setdefault("notes", [])
    start = copy.deepcopy(want)
    same(exported(page), want, "Nothing was edited")
    rows = page.locator("#rows .row")
    first = page.locator("#version").input_value()
    order = want["versions"][first]
    assert rows.count() == len(order)

    page.locator("#form input").nth(0).fill("0.5")
    page.locator("#form input").nth(0).press("Tab")
    want["scenes"][order[0]]["start"] = 0.5
    same(exported(page), want, "Only the first scene's In was typed")
    kept = [k for k in order if want["scenes"][k]["keep"]]
    seconds = sum(want["scenes"][k]["end"] - want["scenes"][k]["start"] for k in kept)
    assert page.locator("#stats").inner_text() == f"{len(kept)} kept / {seconds:.2f}s"

    # Drag the first scene's right edge from its end to 2 s. The demo lasts 16 s.
    wave = page.locator("#wave")
    wave.scroll_into_view_if_needed()
    box = wave.bounding_box()
    across = lambda t: box["x"] + t * box["width"] / 16
    page.mouse.move(across(want["scenes"][order[0]]["end"]), box["y"] + 60)
    page.mouse.down()
    page.mouse.move(across(2), box["y"] + 60, steps=8)
    page.mouse.up()
    now = exported(page)
    end = now["scenes"][order[0]]["end"]
    assert abs(end - 2) < 0.03, f"The right edge was dragged to 2 s and landed at {end}"
    want["scenes"][order[0]]["end"] = end
    same(now, want, "Only the first scene's end was dragged")

    rows.nth(2).get_by_role("button", name="Cut", exact=True).click()
    want["scenes"][order[2]]["keep"] = False
    same(exported(page), want, "Only the third scene was cut")

    rows.nth(0).get_by_role("button").first.click()
    page.locator("#note").fill("Slower")
    page.locator("#noteform button").click()
    now = exported(page)
    assert len(now["notes"]) == 1 and now["notes"][0]["text"] == "Slower"
    assert (now["notes"][0]["version"], now["notes"][0]["id"]) == (first, order[0])
    want["notes"] = now["notes"]
    same(now, want, "Only a note was added")

    for _ in range(4):
        page.locator("#undo").click()
    same(exported(page), start, "All four edits were undone")


def screening(page):
    report = embedded(page)
    select = page.locator("#version")
    for name, version in report["versions"].items():
        select.select_option(name)
        labels = page.locator("aside button").all_inner_texts()
        assert len(labels) == len(version["timeline"]) + len(version["joins"]), labels
        for beat in version["timeline"]:
            assert any(f"{beat['at']:.2f}s" in l and beat["id"] in l for l in labels), (beat, labels)
        assert page.locator("video").get_attribute("src").split("?")[0] == f"{name}.mp4"
        told = page.locator("#qc").inner_text()
        assert f"{version['frames']} frames" in told and version["lufs"] in told, told
        body = next(b["at"] for b in version["timeline"] if b["id"] == "body")
        requests = page.locator("#requests div > *").all_inner_texts()
        assert len(requests) == 2 and "Zoom in here" in requests[0] and "Add music" in requests[1], requests
        assert f"Heard at {body + 1:.2f}s" in requests[0] and "Not in this version" in requests[1], requests
    page.locator("#requests button").click()
    page.wait_for_function("t => { const v = document.querySelector('video');"
                           " return !v.paused && v.currentTime > t && v.currentTime < t + 1 }", arg=body + 1)
    beat = version["timeline"][1]
    page.locator("aside button", has_text=f"/   {beat['id']}   ").click()
    page.wait_for_function("t => { const v = document.querySelector('video');"
                           " return !v.paused && v.currentTime > t && v.currentTime < t + 1 }", arg=beat["at"])
    page.locator("video").evaluate("(v, t) => { v.pause(); v.currentTime = t; }", beat["at"] + 0.5)
    page.locator("form input").fill("Hold this longer")
    page.locator("form button").click()
    note, = exported(page)
    want = dict(version=name, sha256=version["sha256"], id=beat["id"], text="Hold this longer")
    assert {k: note[k] for k in want} == want, note
    assert abs(note["at"] - beat["at"] - 0.5) < 0.05 and abs(note["sceneTime"] - 0.5) < 0.05, note
    return [note]


def main(cutlet, chromium):
    with tempfile.TemporaryDirectory(dir=Path.home() / ".cache") as made, sync_playwright() as pw:
        made = Path(made)
        subprocess.run(["git", "init", "-q"], cwd=made, check=True)
        edit = json.loads((ROOT / "examples/demo.json").read_text())
        ask = lambda start, text, status="pending": dict(
            take="original", start=start, end=start + 0.5, text=text, status=status, resolution="")
        # Scene body plays 8 to 10.16 s in both versions. Second 3 is cut from both.
        edit["directions"] = {"x-1": ask(9, "Zoom in here"), "x-2": ask(3, "Add music"), "x-3": ask(9.5, "Cut it", "done")}
        (made / "edit.json").write_text(json.dumps(edit))
        for command in ["demo", "player", "review"]:
            subprocess.run([cutlet, command], cwd=made, check=True, stdout=subprocess.DEVNULL)
        chrome = pw.chromium.launch(executable_path=shutil.which(chromium))
        faults = []
        for name, use in [("index.html", rough_cut), ("review.html", screening)]:
            page = chrome.new_page()
            page.on("pageerror", lambda e: faults.append(f"{name}: {e}"))
            page.goto((made / "out" / name).as_uri())
            notes = use(page)
        chrome.close()
        assert not faults, faults
        before = json.loads((made / "edit.json").read_text())
        (made / "notes.json").write_text(json.dumps(notes))
        subprocess.run([cutlet, "notes", "notes.json"], cwd=made, check=True)
        after = json.loads((made / "edit.json").read_text())
        assert after.pop("notes") == before.pop("notes") + notes and after == before
    print("Both pages changed what they were asked to and nothing else.")


if __name__ == "__main__":
    main(*sys.argv[1:])
