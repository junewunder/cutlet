"""Work one edit through a real lane, with a scripted stand-in for Codex and no model.

Run with cutlet run-check lane, or python3 tests/lane.py [--all] [CUTLET]. --all also
starts the jobs that load local models: isolate, words and privacy.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Harness:
    """The factory's own session server, as Codex would start it."""

    def __init__(self, args):
        config = next(a for a in args if a.startswith("mcp_servers="))
        server = tomllib.loads(config)["mcp_servers"]["wf"]
        self.process = subprocess.Popen(
            [server["command"], *server["args"]],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        self.id = 0
        self.ask("initialize", protocolVersion="2025-06-18", capabilities={},
                 clientInfo={"name": "scripted", "version": "1"})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        self.tools = {t["name"]: t for t in self.ask("tools/list")["tools"]}

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def ask(self, method, **params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        while True:
            answer = json.loads(self.process.stdout.readline())
            if answer.get("id") == self.id:
                assert "error" not in answer, answer
                return answer["result"]

    def call(self, tool, **arguments):
        answer = self.ask("tools/call", name=tool, arguments=arguments)
        text = "\n".join(c.get("text", "") for c in answer["content"])
        print(f"{tool} {arguments}\n  {text}", file=sys.stderr)
        return text, bool(answer.get("isError"))

    def job(self, name, target=None):
        text, refused = self.call("start_job", name=name, **({"target": target} if target else {}))
        assert not refused, text
        number = int(re.search(r"job (\d+)", text)[1])
        for _ in range(30):
            text, refused = self.call("job", id=number, wait_seconds=60)
            if refused or not re.search("running|waiting|starting", text):
                break
        assert "exit 0" in text, text


def shell(command, ok=True):
    """What the session's own shell does, in Codex's sandbox where it is installed."""
    codex = os.environ.get("CUTLET_REAL_CODEX") or (Path(__file__).parent / "real").read_text()
    sandbox = [codex, "sandbox", "-c", 'sandbox_mode="workspace-write"',
               "-c", "sandbox_workspace_write.exclude_slash_tmp=true", "--"] if codex else []
    done = subprocess.run([*sandbox, "sh", "-c", command], capture_output=True, text=True)
    print(f"$ {command}\n  {done.stdout}{done.stderr}", file=sys.stderr)
    assert not ok or done.returncode == 0, done.stderr
    return done


def edit(change):
    project = json.loads(Path("edit.json").read_text())
    change(project)
    Path("edit.json").write_text(json.dumps(project))


def session(args):
    """One Codex session. The folder it was launched from says which turn this is."""
    here = Path(__file__).parent
    plan = json.loads((here / "plan.json").read_text())
    with (here / "prompts").open("a") as prompts:
        prompts.write(json.dumps(args[-1]) + "\n")
    print(json.dumps({"type": "thread.started", "thread_id": f"scripted-{os.getpid()}"}), flush=True)
    # The one app a session gets is the one that can watch and listen to the cut.
    apps = [args[i + 1] for i, a in enumerate(args) if a == "-c" and args[i + 1].startswith("apps.")]
    assert "--enable apps" in " ".join(args[:-1]) and "apps._default.enabled=false" in apps \
        and [a.split(".")[1] for a in apps if a.endswith("enabled=true")] == ["connector_openai_video_tool"], args
    wf = Harness(args)
    reviewing = "pass" in wf.tools["submit"]["inputSchema"]["properties"]["outcome"]["enum"]
    turn = "review" if reviewing else plan["turns"].pop(0)
    (here / "plan.json").write_text(json.dumps(plan))
    cutlet = plan["cutlet"]
    if reviewing:
        shell(f"{cutlet} evidence")
        wf.call("submit", outcome="pass", report="scripted")
        return
    offered = json.dumps(wf.tools["start_job"])
    for job in ["focus", "animate", "isolate", "keep-media", "words", "privacy"]:
        assert job in offered, f"{job} is not offered: {offered}"
    if turn == "outside":
        shell("echo '# mine' >> SKILL.md")
    if turn == "replace":
        # A file of the recording's name in this tree is not what would land.
        shell("mkdir -p media && ffmpeg -v error -f lavfi -i color=red:s=640x360:d=20 "
              "-f lavfi -i sine=d=20 -shortest media/demo.mp4")
        edit(lambda p: p["scenes"]["a"].update(title="Replaced"))
    if turn in ("unkept", "kept"):
        shell("git show edits/main:SKILL.md > SKILL.md")
        shell("mkdir -p media pages/dot && ffmpeg -v error -y -f lavfi -i color=red:s=320x180 "
              "-frames:v 1 media/card.png")
        Path("pages/dot/index.html").write_text(
            "<body style='margin:0'><div style='width:99px;height:99px;background:lime'></div>")

        def change(p):
            p["scenes"]["a"]["art"] = "media/card.png"
            p["scenes"]["body"]["layers"] = [
                {"path": "pages/dot/index.html", "at": 0, "duration": 1, "width": 1, "x": 0.5, "y": 0.5}]
        edit(change)
    if turn == "kept":
        wf.job("keep-media", "media/card.png")
        assert shell(f"{cutlet} animate pages/dot/index.html", ok=False).returncode or not \
            (here / "real").read_text(), "the sandbox let a new animation render"
        wf.job("animate", "pages/dot/index.html")
        wf.job("focus", "a")
        if plan["all"]:
            wf.job("isolate", "person:0.5-1.5:320")
            made = json.loads(shell("ffprobe -v error -count_packets -show_entries stream=width,height,pix_fmt,"
                                    "nb_read_packets -of json media/person.mov").stdout)["streams"][0]
            assert made == {"width": 320, "height": 180, "pix_fmt": "argb", "nb_read_packets": "30"}, made
            edit(lambda p: p["scenes"]["body"]["layers"].append(
                {"path": "media/person.mov", "at": 0, "duration": 1, "width": 0.4, "x": 0.7, "y": 0.5}))
        checked, refused = wf.call("run_check", check="render", wait_seconds=300)
        assert not refused and "pass" in checked, checked
        if plan["all"]:
            wf.job("words")
            wf.job("privacy")
            heard = json.loads(Path(".cutlet/words.json").read_text())["versions"]["main"]
            assert heard["heard"] > heard["expected"] / 2, heard
            assert not [d for d in heard["differences"] if d["kind"] == "timing"], heard
            assert json.loads(Path(".cutlet/privacy.json").read_text())["versions"]["main"]["scan"]["samples"] > 0
    text, refused = wf.call("submit", outcome="done", report=f"scripted {turn}")
    assert not refused, text


def git(where, *args):
    return subprocess.run(["git", *args], cwd=where, check=True, capture_output=True, text=True).stdout


def lane(folder, cutlet, turns, everything=False):
    """A fresh project with its local edits remote, worked by one lane. Returns what it said."""
    git(folder, "init", "-q", "-b", "project")
    git(folder, "config", "user.name", "Cutlet test")
    git(folder, "config", "user.email", "test@example.org")
    git(folder, "init", "-q", "--bare", "-b", "main", str(folder / ".git/cutlet-origin.git"))
    git(folder, "remote", "add", "edits", str(folder / ".git/cutlet-origin.git"))
    for file in ["Cargo.toml", "SKILL.md", "REVIEW.md", ".gitignore"]:
        shutil.copy(ROOT / file, folder)
    subprocess.run([cutlet, "demo"], cwd=folder, check=True, stdout=subprocess.DEVNULL)
    project = json.loads((ROOT / "examples/demo.json").read_text())
    project["versions"] = {"main": ["a", "body"]}
    project["scenes"] = {k: project["scenes"][k] for k in ["a", "body"]}
    (folder / "edit.json").write_text(json.dumps(project))
    git(folder, "add", "-A")
    git(folder, "commit", "-qm", "Start")
    git(folder, "push", "-qu", "edits", "HEAD:main")
    app = folder / ".git/app"
    app.mkdir()
    shutil.copy(__file__, app / "codex")
    (app / "codex").chmod(0o755)
    text = (app / "codex").read_text()
    (app / "codex").write_text(f"#!{sys.executable}\n{text}")
    (app / "real").write_text(shutil.which("codex") or "")
    (app / "plan.json").write_text(json.dumps({"turns": turns, "cutlet": str(cutlet), "all": everything}))
    env = {k: v for k, v in os.environ.items() if not k.startswith("WF_")}
    env["PATH"] = f"{app}:{env['PATH']}"
    run = lambda *args: subprocess.run([cutlet, *args], cwd=folder, env=env, text=True,
                                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    run("tracker", "add", "--kind", "unit", "Scripted edit", "--body", "Add the card.")
    said = run("lane", "--name", f"test-{os.getpid()}", "--once").stdout
    said += run("tracker", "show", "1").stdout
    for out in sorted((folder / ".wf/jobs").glob("*.out"), key=lambda f: int(f.stem)):
        said += f"\n{out.name}: {out.read_text(errors='replace')[-1500:]}"
    prompts = [json.loads(line) for line in (app / "prompts").read_text().splitlines()]
    return said, prompts


def expect(true, why, said):
    if not true:
        sys.exit(f"{why}\n{said[-6000:]}")


def main():
    cutlet = Path(next((a for a in sys.argv[1:] if a[0] != "-"), ROOT / "target/debug/cutlet")).resolve()
    with tempfile.TemporaryDirectory(dir=Path.home() / ".cache") as made:
        # Wrong twice, then right. Each refusal has to say what to do about it.
        folder = Path(made) / "lands"
        folder.mkdir()
        said, prompts = lane(folder, cutlet, ["outside", "unkept", "kept"], "--all" in sys.argv)
        told = "\n".join(prompts[1:])
        expect("SKILL.md" in told, "a change to SKILL.md was not refused", said)
        expect("media/card.png is only in this work tree" in told and "cutlet keep-media" in told,
               "media left behind in the work tree was not refused", said)
        files = git(folder, "diff", "--name-only", "project", "edits/main").split()
        expect(sorted(files) == ["edit.json", "made.json", "pages/dot/index.html"],
               f"the wrong files landed: {files}", said)
        git(folder, "pull", "-q", "--ff-only", "edits", "main")
        git(folder, "worktree", "prune")
        done = subprocess.run([cutlet, "render"], cwd=folder, text=True, capture_output=True)
        expect(done.returncode == 0 and "render a" not in done.stdout,
               "the main checkout did not get the scenes the lane checked", done.stdout + done.stderr)

        folder = Path(made) / "refused"
        folder.mkdir()
        said, prompts = lane(folder, cutlet, ["replace"] * 3)
        expect("media/demo.mp4 would replace a different file" in "\n".join(prompts[1:]),
               "a replaced recording was not refused", said)
        expect(not git(folder, "diff", "--name-only", "project", "edits/main"),
               "an edit with a replaced recording landed", said)
    print("One edit was refused twice, corrected and landed with its media. Another never landed.")


if __name__ == "__main__":
    session(sys.argv[1:]) if Path(__file__).name == "codex" else main()
