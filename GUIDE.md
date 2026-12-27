# Cutlet

A local video editor and a Rust [wfactory](https://github.com/junewunder/wfactory) program. The [long walkthrough](https://www.youtube.com/watch?v=EYzW3slyG24) informed the six production stages. The [Short](https://www.youtube.com/shorts/0oe__zdxjPc) informed reversible cuts, stable scene IDs and interchangeable openings.

## Try the example

The example uses generated diagrams and synthetic narration. Run these in the repository root. You need Git, uv, current Rust, FFmpeg with libx264 and AAC, ffprobe and fontconfig. The demo generator also needs espeak-ng. The Rust factory uses wfactory's job runner, tested here on Linux with user systemd. uv resolves the Python dependencies from the script headers.

```sh
uv run demo.py
uv run cut.py player
uv run cut.py build
uv run cut.py focus a
cargo build --locked
target/debug/cutlet run-check render --restart
python3 test_cut.py -v
```

Open `out/index.html` in a local browser to edit the source proxy. Select a row, drag the green edges, split at the playhead, cut or restore a take, audition the next join, and export. Save the download over `edit.json` and rebuild. The player previews timing with browser seeking. Titles, zoom, captions, B-roll and mixing appear in the rendered screening. Keep the HTML beside its media.

Open `out/review.html` for the actual masters. Switch versions, jump to a scene or play across a join, then export notes. Run `uv run cut.py notes /path/to/notes.json` against the same build before changing the edit. The importer checks the master hash, timeline and edit revision. Review notes use master time and scene-relative time. Rough notes use source time. Regenerate the player after a change.

## Bring a recording

Set up the local edits remote below before importing private material. Use one checkout per project. The shipped example edit is backed up in `examples/demo.json`. Move the current edit aside before init, which refuses to overwrite it. Keep original media outside out/. Use immutable, distinct filenames for changed source assets.

```sh
mkdir -p media
mv edit.json media/previous-edit.json
uv run transcribe.py /path/to/take.mp4 --output media/take.words.json
uv run cut.py init /path/to/take.mp4 --words media/take.words.json --vertical
uv run cut.py plan
uv run cut.py player
```

Transcription runs faster-whisper locally on CPU and may download model weights once. An AssemblyAI JSON response with top-level words in milliseconds also works. Omit --words for silence-only cuts and omit --vertical for landscape. The initial edit marks pauses of at least 650 ms with handles, protects timed speech and skips earlier repeated phrases of four or more words when a later take starts with the same phrase. These are heuristics. Restore intentional repetition in the player. The transcript and local paths live in the edit file. Keep the Git repository private.

### Direct a scene

The edit stores half-open source ranges in seconds. One A-roll recording can contain many takes. Each version lists unique scene IDs in playback order. Copy a version, replace the first ID and reuse the same body. Add as many versions as needed. The included question and direct cuts demonstrate this. A shared scene changes everywhere. Duplicate it with a new ID for a version-specific change.

Every scene has start, end, keep, text, reason, intent, title, zoom and gain in dB. Text and intent guide the editor. Timed words drive burned captions. Set top-level captions to false to disable them. Set size to even dimensions and font to a fontconfig family. Output is center-cropped, 30 fps H.264 with stereo AAC. Optional scene fields can be combined as below.

```json
{
  "art": "media/transparent-overlay.png",
  "broll": {"path": "media/detail.mp4", "start": 2.4},
  "sfx": {"path": "media/tap.wav", "at": 0.32, "gain": -14}
}
```

Art fills the canvas. B-roll replaces that scene's picture and preserves the voice. Split a scene for a shorter insert. Sound cue offsets are local. Optional top-level `"bed": {"path": "media/ambience.wav", "gain": -24}` loops a supplied track under the program. Use media you have rights to. Relative paths resolve from the main Git checkout. The renderer uses hard cuts with 8 ms audio fades.

### Run a lane

The binary pins wf in Cargo.lock. Use this project's binary, since a plain installation of wf does not include these programs. The factory targets edits/main. Keep origin for public code. Before importing private footage, run this once in a fresh clone to create a local Git remote and a separate project branch. Never push the project branch to GitHub.

```sh
git init --bare --initial-branch=main "$PWD/.git/cutlet-origin.git"
git remote add edits "$PWD/.git/cutlet-origin.git"
git switch -c project
git push -u edits HEAD:main
```

Commit the chosen edit on project and run `git push edits HEAD:main` before starting a lane. The first pair of commands below runs model-free checks. The second pair starts paid Codex sessions and can land the reviewed edit on edits/main. Use one lane per edit file to avoid competing revisions.

```sh
target/debug/cutlet tracker add --kind qc "Measure picture and sound"
target/debug/cutlet lane --name bench --once

target/debug/cutlet tracker add --kind unit "Refine opening" --body "Tighten opening a. Keep the shared body and direct cut unchanged."
target/debug/cutlet lane --name editor --once
```

The editor follows SKILL.md. The gate restricts changes to edit.json, renders and measures, then requests an independent review using REVIEW.md. Fixes return to the editor for up to three total rounds. Missing evidence hands work back. Use `target/debug/cutlet status` and `tracker show ID` on the same binary. After landing, run `git pull --ff-only edits main` on the clean project branch and rebuild to see the latest cut. The worker defaults to gpt-6.3-astra and accepts CUTLET_MODEL. Paid sessions require authenticated Codex and access to picture and audio inspection. Video tools may upload media. The local CLI and qc program require neither a model session nor a transcription service.

### Checks and approval

- Plan checks ranges, dimensions, IDs, files, gain and zoom, and rejects boundaries more than 45 ms inside a timed word.
- Scene keys cover source bytes, render settings, captions, assets, engine, font and FFmpeg build. A shared cache in the Git common directory keeps PCM intermediates, masters and short join clips. Rebuilds recheck cached bytes. Use --restart for operator checks after an ignored asset changes because wf also caches by checkout.
- Focus renders one scene with its immediate neighbors under out/focus/ID, without the global bed. Full builds remux video, encode audio and decode the masters. They compare every scene's ordered 40×24 luma frames against its rendered intermediate. This catches misplaced scenes but cannot prove pixel identity. Wrong dimensions, counts, audio drift above 50 ms, sustained black, near-silent programs and repeated clipped samples fail.
- The report lists LUFS, true peak, RMS, freezes, possible flashes, quiet intervals, visual differences and level changes at cuts. These are editorial signals. Each join links to a clip with up to 1.25 seconds on either side. Low-resolution checks and downmixed audio can miss defects.
- Run `uv run cut.py release` after screening. It intentionally stops and prints a command containing the current approval token. A human can run that command to snapshot the masters, report and edit under out/approved. The token binds the edit and master bytes. It prevents stale approvals and provides no authentication. No command publishes a video.

The example tests use real encodes in a temporary repo. The source and output folders are ignored by Git. Back up approved deliverables separately. Long recordings need disk for intermediates and RAM for decoded audio and low-resolution analysis. The cache is local and has no automatic eviction.
