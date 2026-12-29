"""Drag the waveform in cutlet serve and save. Run with cutlet run-check browser."""

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def check(page):
    wave = page.locator("#wave")
    wave.scroll_into_view_if_needed()
    box = wave.bounding_box()
    y = box["y"] + box["height"] / 2

    def drag(start, end):
        # The generated recording is 16 seconds long.
        page.mouse.move(box["x"] + start * box["width"] / 16, y)
        page.mouse.down()
        page.mouse.move(box["x"] + end * box["width"] / 16, y, steps=12)
        page.mouse.up()

    def bounds():
        return [float(i.input_value()) for i in page.locator("#form input").all()[:2]]

    def moved(expected):
        start, end = bounds()
        assert abs(start - expected) < 0.025, (start, end)
        assert abs(end - start - length) < 1e-9, (start, end)

    def draft():
        with page.expect_download() as download:
            page.locator("#save").click()
        return json.loads(Path(download.value.path()).read_text())

    def only(before, added=0, scene=None):
        """Everything but the segment being worked on is as it was. Says what is lost or changed."""
        after = draft()
        lost = [k for k, v in before["scenes"].items() if k != scene and after["scenes"].get(k) != v]
        assert not lost, f"A drag changed segments it should leave alone: {lost}"
        new = [k for k in after["scenes"] if k not in before["scenes"]]
        assert len(new) == added, f"A drag added {new}, expected {added} new"
        for name, order in before["versions"].items():
            kept = [k for k in after["versions"][name] if k not in new]
            assert kept == order, f"Version {name} went from {order} to {kept}"
        assert after["notes"] == before["notes"]

    original = bounds()
    start = draft()
    length = original[1] - original[0]
    drag(1, 5)
    moved(4)
    drag(5, 3)
    moved(2)
    drag(3, 16)
    moved(16 - length)
    drag(14, 0)
    moved(0)
    only(start, scene="a")
    page.locator("#undo").click()
    moved(16 - length)
    rows = page.locator("#rows .row")
    before = rows.all_inner_texts()
    earlier = draft()
    drag(6, 4)
    only(earlier, added=1)
    assert rows.count() == len(before) + 1
    assert rows.first.inner_text() == before[0]
    start, end = bounds()
    assert abs(start - 4) < 0.025 and abs(end - 6) < 0.025
    drag(6, 7)
    assert bounds()[0] == start and abs(bounds()[1] - 7) < 0.025
    page.keyboard.down("Shift")
    drag(4.5, 5.5)
    page.keyboard.up("Shift")
    assert rows.count() == len(before) + 2
    assert abs(bounds()[0] - 4.5) < 0.025 and abs(bounds()[1] - 5.5) < 0.025
    for _ in range(3):
        page.locator("#undo").click()
    assert rows.all_inner_texts() == before
    only(earlier)
    page.reload()
    drag(1, 13)
    moved(12)
    page.locator("#commit").click()
    page.get_by_text("Saved locally · Run cutlet render", exact=False).wait_for(timeout=4000)
    page.reload()
    moved(12)
    def edit():
        return json.loads(page.locator("#data").text_content())[0]

    saved = edit()
    drag(8, 10.16)
    page.locator("#commit").click()
    page.get_by_text("Saved locally · Run cutlet render", exact=False).wait_for(timeout=4000)
    page.reload()
    updated = edit()
    for key, scene in saved["scenes"].items():
        assert updated["scenes"][key] == scene
    assert updated["versions"]["direct"] == saved["versions"]["direct"]
    order = updated["versions"]["question"]
    assert order[0] == "a" and order[1] == "range_1"
    assert updated["scenes"]["range_1"]["title"] == ""
    assert order[2:] == saved["versions"]["question"][1:]


if __name__ == "__main__":
    cutlet, chromium = sys.argv[1:]
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        subprocess.run(["git", "init", "-q"], cwd=tmp, check=True)
        shutil.copy(ROOT / "examples/demo.json", Path(tmp) / "edit.json")
        subprocess.run([cutlet, "demo"], cwd=tmp, check=True)
        with subprocess.Popen([cutlet, "serve"], cwd=tmp, stdout=subprocess.PIPE, text=True) as server:
            try:
                url = server.stdout.readline().split()[-1]
                browser = pw.chromium.launch(executable_path=shutil.which(chromium))
                page = browser.new_page()
                page.goto(url)
                check(page)
                browser.close()
            finally:
                server.terminate()
    print("Each drag moved, resized or added one segment and left the rest alone.")
