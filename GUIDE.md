# Cutlet

A local video editor and a Rust [wfactory](https://github.com/junewunder/wfactory) program. The [long walkthrough](https://www.youtube.com/watch?v=EYzW3slyG24) informed the six production stages. The [Short](https://www.youtube.com/shorts/0oe__zdxjPc) informed reversible cuts, stable scene IDs and interchangeable openings.

## Try the example

The example uses generated diagrams and synthetic narration. Run these in the repository root. You need Git, current Rust, FFmpeg with libx264 and AAC, ffprobe and fontconfig. The demo generator also needs espeak-ng. The Rust factory uses wfactory's job runner, tested here on Linux with user systemd. Transcription, person isolation, privacy checks and the release workflow tests require uv and Python. The TypeScript players ship compiled in the Rust binary.

```sh
cargo build --locked
export PATH="$PWD/target/debug:$PATH"
cutlet demo
cutlet player
cutlet render
cutlet focus a
cutlet check
cutlet run-check render --restart
cargo test --locked
```

## Watch and edit locally

Run `cutlet serve` from the checkout and open the private URL it prints. The first load prepares source proxies and waveforms. Keep the terminal open. Use a second terminal or T3 Code for CLI work. The server listens on IPv4 loopback at a random port. Anyone with access to the URL on this machine can see private media and edit the project. Keep it out of shared logs, avoid forwarding the port and stop with Ctrl+C. Each restart creates a new URL.

- **Rough cut** previews timing with browser seeking. Drag inside the highlighted scene to move both trim points together, preserving its duration. The selection stops at the ends of the recording. Drag outside the selection in either direction or Shift-drag anywhere to add a new segment after the selected scene in this version. Existing segments stay intact. New segments use the current recording with default gain and zoom and no effects. Release to keep the highlighted range (minimum 0.20 seconds). Escape cancels and Undo reverses the whole gesture. Drag a green edge to adjust one end. Click to seek and use + and − to zoom. Split at the playhead, cut or restore a scene, audition a join and add source-time notes. Switch versions to compare openings or stay on a shared scene. Changes to shared scenes affect every version.
- **Save changes** validates the draft and writes this checkout’s `edit.json`. Wait for confirmation. Undo works across saves while the tab stays open. Save again to persist an undo. Invalid trims, including cuts through words, stay in the tab for correction.
- **Screen masters** opens the actual renders with titles, zoom, captions, B-roll and mixing. Run `cutlet render` first and after timeline changes. Switch versions at the same elapsed time or use scene and join buttons. Add note saves immediately with the version, master time, scene offset and master hash. Click a saved note to replay it. A failed save keeps the batch available to retry or export.
- **Reload latest** picks up changes from T3 Code, other tabs or a new render. A stale rough draft cannot overwrite a newer edit, even when only notes changed. Export your draft before reloading and reconcile the intended changes against the new revision. During a render or another save, wait for it to finish and retry. Cutlet coordinates its local writers with a checkout lock and checks the file again before replacement. External editors and Git do not honor that lock. Avoid changing files during a save.

Cutlet keeps previous edits from browser saves, draft imports and screening notes in `.cutlet/history/<previous-sha256>.json`. For recovery, stop editing, compare the desired backup against the current edit and preserve the current file before restoring. These files, the player and exported drafts contain private project data. Save does not commit, push or launch agents. T3 Code can inspect the saved local edit directly. For wfactory, [hand the edit to edits/main](#run-a-lane).

### Portable copies

Use `cutlet player` for `out/index.html` and `cutlet render` for `out/review.html`. Keep each HTML file beside its media, including the takes directory. Static copies cannot check the current checkout or save directly. Export a rough draft and run `cutlet apply /path/to/cutlet-draft.json` in the original checkout. The draft carries its base revision. Never copy an old player download over `edit.json`.

Export screening feedback and run `cutlet notes /path/to/notes.json`. Multiple batches against the same cut work and duplicate notes are ignored. The importer checks the timeline, inputs, master bytes, scene and timestamp. Rebuild older screenings once to get the note-independent cut identifier. Any saved edit, including feedback, still needs a fresh render for exact-revision evidence, checks and approval.

## Bring a recording

Set up the local edits remote below before importing private material. Use one checkout per project. The shipped example edit is backed up in `examples/demo.json`. The --replace-demo flag only replaces the unchanged example. Otherwise move the current edit aside before init. Keep original media outside out/. Use immutable, distinct filenames for changed source assets.

```sh
cutlet init /path/to/take.mp4 --vertical --replace-demo
cutlet transcribe
cutlet rough --words media/words.json --apply
cutlet storyboard
cutlet player
cutlet render
cutlet check
cutlet review
```

For OBS recordings with a reference mix, mic and desktop in that order, use `cutlet init media/take.mkv --audio-track 2` to edit the mic alone. Track numbers count audio streams in file order starting at 1, regardless of default flags or missing OBS tracks. Use `ffprobe -hide_banner media/take.mkv` to check the order. Omit the option for the first track. The project’s `audio_track` controls rough cuts, markers, transcription, preview and rendering. Use the mix if you need desktop sound in the export. Changing tracks does not regenerate existing words or cuts.

Transcription runs faster-whisper locally on CPU and may download model weights once. Ordinary runs decode in batches, which is about twice as fast and can drop an occasional word. `--verbatim` decodes in order. An AssemblyAI JSON response with top-level words in milliseconds also works. Skip transcribe and rough for silence-only cuts and omit --vertical for landscape. Use --words with init to import an existing transcript. The rough command writes out/rough.json. Adding --apply backs up the current edit to out/before-rough.json and replaces the timeline, including any manual edits. The initial edit marks pauses of at least 650 ms with handles, trims each one to the space between timed words, and skips earlier repeated phrases of four or more words when a later take starts with the same phrase. These are heuristics. Restore intentional repetition in the player. The transcript and local paths live in the edit file. Keep the Git repository private.

### Record camera and desktop together

In the Fedora Flatpak OBS setup, select **Cutlet** for both profile and scene collection. The main canvas shows Camera. Leave Screen or Window enabled underneath it. Its Source Record filter saves the original capture separately while recording. Double-click Screen or Window and use its source picker to switch between a monitor and a specific application. Confirm the selection before a take. Window capture can omit separate dialogs. Desktop audio is system-wide.

Press Start Recording once. Speak and clap near both ends with a few seconds of room on either side. Stop Recording and wait for both MKVs to finish. Camera holds mix, AT2020 mic and desktop on audio tracks 1–3. Screen holds a copy of the mic for sync. Pair files by take, since timestamps can cross a second boundary.

The optional local controller uses OBS WebSocket authentication from the Flatpak config. Run `uv run workers/obs.py status`, `start` or `stop` with OBS open. Only start and stop require the Cutlet collection and profile. OBS buttons work with the WebSocket server disabled.

In a fresh project, substitute the actual filenames.

```sh
mkdir -p media
camera="$HOME/Videos/Cutlet/Camera/Camera-TAKE.mkv"
screen="$HOME/Videos/Cutlet/Screen/Screen-TAKE.mkv"
uv run workers/sync_screen.py "$camera" "$screen" --output media/screen-TAKE.mp4
cutlet init "$camera" --audio-track 2
```

The helper compares mic audio near both ends. Each result gives the delay in seconds and a correlation score. Positive delay means the screen started later. The output fits the full desktop into 1920×1080 and duplicates edge frames to cover small gaps. It refuses ambiguous audio or a change over one frame. Check lip sync separately, especially after changing cameras. The shared audio cannot measure camera sensor delay.

Split at visual changes. For a scene starting at 12.4 seconds, set `"broll": {"path": "media/screen-TAKE.mp4", "start": 12.4}` to show the synchronized screen. Update the B-roll start when trimming the scene. Omit B-roll to return to camera. Review the rendered master to see the switches.

`cutlet activity media/screen-TAKE.mp4` replaces `out/events.json` with source seconds for broad changes (page), smaller changes (region) and waits of about a second or more (idle). It samples five times a second. Scrolling can look like page changes and small cursor movements can disappear.

Set `"speed":3` inside broll to consume three source seconds per scene second (0.25–16×). Split at speed changes and update each start. Narration always runs at normal speed. On the scene, set `"zoom":1,"target":[0.5,0.5],"moves":[{"at":1.2,"zoom":1.6,"target":[0.2,0.3,0.1,0.2]}]`. Camera or B-roll eases between keyframes in scene seconds, then holds. Repeat a keyframe to delay a move. Target is a normalized source point or an event box [left, top, width, height]. The crop centers on it where possible. Zoom ranges from 1 to 6.

### Pull out clips and stills

For a take that should become short moments instead of an edit, cut straight from the recordings. Set top-level `"screen": "media/screen-TAKE.mp4"` to the file made by `sync_screen.py`, or pass it with `--screen`. It must be on the camera clock.

```sh
cutlet clip eight-prs 175.7 188.8 --still 180
cutlet still org-chart 448 --only screen
```

Times are recording seconds, as in the transcript. This writes `out/clips/eight-prs.camera.mp4` and `eight-prs.screen.mp4` with the same frame count and microphone audio, so they line up from the first frame, plus PNGs in `out/stills/`. Pictures keep their source size at 30 fps and audio gets the project's loudness target. Without a screen file you get the camera alone. `--only camera` or `--only screen` picks one, and `--take NAME` uses another recording, which needs its own `--screen`. Repeating a name replaces its files. A note appears when a boundary cuts through a timed word.

`cutlet privacy` scans rendered masters only. Look through screen clips and stills yourself before posting them.

### Spoken directions and reshoots

Say “Editor agent” or “Note to the editor” before a request. “End direction” marks its end. The scanner also recognizes phrases such as “switch to camera” and sentences that ask for something to be done with the recording, such as “don’t make this into a video” or “just get some little clips.” It searches every timed transcript, including skipped material. It keeps up to 35 seconds of context and tolerates pauses up to five seconds after “Editor agent.” It still misses requests, so read the transcript even when it finds none. A rough cut skips whole speech blocks covered by an explicit address. Mixed dialogue and ambiguous cues stay available for manual editing. Restore false positives in the player.

Run `cutlet directions` to print candidates and save out/directions.json. The waveform player lists them and links to matching scenes in the selected version. Use `cutlet directions ID --status done --reason "Composite in scene s004"` after checking the result. Use dismissed for a false positive or pending to reopen it. Decisions survive re-cutting the same transcript. Status changes leave the actual cuts alone. Rebuild the player before exporting more edits from it. Until then plan, render, check and the screening page list the request as open, with the time it is still heard in each version. An open request never fails a render.

Export the kept words in playback order and revise a copy for your teleprompter. The export uses timed speech, falling back to scene text for recordings without words. Re-running script regenerates the text file. Use the IDs from storyboard to choose an inclusive range.

```sh
cutlet script main
cp -n out/main.txt prompter.txt
cutlet storyboard
cutlet transcribe --source media/pickup.mkv --audio-track 2 --output media/pickup.json
cutlet take pickup media/pickup.mkv --from main --replace s002..s004 --audio-track 2 --words media/pickup.json
cutlet directions
cutlet player
cutlet render
cutlet check
```

The new version pickup contains the original opening and ending around the new recording. Use a single scene ID to replace one scene. Omit --replace to append a recording. To replace the whole read, use the first and last IDs. Chain versions with --from pickup. The take name must be new. The default audio track is 1. Without --words, take uses silence detection alone. Each new scene references a named take with its own source, audio track and word timings. Its start and end refer to that recording. Markers and isolate accept --take pickup. Existing versions share unchanged scenes. Duplicate a scene before making a version-specific adjustment. The replacement gets a fresh rough cut, so check screen timing and reapply any needed overlays. Use take instead of rough --apply after combining recordings.

### Editor-only dialogue audit

The editor reviews standalone fillers and retries in playback order across takes and joins. Full renders and `cutlet repeats` write the internal audit to `.cutlet/repeats.json`. The screening page, viewer notes and release report omit these flags. Timed transcripts can miss retries or invent them, so check the actual dialogue.

The editor listens to the A/B clips in `.cutlet/retries/` when a matching master exists. Each clip plays the original, then a possible splice that keeps the last attempt. The editor trims clean restarts, verifies the result and records per-occurrence exceptions in `edit.json` under `repeat_decisions`. Use `cutlet repeats ID --decision intentional --reason "The second very carries the emphasis"` for emphasis, unavoidable for a splice that hurts delivery or transcript for a transcription error. Pending reopens a decision and trim marks a retry for the editor to fix. The optional `cutlet repeats --strict` check fails on outstanding repeat decisions or missing transcripts. Standalone fillers stay advisory. These decisions stay with the editing team.

English transcription supports `cutlet transcribe --model medium.en --verbatim --output media/detailed.json`. Prompting may invent words. After rendering run `cutlet check-words` (prompted medium.en by default, or `--model small --plain` for multilingual speech). It transcribes the decoded mix locally and compares against kept timed words used for captions, falling back to scene text for untimed recordings. The internal `.cutlet/words.json` gives master times and counts for omissions, substitutions, extras and timing differences over 0.8 s. It tolerates punctuation, some spelling and spacing differences. The comparison uses the master hash and caption text, without reading the rendered lettering. Reusing a model can repeat its mistakes. Neither pass proves a syllable survived.

### Direct a scene

Cutlet converts tagged HLG and PQ inputs to BT.709 before framing and compositing, including proxies and new isolates. It uses zscale and tonemap on PATH or in /usr/bin/ffmpeg to build a colour table at 200 nits. The decoding FFmpeg needs lut3d. Existing cut-outs retain their original colours.

Every scene and master is 8-bit 4:2:0, limited range, BT.709, whatever went in. JPEGs and clips made from them, which are full range with another matrix, are converted by the way they are tagged. Video without tags is read the way players read it: BT.709 from 1280 pixels wide or above 576 high, BT.601 below. The render fails and names the scene if a finished master holds anything else. Renders from before this check fail `cutlet check` until you render again.

The edit stores half-open source ranges in seconds. One A-roll recording can contain many takes. Each version lists unique scene IDs in playback order. Copy a version, replace the first ID and reuse the same body. Add as many versions as needed. The included question and direct cuts demonstrate this. A shared scene changes everywhere. Duplicate it with a new ID for a version-specific change.

Every scene has start, end, keep, text, reason, intent, title, zoom and gain in dB. Text and intent guide the editor. Timed words drive burned captions. Set top-level captions to false to disable them. Set size to even dimensions and font to a fontconfig family. By default output is center-cropped, 30 fps H.264 with stereo AAC. Optional scene fields can be combined as below.

```json
{
  "art": "media/transparent-overlay.png",
  "broll": {"path": "media/detail.mp4", "start": 2.4},
  "sfx": {"path": "media/tap.wav", "at": 0.32, "gain": -14}
}
```

Art fills the canvas. B-roll replaces that scene's picture and preserves the voice. Split a scene for a shorter insert. Sound cue offsets are local. Optional top-level `"bed": {"path": "media/ambience.wav", "gain": -24}` loops a supplied track under the program. Use media you have rights to. Relative paths resolve from the main Git checkout, or from `.git/cutlet-media` for media listed in `made.json`. The renderer uses hard cuts with 8 ms audio fades.

### Isolate and composite people

Use `cutlet markers` to find transient peaks such as claps and dark intervals such as a lens cover. The detections in out/markers.json use source seconds. Confirm them by eye and ear. A clap is only a sync reference until an editor chooses the corresponding action.

```sh
cutlet isolate --start 12 --end 16 --width 960 --output media/take.mov
```

The optional worker runs [Robust Video Matting](https://github.com/PeterL1n/RobustVideoMatting) locally on CPU. The first run downloads the checksum-pinned MobileNetV3 ONNX model via curl. Check upstream license terms for your use. The output keeps the source framing with a transparent background at 30 fps. Inspect fingers and fast motion. Each call starts fresh temporal state. Allow a short lead-in where possible.

Add these optional fields to a scene at least three seconds long.

```json
{
  "layers": [
    {"path":"media/take.mov","at":0,"start":0.1,"duration":3,"width":0.65,"x":0.28,"y":0.5},
    {"path":"media/take.mov","at":1,"start":0.5,"duration":2,"width":0.65,"x":0.72,"y":0.5,"flip":true}
  ],
  "slide": {"path":"media/sticker.png","at":0,"duration":2,"width":0.2,"y":0.6,"direction":"right"}
}
```

Layers are composited in order over the base picture without replacing the voice. The optional crop array holds normalized left, top, width and height before horizontal flip and scaling. Layer x and y locate the center as fractions of the canvas. Width is relative to the canvas. Start is local to the overlay file, at is local to the scene, and duration is in seconds. The slide travels from offscreen to offscreen, left or right. Its y ranges from 0 at the top to 1 at the bottom. Titles and captions appear above all layers.

A layer accepts `"outline":{"color":"#00ff00","width":8}`. Width is 1–64 output pixels. Omit the field for no outline.

For alpha layers, `info` and `slices` give visible edge contact after crop, flip and scale. The report counts alpha ≥ 128, with the longest continuous run and maximum total in output pixels, affected frames and half-open master frame ranges. Edges on or outside the canvas are excluded. Measurements precede occlusion by other layers.

### HTML layers

`slide` moves a still in a straight line at constant speed. An HTML layer renders a local page, transparent or opaque, at the canvas size. Multiple layers can use the same page.

```json
{"path":"pages/duck/index.html","at":0,"duration":2.4,"width":1,"x":0.5,"y":0.5,"props":{"label":"Hello"}}
```

Use a project-relative path under `pages/` and omit start. Cutlet runs installed Chromium or Chrome with a temporary profile. The page can load files from its own folder and subfolders. Network, symlinks, frames and workers are blocked. Libraries and fonts can be local files. No browser is needed for ordinary video edits.

Before scripts run, `window.cutlet` contains width, height, fps, duration, props and the scene’s words with text, start and end in seconds relative to the layer. After fonts and images load, Cutlet awaits optional `window.seek(seconds)` at each frame, pauses CSS and Web Animations and sets their current time. Frame zero is 0 seconds, frame one is 1/30. Wall-clock timers and random values are not synchronized.

`cutlet animate pages/duck/index.html` writes `out/animation.mov` with alpha. It uses the first matching kept layer or a three-second preview. Optional overrides are `--width`, `--height` and `--duration`. Render and preview share a cache keyed by folder contents, frame settings, page data and renderer versions. Evidence hashes the folder and approval copies it.

### Run a lane

The binary pins wf in Cargo.lock. Use this project's binary, since a plain installation of wf does not include these programs. The factory targets edits/main. Keep origin for public code. Before importing private footage, run this once in a fresh clone to create a local Git remote and a separate project branch. Never push the project branch to GitHub.

```sh
git init --bare --initial-branch=main "$PWD/.git/cutlet-origin.git"
git remote add edits "$PWD/.git/cutlet-origin.git"
git switch -c project
git push -u edits HEAD:main
```

Before starting a lane, check that you are on the private project branch and that the local edits remote points to the intended project. Review the saved file and any commits you would push. For a browser-only change with no other unpublished work, use these commands.

```sh
git fetch edits
git status --short --branch
git log --oneline --left-right edits/main...HEAD
git diff HEAD -- edit.json
git commit --only -m "Save reviewed trims and notes" -- edit.json
git push edits HEAD:main
```

Stop before committing if edits/main advanced or the diff includes unrelated edits. Reconcile those changes first. The path-limited commit leaves other staged files alone. A push sends every unpublished ancestor, so avoid pushing unrelated history. Never force-push over an agent landing. If a new cut needs changes under pages/, review and include those separately.

The first pair of commands below runs model-free checks. The second pair starts paid Codex sessions and can land the reviewed edit on edits/main. Use one lane per edit file to avoid competing revisions.

```sh
cutlet tracker add --kind qc "Measure picture and sound"
cutlet lane --name bench --once

cutlet tracker add --kind unit "Refine opening" --body "Tighten opening a. Keep the shared body and direct cut unchanged."
cutlet lane --name editor --once
```

The editor follows SKILL.md. The editing session's own shell is sandboxed, so rendering, HTML animation, person isolation, the word check and the privacy scan run as wf jobs and checks outside it. The gate restricts changes to edit.json, pages/ and made.json, checks the plan, renders and measures, verifies the evidence, then requests an independent review using REVIEW.md. Fixes return to the editor for up to three total rounds. Missing evidence hands work back. Use `cutlet status` and `tracker show ID` on the same binary. After landing, run `git pull --ff-only edits main` on the clean project branch and rebuild to see the latest cut. The worker defaults to gpt-6.3-astra and accepts CUTLET_MODEL. Sessions use the Codex account you are signed in to. Of the apps on that account they get only Video Understanding, which the editor and reviewer use to watch and listen to the cut. It uploads the clips they inspect to OpenAI. The local CLI and qc program require neither a model session nor a transcription service.

Git ignores media, so files an edit creates need another way home. `cutlet keep-media media/title.mov` in a linked work tree copies the file to `.git/cutlet-media`, which every work tree of this checkout shares, and lists its name and SHA-256 in `made.json`. The isolate command does this for its own output. `made.json` lands with the edit and is the only file besides edit.json and pages/ a lane may change. Your recordings stay where they are: the plan check refuses a listed or local file that would replace one of the same name. Include `.git/cutlet-media` in backups. Unlike `.git/cutlet`, it cannot be rebuilt.

### Screen privacy

On a scene add `"redact":[{"at":0.4,"until":1.8,"box":[0.1,0.2,0.3,0.08]}]`. Opaque covers use scene playback seconds (end exclusive) and normalized coordinates of the original camera or B-roll picture. They precede zoom and overlays. Each box is fixed in source coordinates for its time range. Remove private text added by captions or overlays at its source.

After render run `cutlet privacy`. The local uv worker downloads RapidOCR dependencies on first use. Video and recognized text stay local. It scans the decoded masters every half second and on the last frame. Check `.cutlet/privacy.json` for categories, frame numbers and normalized **output** boxes. Map these back through framing before covering. OCR can miss brief, tiny, moving or split text, unfamiliar account names and avatars. False positives are possible. Never copy a secret into a reason, note or log.

Verify the content at the reported frame. Cover only private content confirmed by inspection or scanning, tightly in space and time. Follow scrolling text with several short boxes. Leave nearby text visible. Render and scan again. Only with explicit user consent record an exception using `cutlet privacy --allow main/0 --user-approved --reason "Public support address requested by owner"`. This records an attestation, without authenticating the operator. A new scan replaces exceptions. Release requires complete checks of the exact master bytes and a reason for each exception.

### Checks and approval

Scene gain sets relative dialogue levels. Bed gain sets the level in gaps. The dialogue track (including cues) ducks the bed with a 750 ms release. Cutlet measures the complete mix, applies program gain and peak limiting, then checks decoded AAC. Override the defaults with top-level `"sound":{"lufs":-14,"true_peak":-1}`. Differences over 1 LU appear under info. Exceeding the peak ceiling fails. Very short clips can lack an integrated reading.

- Plan checks ranges, dimensions, IDs, files, gain and zoom, and rejects boundaries more than 45 ms inside a timed word.
- Scene keys cover source bytes, render settings, captions, assets, engine, font and FFmpeg build. A shared cache in the Git common directory keeps PCM intermediates, masters and short join clips. Rebuilds recheck cached bytes. Use --restart for operator checks after an ignored asset changes because wf also caches by checkout.
- Focus renders one scene with its immediate neighbors under out/focus/ID, without the global bed. Full builds remux video, encode audio and decode the masters. They compare every scene's ordered 40×24 luma frames against its rendered intermediate. This catches misplaced scenes but cannot prove pixel identity. Wrong dimensions, counts, audio drift above 50 ms, sustained black, near-silent programs and repeated clipped samples fail.
- The report lists LUFS, true peak, RMS, intervals of low motion or sound, frame differences and levels at cuts. Errors fail the build. Info measurements require no action or explanation. Each join links to a clip with up to 1.25 seconds on either side. Low-resolution checks and downmixed audio can miss defects.
- Run `cutlet release` after screening and privacy checks. It intentionally stops and prints a command containing the current approval token. A human can run that command to snapshot the masters, report and edit under out/approved. The token binds the edit and master bytes. It prevents stale approvals and provides no authentication. No command publishes a video.

The example tests use real encodes in a temporary repo. The source and output folders are ignored by Git. Back up approved deliverables separately. Long recordings need disk for intermediates and RAM for decoded audio and low-resolution analysis. The cache is local and has no automatic eviction.


## Development

All commands register on the same wfactory binary. The Rust modules under src/ own the timeline, FFmpeg orchestration, quality checks and review artifacts. The tests in tests/workflow.rs run the CLI in temporary repositories. Set CUTLET_TEST_WHISPER=small to include a real master transcription. Local Python workers handle Whisper, OCR, screen sync and temporal video matting.

To examine one moment of a finished version without playing it, run `cutlet look main 12.5 15`. It saves up to six pictures named by time and scene, and the sound, under .cutlet/look. It prints their paths, the cuts in that range, how loud it is and what the transcript says there. Use `cutlet still` and `cutlet clip` for moments in a recording, and `cutlet focus` for a scene you have not rendered yet.

Run `cutlet check` after a render to verify the input, master and join hashes without rewriting the files. The model reviewer can use `cutlet evidence` from another worktree sharing the same Git directory. Both commands require a successful render for the current edit. The `review` command prepares the browser screening and reuses cached renders. It starts no paid session.

After a change, `cutlet needed-checks` names the checks its files call for. Run each with `cutlet run-check NAME`:

- `rust` runs the unit tests and tests/workflow.rs.
- `python` runs the worker tests, with stand-ins for OBS and the models.
- `browser` refuses a web/dist that does not match its TypeScript, then uses the rough cut and screening pages in Chromium and compares everything they leave alone.
- `lane` works scripted edits through a real lane with no model session. It needs Codex installed for its sandbox, and starts the local Whisper, matting and OCR workers.

- `recordings` replays your own footage, described below.

A check that lacks a tool names it and gives no verdict. The checks named plan, render and evidence judge only the video in this checkout.

Generated clips miss what real speech does. To compare rough cuts of your own recordings after a change, list them in ~/.config/cutlet/recordings.json, outside the repository:

```json
{"morning-take": {"source": "/path/to/take.mkv", "words": "/path/to/words.json", "audio_track": 1}}
```

`cutlet replay --save` stores each one's kept time, spoken words lost to pauses, times of spoken requests, longest pause kept and average colour beside it. `cutlet run-check recordings` then names whatever changed. It uses the saved transcript, prints no words or paths, and gives no verdict when the list or a recording is absent. When a change is an improvement, save again.

After changing web/*.ts, run `bunx -p typescript@5.9.3 tsc -p web` and commit web/dist alongside the TypeScript. Cargo embeds the generated scripts and HTML templates. No JS toolchain is required to build a checkout.
