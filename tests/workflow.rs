use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use tempfile::{TempDir, tempdir};
const BIN: &str = env!("CARGO_BIN_EXE_cutlet");

struct Studio(TempDir);
impl Studio {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        static MEDIA: OnceLock<TempDir> = OnceLock::new();
        let media = MEDIA.get_or_init(|| {
            let tmp = tempdir().unwrap();
            assert!(
                Command::new("git")
                    .args(["init", "-q"])
                    .current_dir(tmp.path())
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                Command::new(BIN)
                    .arg("demo")
                    .current_dir(tmp.path())
                    .status()
                    .unwrap()
                    .success()
            );
            tmp
        });
        fs::create_dir(root.join("media")).unwrap();
        fs::copy(
            media.path().join("media/demo.mp4"),
            root.join("media/demo.mp4"),
        )
        .unwrap();
        fs::write(
            root.join("edit.json"),
            include_str!("../examples/demo.json"),
        )
        .unwrap();
        Self(dir)
    }
    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }
    fn json(&self, file: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(file)).unwrap()).unwrap()
    }
    fn save(&self, p: &Value) {
        fs::write(self.path("edit.json"), p.to_string()).unwrap()
    }
    fn invoke(&self, args: &[&str], expect: bool) -> String {
        let o = Command::new(BIN)
            .current_dir(self.0.path())
            .args(args)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(o.status.success(), expect, "{args:?} {log}");
        log
    }
    fn run(&self, args: &[&str]) -> String {
        self.invoke(args, true)
    }
    fn fail(&self, args: &[&str]) -> String {
        self.invoke(args, false)
    }
    fn build(&self) -> Value {
        self.run(&["render"]);
        self.json("out/report.json")
    }
}

#[test]
fn incremental() {
    let s = Studio::new();
    let old = s.build();
    let mut p = s.json("edit.json");
    p["scenes"]["a"]["title"] = json!("NEW");
    s.save(&p);
    let log = s.run(&["render"]);
    assert_eq!(
        log.lines()
            .filter(|l| l.starts_with("render "))
            .collect::<Vec<_>>(),
        ["render a"]
    );
    let new = s.json("out/report.json");
    assert_eq!(
        old["versions"]["direct"]["sha256"],
        new["versions"]["direct"]["sha256"]
    );
    let joins = |r: &Value| r["versions"]["question"]["joins"].clone();
    assert_ne!(joins(&old)[0]["clip"], joins(&new)[0]["clip"]);
    assert_ne!(joins(&old)[1]["clip"], joins(&new)[1]["clip"]);
    fs::write(new["scenes"]["body"]["clip"].as_str().unwrap(), "corrupt").unwrap();
    assert!(s.run(&["render"]).contains("render body"));
    s.run(&["focus", "a"]);
    assert!(s.path("out/focus/a/question.mp4").exists());
    s.run(&["evidence"]);
}
#[test]
fn wrong_order() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"wrong":["a","body","end"]});
    s.save(&p);
    let old = s.build()["versions"]["wrong"].clone();
    p["versions"]["wrong"].as_array_mut().unwrap().reverse();
    s.save(&p);
    let new = s.build();
    let dest = Path::new(new["versions"]["wrong"]["master"].as_str().unwrap());
    fs::copy(old["master"].as_str().unwrap(), dest).unwrap();
    fs::write(
        dest.with_extension("sha256"),
        old["sha256"].as_str().unwrap(),
    )
    .unwrap();
    assert!(s.fail(&["render"]).contains("assembled frames differ"));
}
#[test]
fn release() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["b"]});
    s.save(&p);
    assert!(s.fail(&["release"]).contains("cutlet privacy"));
    s.run(&["privacy"]);
    let log = s.fail(&["release"]);
    let code = log
        .split("cutlet release ")
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    s.run(&["release", code]);
    let mut p = s.json("edit.json");
    p["scenes"]["b"]["gain"] = json!(-5);
    s.save(&p);
    assert!(s.fail(&["release", code]).contains("rerun cutlet privacy"));
}
#[test]
fn bad_edit() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["scenes"]["a"]["end"] = json!(1.3);
    s.save(&p);
    assert!(s.fail(&["render"]).contains("cuts through"));
    p["scenes"]["a"]["end"] = json!(300);
    s.save(&p);
    assert!(s.fail(&["plan"]).contains("invalid range"));
}
#[test]
fn rough() {
    let s = Studio::new();
    s.run(&["init", "media/demo.mp4", "--vertical", "--replace-demo"]);
    let mut p = s.json("edit.json");
    assert_eq!(p["size"], json!([1080, 1920]));
    for keep in [true, false] {
        assert!(
            p["scenes"]
                .as_object()
                .unwrap()
                .values()
                .any(|v| v["keep"] == keep)
        )
    }
    p["size"] = json!([360, 640]);
    s.save(&p);
    s.build();
    s.run(&["player"]);
    s.run(&["rough"]);
    s.run(&["storyboard"]);
}
#[test]
fn notes() {
    let s = Studio::new();
    s.run(&["player"]);
    let html = fs::read_to_string(s.path("out/index.html")).unwrap();
    let data: Value = serde_json::from_str(
        html.split_once("id=\"data\">")
            .unwrap()
            .1
            .split_once("</script>")
            .unwrap()
            .0,
    )
    .unwrap();
    let mut draft = data[0].clone();
    draft["base"] = data[2].clone();
    draft["scenes"]["a"]["end"] = json!(2.6);
    fs::write(s.path("draft.json"), draft.to_string()).unwrap();
    let r = s.build();
    fs::write(s.path("notes.json"),json!([{"version":"question","id":"a","at":0.25,"sceneTime":0.25,"text":"Trim","sha256":r["versions"]["question"]["sha256"]}]).to_string()).unwrap();
    s.run(&["notes", "notes.json"]);
    assert_eq!(s.json("edit.json")["notes"][0]["text"], "Trim");
    let once = fs::read(s.path("edit.json")).unwrap();
    assert!(s.fail(&["apply", "draft.json"]).contains("edit changed"));
    s.run(&["notes", "notes.json"]);
    assert_eq!(fs::read(s.path("edit.json")).unwrap(), once);
    let mut batch = s.json("notes.json");
    batch[0]["text"] = json!("Second batch");
    fs::write(s.path("notes.json"), batch.to_string()).unwrap();
    s.run(&["notes", "notes.json"]);
    let mut edit = s.json("edit.json");
    assert_eq!(edit["notes"].as_array().unwrap().len(), 2);
    s.fail(&["check"]);
    batch[0]["sceneTime"] = json!(42);
    fs::write(s.path("bad.json"), batch.to_string()).unwrap();
    assert!(s.fail(&["notes", "bad.json"]).contains("timestamp"));
    edit["scenes"]["a"]["end"] = json!(2.55);
    s.save(&edit);
    assert!(s.fail(&["notes", "notes.json"]).contains("edit changed"));
    assert_eq!(s.json("edit.json"), edit);
}

#[test]
fn guarded_player_save() {
    use sha2::{Digest, Sha256};
    let s = Studio::new();
    let mut edit = s.json("edit.json");
    edit["custom"] = json!({"keep":"yes"});
    edit["scenes"]["a"]["extension"] = json!(true);
    s.save(&edit);
    let base = format!(
        "{:x}",
        Sha256::digest(fs::read(s.path("edit.json")).unwrap())
    );
    let mut draft =
        json!({"base":base,"scenes":edit["scenes"],"versions":edit["versions"],"notes":[]});
    draft["scenes"]["a"]["gain"] = json!(99);
    fs::write(s.path("draft.json"), draft.to_string()).unwrap();
    s.fail(&["apply", "draft.json"]);
    assert_eq!(s.json("edit.json"), edit);
    draft["scenes"]["a"]["gain"] = json!(-3);
    draft["scenes"]["a"]["extension"] = json!(false);
    fs::write(s.path("draft.json"), draft.to_string()).unwrap();
    s.run(&["apply", "draft.json"]);
    assert_eq!(s.json(&format!(".cutlet/history/{base}.json")), edit);
    edit["scenes"]["a"]["gain"] = json!(-3);
    assert_eq!(s.json("edit.json"), edit);
    s.fail(&["apply", "draft.json"]);
}
#[test]
fn mix() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["scenes"]["a"]["broll"] = json!({"path":"media/demo.mp4","start":5});
    p["scenes"]["a"]["sfx"] = json!({"path":"media/demo.mp4","at":0.2,"gain":-25});
    p["bed"] = json!({"path":"media/demo.mp4","gain":-35});
    s.save(&p);
    s.build();
}
#[test]
fn black_and_silence() {
    let s = Studio::new();
    assert!(
        Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=640x360:r=30",
                "-f",
                "lavfi",
                "-i",
                "anullsrc",
                "-t",
                "3"
            ])
            .arg(s.path("bad.mp4"))
            .status()
            .unwrap()
            .success()
    );
    let mut p = s.json("edit.json");
    p["source"] = json!("bad.mp4");
    p["words"] = json!([]);
    p["scenes"]["a"]["title"] = json!("");
    p["scenes"] = json!({"a":p["scenes"]["a"]});
    p["versions"] = json!({"bad":["a"]});
    s.save(&p);
    let log = s.fail(&["render"]);
    assert!(log.contains("black for") && log.contains("silent"), "{log}");
}

#[test]
fn evidence_rejects_modified_media() {
    let s = Studio::new();
    let report = s.build();
    s.run(&["check"]);
    let window = report["versions"]["direct"]["joins"][0]["clip"]
        .as_str()
        .unwrap();
    fs::write(window, "wrong join").unwrap();
    assert!(s.fail(&["check"]).contains("join changed"));
    fs::write(s.path("media/demo.mp4"), "replaced").unwrap();
    assert!(s.fail(&["check"]).contains("source assets changed"));
}

#[test]
fn timed_import() {
    let s = Studio::new();
    fs::write(
        s.path("words.json"),
        r#"{"words":[{"text":"hello","start":250,"end":700}]}"#,
    )
    .unwrap();
    s.run(&["rough", "--words", "words.json"]);
    assert_eq!(s.json("out/rough.json")["words"][0]["start"], 0.25);
    assert_eq!(s.json("out/rough.json")["words"][0]["end"], 0.7);
    fs::write(
        s.path("words.json"),
        r#"{"segments":[{"words":[{"word":" hello","start":0.25,"end":0.7}]}]}"#,
    )
    .unwrap();
    s.run(&["rough", "--words", "words.json", "--apply"]);
    assert_eq!(s.json("edit.json")["words"][0]["text"], "hello");
    assert!(s.path("out/before-rough.json").exists());
}

#[test]
fn a_scene_shows_and_sounds_the_moment_it_names() {
    let s = Studio::new();
    // Every second has its own brightness and pitch. Black from 9 s, with a click at 9.5 s.
    let sound = "aevalsrc='if(lt(t,9),0.2*sin(2*PI*(400+100*floor(t))*t),0.9*between(t,9.5,9.502))':s=48000:d=10";
    let picture = "color=black:s=64x36:r=30:d=10,format=yuv420p,geq=lum='16+20*mod(floor(T)+1,10)':cb=128:cr=128";
    for (file, args) in [
        ("media/steps.mkv", ["-map", "0:v", "-map", "1:a"].as_slice()),
        ("media/cover.mkv", ["-map", "0:v"].as_slice()),
    ] {
        assert!(
            Command::new("ffmpeg")
                .current_dir(s.0.path())
                .args([
                    "-v", "error", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound
                ])
                .args(args)
                .args(["-c:v", "ffv1", "-c:a", "pcm_s16le", file])
                .status()
                .unwrap()
                .success()
        );
    }
    let mut p = s.json("edit.json");
    let mut scene = p["scenes"]["a"].clone();
    for (key, value) in [
        ("zoom", json!(1)),
        ("title", json!("")),
        ("end", json!(7.8)),
    ] {
        scene[key] = value;
    }
    scene["start"] = json!(7);
    let late = scene.clone();
    scene["start"] = json!(3);
    scene["end"] = json!(3.8);
    let early = scene.clone();
    scene["broll"] = json!({"path":"media/cover.mkv","start":5});
    p["source"] = json!("media/steps.mkv");
    p["size"] = json!([320, 240]);
    p["words"] = json!([]);
    p["scenes"] = json!({"late":late,"early":early,"covered":scene});
    p["versions"] = json!({"main":["late","early","covered"]});
    s.save(&p);
    s.build();
    for (i, (shown, heard)) in [(7, 7), (3, 3), (5, 3)].into_iter().enumerate() {
        let at = (0.8 * i as f64 + 0.3).to_string();
        let take = |args: &[&str]| {
            Command::new("ffmpeg")
                .args(["-v", "error", "-ss", &at, "-i"])
                .arg(s.path("out/main.mp4"))
                .args(args)
                .arg("-")
                .output()
                .unwrap()
                .stdout
        };
        let grey = take(&["-frames:v", "1", "-vf", "scale=2:2", "-f", "rawvideo"])[0];
        assert!(
            grey.abs_diff(16 + 20 * (shown + 1)) < 5,
            "scene {i} shows {grey}"
        );
        let sound = take(&["-t", "0.25", "-ac", "1", "-ar", "48000", "-f", "s16le"]);
        let sound = sound
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b) >= 0);
        let cycles = sound
            .collect::<Vec<_>>()
            .windows(2)
            .filter(|w| !w[0] && w[1])
            .count();
        let pitch = cycles as i32 * 4;
        assert!(
            (pitch - 400 - 100 * heard).abs() < 20,
            "scene {i} sounds {pitch} Hz"
        );
    }
    // The same moments through look: 0.5 s spans the cut at 0.8 s.
    let said = s.run(&["look", "main", "0.55", "1.05"]);
    assert!(said.contains("Cut at 0.80s, late → early"), "{said}");
    let files = said
        .lines()
        .filter_map(|l| l.split_once("  ").filter(|(l, _)| !l.starts_with("Sound")))
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 6, "{said}");
    for (label, file) in &files {
        let late = label.contains("scene late");
        assert_eq!(late, file.ends_with("-late.jpg"));
        let picture = Command::new("ffmpeg")
            .args(["-v", "error", "-i", file, "-vf", "scale=2:2,format=rgb24"])
            .args(["-f", "rawvideo", "-"])
            .output()
            .unwrap();
        // 176 and 96 in the video's limited range.
        let want = if late { 186 } else { 93 };
        assert!(
            picture.stdout[0].abs_diff(want) < 6,
            "{label}: {:?}",
            picture.stdout
        );
    }
    assert!(files[0].0.contains("recording 7.5") && files[5].0.contains("scene early"));
    assert!(s.path(".cutlet/look/main-0.55-1.05/sound.wav").is_file());
    fs::rename(s.path("out"), s.path("away")).unwrap();
    s.run(&["look", "main", "0"]);
    fs::rename(s.path("away"), s.path("out")).unwrap();
    s.fail(&["look", "main", "9", "10"]);
    s.fail(&["look", "other", "0"]);
    s.run(&["markers"]);
    let marks = s.json("out/markers.json");
    let clicks = marks["transients"].as_array().unwrap();
    assert!(
        clicks
            .iter()
            .any(|m| (m["at"].as_f64().unwrap() - 9.5).abs() < 0.02),
        "{marks}"
    );
    let loud = clicks.iter().map(|m| m["db"].as_f64().unwrap());
    assert!((loud.fold(-99., f64::max) + 7.9).abs() < 1., "{marks}");
    assert_eq!(marks["dark"], json!([{"start":9.0,"end":10.0}]));
    s.save(
        &json!({"changed":true, "source":p["source"], "size":p["size"], "words":[], "notes":[],
        "scenes":p["scenes"], "versions":p["versions"]}),
    );
    assert!(s.fail(&["look", "main", "0"]).contains("render again"));
}

#[test]
fn a_changed_cut_of_a_saved_recording_is_named_without_its_words() {
    let s = Studio::new();
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=320x240:d=9:r=30",
        ])
        .args(["-f", "lavfi", "-i"])
        .arg("aevalsrc='0.3*sin(2*PI*300*t)*(lt(t,1)+between(t,4,6)+gt(t,8))':d=9")
        .args(["-c:a", "pcm_s16le"])
        .arg(s.path("take.mkv"))
        .status()
        .unwrap();
    assert!(made.success());
    let words = |text: &str| {
        let words = text
            .split(' ')
            .enumerate()
            .map(|(i, w)| json!({"text":w,"start":4000+250*i,"end":4200+250*i}))
            .collect::<Vec<_>>();
        fs::write(s.path("words.json"), json!({"words":words}).to_string()).unwrap();
    };
    let replay = |args: &[&str]| {
        let o = Command::new(BIN)
            .current_dir(s.0.path())
            .args(["replay", "--config", "list.json"])
            .args(args)
            .output()
            .unwrap();
        let said = [o.stdout, o.stderr].concat();
        (o.status.code().unwrap(), String::from_utf8(said).unwrap())
    };
    assert_eq!(replay(&[]).0, 75);
    words("hey editor zebra closer here");
    let list = json!({"one":{"source":s.path("take.mkv"),"words":s.path("words.json")}});
    fs::write(s.path("list.json"), list.to_string()).unwrap();
    // Nothing saved yet, so there is nothing to judge.
    assert_eq!(replay(&[]).0, 75);
    assert_eq!(replay(&["--save"]).0, 0);
    let saved = s.json("list.json");
    let expect = &saved["one"]["expect"];
    assert_eq!(expect["requests"], json!([4.0]), "{saved}");
    assert_eq!(expect["lost_words"], 0);
    let (code, said) = replay(&[]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("zebra") && !saved.to_string().contains("zebra"));

    // The same words, no longer addressed to an editor.
    words("the tall zebra closer here");
    let (code, said) = replay(&[]);
    assert!(
        code == 1 && said.contains("misses the spoken request at 4.0s"),
        "{said}"
    );
    assert!(!said.contains("zebra"));
    words("hey editor zebra closer here");
    for (key, value, told) in [
        ("kept_seconds", json!(9), "was 9.0s"),
        ("lost_words", json!(2), "loses 0 spoken words, was 2"),
        ("longest_pause_kept", json!(3), "the longest was 3.00s"),
        ("colour", json!([0, 0, 0]), "was [0, 0, 0]"),
    ] {
        let mut changed = saved.clone();
        changed["one"]["expect"][key] = value;
        fs::write(s.path("list.json"), changed.to_string()).unwrap();
        let (code, said) = replay(&[]);
        assert!(code == 1 && said.contains(told), "{key}: {said}");
    }
    fs::write(s.path("list.json"), saved.to_string()).unwrap();
    fs::remove_file(s.path("take.mkv")).unwrap();
    let (code, said) = replay(&[]);
    assert!(code == 75 && said.contains("not on this machine"), "{said}");
}

#[test]
fn a_restart_after_a_few_words_is_a_repeat() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["body"]});
    let say = |text: &str| {
        text.split(' ')
            .enumerate()
            .map(|(i, w)| json!({"text":w,"start":8.05+0.15*i as f64,"end":8.15+0.15*i as f64}))
            .collect::<Vec<_>>()
    };
    for (text, found) in [
        ("open the file one two three four open the file", 1),
        ("open the one two three four open the", 0),
    ] {
        p["words"] = json!(say(text));
        s.save(&p);
        s.run(&["repeats"]);
        let hits = s.json(".cutlet/repeats.json");
        assert_eq!(hits.as_array().unwrap().len(), found, "{text}: {hits}");
    }
}

#[test]
fn uninterrupted_speech_never_overlaps() {
    let s = Studio::new();
    let words = (0..16)
        .map(|i| json!({"text":format!("beat{i}"),"start":i*1000,"end":(i+1)*1000}))
        .collect::<Vec<_>>();
    fs::write(s.path("words.json"), json!({"words":words}).to_string()).unwrap();
    s.run(&["rough", "--words", "words.json"]);
    let edit = s.json("out/rough.json");
    let ids = edit["versions"]["main"].as_array().unwrap();
    assert!(ids.len() > 1);
    for pair in ids.windows(2) {
        assert_eq!(
            edit["scenes"][pair[0].as_str().unwrap()]["end"],
            edit["scenes"][pair[1].as_str().unwrap()]["start"]
        );
    }
}

#[test]
fn slide_and_dual_layers_are_visible_only_on_cue() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"v":["a"]});
    p["captions"] = json!(false);
    p["scenes"]["a"]["title"] = json!("");
    let mut encoder = png::Encoder::new(fs::File::create(s.path("red.png")).unwrap(), 32, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 255].repeat(1024))
        .unwrap();
    assert!(
        Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=64x64:d=2:r=30",
                "-c:v",
                "qtrle",
                "-pix_fmt",
                "argb"
            ])
            .arg(s.path("blue.mov"))
            .status()
            .unwrap()
            .success()
    );
    p["scenes"]["a"]["slide"] =
        json!({"path":"red.png","at":0,"duration":2,"width":0.1,"y":0.5,"direction":"right"});
    p["scenes"]["a"]["layers"] = json!([{"path":"blue.mov","at":0.4,"duration":1.5,"width":0.1,"x":0.2,"y":0.25},{"path":"blue.mov","at":0.4,"duration":1.5,"width":0.1,"x":0.8,"y":0.25,"flip":true,"crop":[0,0,1,1]}]);
    s.save(&p);
    s.build();
    let decoded = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(s.path("out/v.mp4"))
        .args(["-an", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let pixel = |frame: usize, x: usize, y: usize| {
        let offset = ((frame * 360 + y) * 640 + x) * 3;
        &decoded.stdout[offset..offset + 3]
    };
    for (frame, x) in [(15, 144), (30, 320), (45, 496)] {
        let c = pixel(frame, x, 180);
        assert!(
            c[0] > 220 && c[1] < 30,
            "red marker at {x} frame {frame}: {c:?}"
        );
        for layer in [128, 512] {
            assert!(pixel(frame, layer, 90)[2] > 220)
        }
    }
    for frame in [0, 70] {
        assert!(pixel(frame, 128, 90)[2] < 150);
        assert!(pixel(frame, 320, 180)[0] < 220)
    }
}

#[test]
fn multitrack_uses_selected_audio_even_when_default_differs() {
    let s = Studio::new();
    fs::remove_file(s.path("edit.json")).unwrap();
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=30",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=510:sample_rate=48000",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-t",
                "2",
                "-c:a",
                "pcm_s16le",
                "-disposition:a:0",
                "default",
                "-disposition:a:1",
                "0",
                "media/test.mkv"
            ])
            .status()
            .unwrap()
            .success()
    );
    s.fail(&["init", "media/test.mkv", "--audio-track", "0"]);
    s.run(&["init", "media/test.mkv", "--audio-track", "2"]);
    s.run(&["rough", "--apply"]);
    let mut p = s.json("edit.json");
    assert_eq!(p["audio_track"], 2);
    assert!(
        p["scenes"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v["keep"] == true)
    );
    p["size"] = json!([320, 240]);
    s.save(&p);
    s.run(&["player"]);
    s.build();
    let peak = |file: &str| {
        let output = Command::new("ffmpeg")
            .arg("-i")
            .arg(s.path(file))
            .args(["-vn", "-f", "s16le", "-"])
            .output()
            .unwrap();
        assert!(output.status.success());
        output
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b).unsigned_abs())
            .max()
            .unwrap()
    };
    assert!(peak("out/source.mp4") > 1000);
    assert!(peak("out/main.mp4") > 1000);
    p["audio_track"] = json!(1);
    s.save(&p);
    s.run(&["player"]);
    assert_eq!(peak("out/source.mp4"), 0);
    p["audio_track"] = json!(3);
    s.save(&p);
    s.fail(&["plan"]);
}

#[test]
fn spoken_request_survives_skipped_scene_and_recut() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["words"] = json!([
        {"text":"Hello","start":0.1,"end":0.4},
        {"text":"Editor,","start":3.0,"end":3.1},
        {"text":"agent","start":3.2,"end":3.3},
        {"text":"replace","start":3.4,"end":3.5},
        {"text":"background","start":3.6,"end":3.8}
    ]);
    s.save(&p);
    assert!(s.run(&["directions"]).contains("replace background"));
    let notes = s.json("out/directions.json");
    let id = notes.as_object().unwrap().keys().next().unwrap();
    s.run(&[
        "directions",
        id,
        "--status",
        "done",
        "--reason",
        "composite at intro",
    ]);
    s.run(&["rough"]);
    assert_eq!(
        s.json("out/rough.json")["directions"][id]["resolution"],
        "composite at intro"
    );
    s.run(&["script", "question"]);
    assert_eq!(
        fs::read_to_string(s.path("out/question.txt"))
            .unwrap()
            .trim(),
        "Hello"
    );
}

#[test]
fn open_requests_are_told_and_never_block() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["a","body"]});
    let ask = |start: f64, text: &str| json!({"take":"original","start":start,"end":start+0.4,"text":text,"status":"pending","resolution":""});
    p["directions"] = json!({"x-1":ask(8.5,"Zoom in here"),"x-2":ask(3.2,"Add music")});
    s.save(&p);
    let told = |said: &str, music: bool| {
        assert_eq!(
            said.contains("x-2 at 3.20s of original: Add music"),
            music,
            "{said}"
        );
        assert!(
            said.contains(if music {
                "2 spoken requests are still open"
            } else {
                "1 spoken request is still open"
            }),
            "{said}"
        );
    };
    told(&s.run(&["plan"]), true);
    let said = s.run(&["render"]);
    told(&said, true);
    // Scene a lasts 2.85 s, rounded to frames, and body starts at 8 s.
    assert!(
        said.contains("x-1 at 8.50s of original, heard in main at 3.37s: Zoom in here"),
        "{said}"
    );
    let open = s.json("out/report.json")["requests"].clone();
    assert_eq!(open.as_array().unwrap().len(), 2);
    assert_eq!(open[1]["heard"], json!({}));
    assert!(
        fs::read_to_string(s.path("out/review.html"))
            .unwrap()
            .contains("Add music")
    );
    told(&s.run(&["check"]), true);
    s.run(&[
        "directions",
        "x-2",
        "--status",
        "dismissed",
        "--reason",
        "No licence",
    ]);
    told(&s.run(&["render"]), false);
    told(&s.run(&["check"]), false);
    s.run(&[
        "directions",
        "x-1",
        "--status",
        "done",
        "--reason",
        "Zoomed",
    ]);
    assert!(!s.run(&["render"]).contains("still open"));
    assert_eq!(s.json("out/report.json")["requests"], json!([]));
}

#[test]
fn reshoot_preserves_original_and_renders_other_camera() {
    let s = Studio::new();
    let before = s.json("edit.json");
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=320x240:r=30",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=330",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-t",
                "2",
                "media/second.mkv"
            ])
            .status()
            .unwrap()
            .success()
    );
    fs::write(
        s.path("second.json"),
        r#"{"words":[{"text":"Replacement.","start":100,"end":850}]}"#,
    )
    .unwrap();
    s.run(&[
        "take",
        "pickup",
        "media/second.mkv",
        "--from",
        "question",
        "--replace",
        "a..pause",
        "--audio-track",
        "2",
        "--words",
        "second.json",
    ]);
    let p = s.json("edit.json");
    assert_eq!(p["versions"]["question"], before["versions"]["question"]);
    assert_eq!(
        p["versions"]["pickup"],
        json!(["pickup_s001", "body", "end"])
    );
    assert_eq!(p["scenes"]["pickup_s001"]["take"], "pickup");
    s.run(&["script", "pickup"]);
    assert!(
        fs::read_to_string(s.path("out/pickup.txt"))
            .unwrap()
            .starts_with("Replacement. Keep")
    );
    s.run(&["player"]);
    assert!(s.path("out/takes/pickup.mp4").exists());
    let r = s.build();
    assert!(
        r["scenes"]["pickup_s001"]["captions"]
            .to_string()
            .contains("Replacement")
    );
    let pixels = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(s.path("out/pickup.mp4"))
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=1:1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    assert!(pixels.stdout[0] > 200 && pixels.stdout[1] < 35);
    s.run(&["check"]);
    s.fail(&["rough", "--apply"]);
    s.run(&[
        "take",
        "longer",
        "media/second.mkv",
        "--from",
        "pickup",
        "--audio-track",
        "2",
    ]);
    assert_eq!(s.json("edit.json")["versions"]["longer"][3], "longer_s001");
}

#[test]
fn rough_separates_addressed_directions_from_story() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["words"] = json!([
        {"text":"Editor,","start":0.2,"end":0.4},
        {"text":"agent","start":0.5,"end":0.8},
        {"text":"zoom","start":0.9,"end":1.1},
        {"text":"in.","start":1.2,"end":1.4},
        {"text":"End","start":1.5,"end":1.6},
        {"text":"direction.","start":1.7,"end":1.9},
        {"text":"Welcome!","start":8.1,"end":8.4}
    ]);
    s.save(&p);
    s.run(&["rough", "--apply"]);
    let rough = s.json("edit.json");
    let scenes = rough["scenes"].as_object().unwrap();
    assert!(
        scenes
            .values()
            .any(|s| s["reason"] == "spoken direction" && s["keep"] == false)
    );
    s.run(&["script", "main"]);
    assert_eq!(
        fs::read_to_string(s.path("out/main.txt")).unwrap().trim(),
        "Welcome!"
    );
}

#[test]
fn repeats_review_kept_words_and_persist_local_exceptions() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"short":["a","pause","body","end"]});
    p["words"] = json!([
        {"text":"5","start":0.1,"end":0.2},{"text":".5","start":0.2,"end":0.4},
        {"text":"WHERE,","start":2.4,"end":2.7},
        {"text":"omitted","start":3.0,"end":3.2},
        {"text":"where","start":8.1,"end":8.3},
        {"text":"now","start":8.35,"end":8.5},
        {"text":"very","start":8.6,"end":8.8},
        {"text":"very","start":8.9,"end":9.0},
        {"text":"very","start":9.1,"end":9.3},
        {"text":"good","start":9.4,"end":9.6},
        {"text":"We","start":12.1,"end":12.2},
        {"text":"can","start":12.3,"end":12.4},
        {"text":"uh","start":12.5,"end":12.6},
        {"text":"we","start":12.7,"end":12.8},
        {"text":"can","start":12.9,"end":13.0}
    ]);
    s.save(&p);
    s.fail(&["repeats", "--strict"]);
    let hits = s.json(".cutlet/repeats.json");
    assert_eq!(hits.as_array().unwrap().len(), 3);
    assert_eq!(hits[0]["retry_scene"], "body");
    assert_eq!(hits[1]["retry_source_start"], 9.1);
    assert_eq!(hits[2]["phrase"], "We can");
    let key = hits[1]["key"].as_str().unwrap();
    s.fail(&["repeats", key, "--decision", "intentional"]);
    s.run(&[
        "repeats",
        key,
        "--decision",
        "intentional",
        "--reason",
        "Emphasis",
    ]);
    let mut p = s.json("edit.json");
    p["scenes"]["a"]["start"] = json!(0.5);
    s.save(&p);
    assert!(s.run(&["repeats"]).contains("2 pending"));
    let updated = s.json(".cutlet/repeats.json");
    assert_eq!(updated[1]["decision"], "intentional");
    assert_ne!(updated[1]["at"], hits[1]["at"]);
    s.run(&["repeats", key, "--decision", "pending"]);
    p["scenes"]["body"]["keep"] = json!(false);
    s.save(&p);
    s.fail(&["repeats", key, "--decision", "pending"]);
    assert!(s.run(&["repeats"]).contains("1 pending of 1"));
}

#[test]
fn repeat_decisions_stay_with_the_editor() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["a"]});
    p["words"] = json!([{"text":"I","start":0.4,"end":0.6},{"text":"i","start":0.7,"end":0.85}]);
    s.save(&p);
    let r = s.build();
    let v = &r["versions"]["main"];
    assert!(v.get("repeats").is_none());
    let hits = s.json(".cutlet/repeats.json");
    let f = &hits[0];
    let html = fs::read_to_string(s.path("out/review.html")).unwrap();
    assert!(!html.contains("Possible retries") && !html.contains(f["key"].as_str().unwrap()));
    let wav = s.path(".cutlet").join(f["preview"].as_str().unwrap());
    assert!(fs::metadata(wav).unwrap().len() > 16000);
    let note = json!({"version":"main","id":"a","at":0.4,"sceneTime":0.4,"sha256":v["sha256"],"repeat_id":f["key"],"text":"First vowel overlaps","decision":"unavoidable"});
    fs::write(s.path("notes.json"), json!([note]).to_string()).unwrap();
    s.fail(&["notes", "notes.json"]);
    s.run(&[
        "repeats",
        f["key"].as_str().unwrap(),
        "--decision",
        "unavoidable",
        "--reason",
        "First vowel overlaps",
    ]);
    assert_eq!(s.json("edit.json")["notes"], json!([]));
    assert!(!s.path("out/repeats.html").exists());
    s.run(&["repeats", "--strict"]);
    assert_eq!(s.json(".cutlet/repeats.json")[0]["decision"], "unavoidable");
    p["words"] = json!([]);
    s.save(&p);
    s.fail(&["repeats", "--strict"]);
}

#[test]
fn finished_mix_ducks_and_retargets_without_remaking_scenes() {
    let s = Studio::new();
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=640x360:r=30:d=4",
                "-f",
                "lavfi",
                "-i",
                "sine=f=400:d=4,volume=enable='gt(t,1.5)':volume=0",
                "-f",
                "lavfi",
                "-i",
                "sine=f=1000:d=1",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c:a",
                "pcm_s16le",
                "voice.mov",
                "-map",
                "2:a",
                "bed.wav"
            ])
            .status()
            .unwrap()
            .success()
    );
    let mut p = s.json("edit.json");
    p["words"] = json!([]);
    p["source"] = json!("voice.mov");
    p["versions"] = json!({"main":["a"]});
    p["scenes"] = json!({"a":{"start":0,"end":4,"zoom":1,"keep":true,"gain":0,"title":"","text":"","intent":"","reason":""}});
    s.save(&p);
    let old = s.build();
    let check = |r: &Value, lufs: f64, peak: f64| {
        let v = &r["versions"]["main"];
        assert!((v["lufs"].as_str().unwrap().parse::<f64>().unwrap() - lufs).abs() < 1.);
        assert!(v["true_peak"].as_str().unwrap().parse::<f64>().unwrap() <= peak);
    };
    check(&old, -14., -1.);
    let v = &old["versions"]["main"];
    assert!(v.get("warnings").is_none());
    assert!(
        v["info"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("mono peak below"))
    );
    assert!(s.run(&["render"]).contains("main info:"));
    p["bed"] = json!({"path":"bed.wav","gain":-12});
    p["sound"] = json!({"lufs":-19,"true_peak":-3});
    s.save(&p);
    let new = s.build();
    check(&new, -19., -3.);
    assert_eq!(old["scenes"], new["scenes"]);
    let data = Command::new("ffmpeg")
        .arg("-i")
        .arg(s.path("out/main.mp4"))
        .args(["-vn", "-ar", "8000", "-ac", "1", "-f", "f32le", "-"])
        .output()
        .unwrap()
        .stdout;
    let tone = |start: usize| {
        let mut re = 0.;
        let mut im = 0.;
        for (i, b) in data.as_chunks::<4>().0[start..start + 3200]
            .iter()
            .enumerate()
        {
            let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
            re += cos * f32::from_le_bytes(*b) as f64;
            im += sin * f32::from_le_bytes(*b) as f64;
        }
        re.hypot(im)
    };
    assert!(tone(26000) > tone(6400) * 2.);
}

fn screen_fixture(s: &Studio) -> Value {
    assert!(Command::new("ffmpeg").current_dir(s.0.path()).args([
        "-loglevel","error","-f","lavfi","-i",
        "color=blue:s=640x360:r=30:d=5,drawbox=x=440:y=140:w=80:h=80:c=red:t=fill:enable='gte(t,1.2)',drawbox=c=green:t=fill:enable='gte(t,3)'",
        "-f","lavfi","-i","sine=d=5","screen.mp4"]).status().unwrap().success());
    let mut p = s.json("edit.json");
    p["words"] = json!([]);
    p["versions"] = json!({"main":["a"]});
    p["scenes"] = json!({"a":{"start":0,"end":2,"zoom":1,"keep":true,"gain":0,"title":"","text":"","intent":"","reason":"",
        "moves":[{"at":1,"zoom":2,"target":[0.75,0.5]}],
        "broll":{"path":"screen.mp4","speed":2}}});
    p
}
fn center(s: &Studio, t: &str) -> [u8; 3] {
    let o = Command::new("ffmpeg")
        .args(["-ss", t, "-i"])
        .arg(s.path("out/main.mp4"))
        .args([
            "-frames:v",
            "1",
            "-vf",
            "crop=2:2",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    o.stdout[..3].try_into().unwrap()
}
#[test]
fn screen_activity_and_motion() {
    let s = Studio::new();
    let mut p = screen_fixture(&s);
    s.run(&["activity", "screen.mp4"]);
    let events = s.json("out/events.json");
    let events = events.as_array().unwrap();
    assert!(events.iter().any(|e| e["kind"] == "idle"));
    assert!(events.iter().any(|e| e["kind"] == "page" && e["at"] == 3.));
    let region = events.iter().find(|e| e["kind"] == "region").unwrap();
    assert_eq!(region["at"], 1.2);
    p["scenes"]["a"]["moves"][0]["target"] = region["box"].clone();
    s.save(&p);
    let v = s.build();
    assert_eq!(v["versions"]["main"]["frames"], 60);
    assert!(center(&s, "0.25")[2] > 200);
    assert!(center(&s, "1.1")[0] > 200);
    assert!(center(&s, "1.7")[1] > 100);
    p["source"] = json!("screen.mp4");
    p["scenes"]["a"]["broll"] = Value::Null;
    s.save(&p);
    assert_ne!(s.build()["scenes"]["a"]["key"], v["scenes"]["a"]["key"]);
    assert!(center(&s, "1.1")[2] > 200);
    assert!(center(&s, "1.7")[0] > 200);
    p["scenes"]["a"]["speed"] = json!(2);
    s.save(&p);
    assert!(s.fail(&["plan"]).contains("only inside broll"));
}

/// Follow a square through a rendered move and compare every frame with the eased path.
#[test]
fn zoom_moves_glide_between_pixels() {
    let s = Studio::new();
    // A still picture, so everything that moves in the render is the camera move.
    let (at, side) = ([400., 300.], 80.);
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!(
                "color=0x505050:s=1280x720:r=30:d=4,drawbox=x={}:y={}:w={side}:h={side}:c=white:t=fill",
                at[0], at[1]
            ))
            .args(["-f", "lavfi", "-i", "sine=d=4", "-preset", "ultrafast", "still.mp4"])
            .status()
            .unwrap()
            .success()
    );
    let [w, h] = [640usize, 360];
    let mut p = screen_fixture(&s);
    p["size"] = json!([w, h]);
    p["source"] = json!("still.mp4");
    let broll = json!({"path":"still.mp4","speed":2.5});
    let cases = [
        (
            "slow",
            1.04,
            1.6_f64,
            1.12,
            json!([0.485, 0.4]),
            Value::Null,
        ),
        (
            "fast",
            1.,
            0.6,
            1.8,
            json!([0.3, 0.4, 0.1, 0.2]),
            Value::Null,
        ),
        (
            "insert",
            1.,
            1.2,
            1.3,
            json!([0.4, 0.45]),
            json!({"path":"still.mp4"}),
        ),
        ("retimed", 1.1, 1.2, 1.4, json!([0.2, 0.3, 0.3, 0.2]), broll),
    ];
    let mut scenes = serde_json::Map::new();
    for (id, zoom, until, to, target, broll) in &cases {
        let mut scene = p["scenes"]["a"].clone();
        scene["end"] = json!(until + 0.2);
        scene["zoom"] = json!(zoom);
        scene["moves"] = json!([{"at":until,"zoom":to,"target":target}]);
        scene["broll"] = broll.clone();
        scenes.insert(id.to_string(), scene);
    }
    p["versions"] = json!({"main":cases.each_ref().map(|c| c.0)});
    p["scenes"] = Value::Object(scenes);
    s.save(&p);
    s.build();
    let video = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(s.path("out/main.mp4"))
        .args(["-pix_fmt", "gray", "-f", "rawvideo", "-"])
        .output()
        .unwrap()
        .stdout;
    let mut frames = video.chunks_exact(w * h);
    for (id, zoom, until, to, target, _) in &cases {
        let v = target.as_array().unwrap();
        let v = v.iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
        let target = match v[..] {
            [x, y] => [x, y],
            [x, y, w, h] => [x + w / 2., y + h / 2.],
            _ => unreachable!(),
        };
        let (mut last, mut jump, mut worst) = ([0.; 2], 0_f64, 0_f64);
        for n in 0..((until + 0.2) * 30_f64).round() as usize {
            let (mut sum, mut seen) = (0., [0.; 2]);
            for (i, v) in frames.next().unwrap().iter().enumerate() {
                let v = v.saturating_sub(110) as f64;
                sum += v;
                seen[0] += v * ((i % w) as f64 + 0.5);
                seen[1] += v * ((i / w) as f64 + 0.5);
            }
            let done = (n as f64 / 30. / until).min(1.);
            let ease = (1. - (std::f64::consts::PI * done).cos()) / 2.;
            let z = zoom + (to - zoom) * ease;
            let off = [0, 1].map(|i| {
                let (out, full) = ([w, h][i] as f64, [1280., 720.][i]);
                let middle = 0.5 + (target[i] - 0.5) * ease;
                let edge = (out * z * middle - out / 2.).clamp(0., out * (z - 1.));
                seen[i] / sum - ((at[i] + side / 2.) / full * out * z - edge)
            });
            for i in 0..2 {
                worst = worst.max(off[i].abs());
                if n > 0 {
                    jump = jump.max((off[i] - last[i]).abs());
                }
            }
            last = off;
        }
        assert!(jump < 0.15, "{id}: a frame jumps {jump:.2} px off its step");
        assert!(worst < 0.2, "{id}: a frame is {worst:.2} px off the path");
    }
    assert!(frames.next().is_none());
}

#[test]
fn timed_covers_follow_retimed_zoom_and_camera() {
    let s = Studio::new();
    let mut p = screen_fixture(&s);
    p["scenes"]["a"]["redact"] = json!([{"at":0.8,"until":1.3,"box":[0.68,0.35,0.15,0.3]}]);
    s.save(&p);
    s.build();
    assert!(center(&s, "1.1").iter().all(|v| *v < 10));
    assert!(center(&s, "1.4")[0] > 200);
    p["source"] = json!("screen.mp4");
    p["scenes"]["a"]["broll"] = Value::Null;
    p["scenes"]["a"]["redact"][0]["until"] = json!(1.6);
    s.save(&p);
    s.build();
    assert!(center(&s, "1.4").iter().all(|v| *v < 10));
    assert!(center(&s, "1.7")[0] > 200);
}

#[test]
fn privacy_checks_master_masks_and_fails_closed() {
    let s = Studio::new();
    let mut p = screen_fixture(&s);
    // Make a synthetic screen clip with legible contact text.
    let fake = "demo@example.org";
    p["scenes"]["a"]["title"] = json!(fake);
    p["scenes"]["a"]["end"] = json!(0.5);
    p["scenes"]["a"]["moves"] = json!([]);
    s.save(&p);
    s.build();
    fs::copy(s.path("out/main.mp4"), s.path("contact.mp4")).unwrap();
    p["scenes"]["a"]["title"] = json!("");
    p["scenes"]["a"]["broll"] = json!({"path":"contact.mp4"});
    s.save(&p);
    s.build();
    let log = s.run(&["privacy"]);
    assert!(log.contains("email") && !log.contains(fake), "{log}");
    let audit = s.json(".cutlet/privacy.json");
    assert!(!audit.to_string().contains(fake));
    assert!(s.fail(&["release"]).contains("unresolved privacy"));
    s.fail(&["privacy", "--allow", "main/0", "--reason", "sample"]);
    s.fail(&["privacy", "--allow", "main/0", "--user-approved"]);
    for i in 0..audit["versions"]["main"]["scan"]["findings"]
        .as_array()
        .unwrap()
        .len()
    {
        s.run(&[
            "privacy",
            "--allow",
            &format!("main/{i}"),
            "--reason",
            "fictional contact",
            "--user-approved",
        ]);
    }
    assert!(s.fail(&["release"]).contains("Review the masters"));
    fs::write(s.path("out/main.mp4"), "bad").unwrap();
    s.fail(&["privacy"]);
    assert!(s.fail(&["release"]).contains("run cutlet privacy"));
    p["scenes"]["a"]["redact"] = json!([{"at":0,"until":0.5,"box":[0.1,0.02,0.8,0.27]}]);
    s.save(&p);
    s.build();
    assert!(s.run(&["privacy"]).contains("0 masked findings"));
}

#[test]
fn standalone_fillers_are_private_and_advisory() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["a"]});
    p["words"] = json!([{"text":"Um,","start":0.3,"end":0.6},{"text":"yes","start":0.8,"end":1.1},{"text":"uh","start":1.4,"end":1.7}]);
    s.save(&p);
    let report = s.build();
    let hits = s.json(".cutlet/repeats.json");
    assert_eq!(hits.as_array().unwrap().len(), 2);
    let key = hits[0]["key"].as_str().unwrap();
    assert_eq!(hits[0]["kind"], "filler");
    assert_ne!(hits[0]["key"], hits[1]["key"]);
    assert!(hits[0]["preview"].is_string());
    assert!(!report.to_string().contains(key));
    assert!(
        !fs::read_to_string(s.path("out/review.html"))
            .unwrap()
            .contains(key)
    );
    s.run(&["repeats", "--strict"]);
    s.run(&[
        "repeats",
        key,
        "--decision",
        "intentional",
        "--reason",
        "Natural pause",
    ]);
    assert_eq!(s.json("edit.json")["notes"], json!([]));
    assert_eq!(s.json(".cutlet/repeats.json")[1]["decision"], "pending");
}

#[test]
fn check_finished_words_with_local_model() {
    // Keep the normal test run independent of large model downloads.
    let Ok(model) = std::env::var("CUTLET_TEST_WHISPER") else {
        return;
    };
    let s = Studio::new();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["a"]});
    p["words"] = json!([{"text":"Unrelated","start":0.1,"end":0.5},{"text":"captions","start":0.6,"end":1.0}]);
    s.save(&p);
    let report = s.build();
    s.run(&["check-words", "--model", &model]);
    let audit = s.json(".cutlet/words.json");
    let v = &audit["versions"]["main"];
    assert_eq!(v["sha256"], report["versions"]["main"]["sha256"]);
    assert!(v["heard"].as_u64().unwrap() > 0);
    assert!(!v["differences"].as_array().unwrap().is_empty());
    assert!(report["versions"]["main"].get("differences").is_none());
    fs::write(s.path("out/main.mp4"), "corrupt").unwrap();
    s.fail(&["check-words"]);
    assert!(!s.path(".cutlet/words.json").exists());
}

fn assert_bt709(path: PathBuf) {
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    let metadata: Value = serde_json::from_slice(&probe.stdout).unwrap();
    for key in ["color_space", "color_primaries", "color_transfer"] {
        assert_eq!(metadata["streams"][0][key], "bt709", "{key}");
    }
}
#[test]
fn hdr_is_converted_for_camera_proxy_broll_and_layer() {
    let s = Studio::new();
    let mut p = screen_fixture(&s);
    p["scenes"]["a"]["moves"] = json!([]);
    p["scenes"]["a"]["broll"] = Value::Null;
    p["scenes"]["a"]["end"] = json!(1);
    for (name, trc) in [("hlg", "arib-std-b67"), ("pq", "smpte2084")] {
        assert!(
            Command::new("ffmpeg")
                .current_dir(s.0.path())
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=0xaaaaaa:s=640x360:r=30:d=1",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=d=1",
                    "-pix_fmt",
                    "yuv420p10le",
                    "-c:v",
                    "libx264",
                    "-vf",
                    &format!(
                        "setparams=color_primaries=bt2020:color_trc={trc}:colorspace=bt2020nc"
                    ),
                    "-color_primaries",
                    "bt2020",
                    "-colorspace",
                    "bt2020nc",
                    "-color_trc",
                    trc,
                    &format!("{name}.mp4")
                ])
                .status()
                .unwrap()
                .success()
        );
    }
    p["source"] = json!("hlg.mp4");
    s.save(&p);
    s.build();
    assert_bt709(s.path("out/main.mp4"));
    let hlg = center(&s, "0.5");
    assert!(hlg[0].abs_diff(170) > 8, "{hlg:?}");
    s.run(&["player"]);
    assert_bt709(s.path("out/source.mp4"));
    p["source"] = json!("screen.mp4");
    p["scenes"]["a"]["broll"] = json!({"path":"pq.mp4"});
    s.save(&p);
    s.build();
    let pq = center(&s, "0.5");
    assert!(
        pq[0].abs_diff(170) > 8 && pq[0].abs_diff(hlg[0]) > 8,
        "{pq:?} {hlg:?}"
    );
    assert_bt709(s.path("out/main.mp4"));
    p["scenes"]["a"]["layers"] =
        json!([{"path":"hlg.mp4","at":0,"duration":1,"x":0.5,"y":0.5,"width":0.5}]);
    s.save(&p);
    s.build();
    assert!(center(&s, "0.5")[0].abs_diff(hlg[0]) < 5);
}

fn alpha_layer(s: &Studio) -> Value {
    let mut p = screen_fixture(s);
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=64x64:r=30:d=1,format=rgba,geq=r=255:g=0:b=0:a='255*between(X,16,47)'",
                "-c:v",
                "qtrle",
                "-pix_fmt",
                "argb",
                "person.mov"
            ])
            .status()
            .unwrap()
            .success()
    );
    p["scenes"]["a"]["moves"] = json!([]);
    p["scenes"]["a"]["layers"] =
        json!([{"path":"person.mov","at":0.2,"duration":0.5,"width":0.1,"x":0.5,"y":328./360.}]);
    p
}
#[test]
fn slices_use_visible_output_pixels_and_master_times() {
    let s = Studio::new();
    let mut p = alpha_layer(&s);
    s.save(&p);
    let report = s.build();
    let v = &report["versions"]["main"];
    let edges = v["slices"].as_array().unwrap();
    assert_eq!(edges.len(), 1, "{edges:?}");
    assert_eq!(edges[0]["edge"], "top");
    assert_eq!(edges[0]["frames"], 15);
    assert_eq!(edges[0]["longest_px"], 32);
    assert_eq!(edges[0]["frame_ranges"], json!([[6, 21]]));
    assert!(v["info"].to_string().contains("longest slice 32 px"));
    let l = &mut p["scenes"]["a"]["layers"][0];
    l["crop"] = json!([0.5, 0, 0.5, 1]);
    l["flip"] = json!(true);
    l["width"] = json!(0.1);
    l["y"] = json!(0.5);
    l["x"] = json!(0.0);
    s.save(&p);
    let r = s.build();
    let edges = r["versions"]["main"]["slices"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|e| e["edge"] == "right" && e["longest_px"] == 128),
        "{edges:?}"
    );
    assert!(!edges.iter().any(|e| e["edge"] == "left"));
}

#[test]
fn outline_tracks_alpha_in_output_pixels() {
    let s = Studio::new();
    let mut p = alpha_layer(&s);
    p["scenes"]["a"]["layers"][0]["y"] = json!(0.5);
    s.save(&p);
    let old = s.build();
    let rgb = || {
        let o = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", "0.4", "-i"])
            .arg(s.path("out/main.mp4"))
            .args(["-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        assert!(o.status.success());
        o.stdout
    };
    let before = rgb();
    p["scenes"]["a"]["layers"][0]["outline"] = json!({"width":8,"color":"#00ff00"});
    s.save(&p);
    let new = s.build();
    assert_ne!(old["scenes"]["a"]["key"], new["scenes"]["a"]["key"]);
    assert_eq!(
        old["versions"]["main"]["slices"],
        new["versions"]["main"]["slices"]
    );
    let after = rgb();
    let pixel = |data: &[u8], x: usize, y: usize, c: usize| data[(y * 640 + x) * 3 + c];
    assert!(pixel(&before, 300, 180, 2) > 200);
    assert!(pixel(&after, 300, 180, 1) > 200);
    assert!(pixel(&after, 292, 180, 2) > 200);
    assert!(pixel(&after, 320, 180, 0) > 200);
    assert!(pixel(&after, 320, 144, 1) > 200);
    p["scenes"]["a"]["layers"][0]["outline"]["color"] = json!("green");
    s.save(&p);
    assert!(s.fail(&["plan"]).contains("#RRGGBB"));
}

fn page_browser() -> bool {
    if [
        "chromium-browser",
        "chromium",
        "google-chrome",
        "google-chrome-stable",
    ]
    .iter()
    .any(|bin| {
        Command::new(bin)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }) {
        return true;
    }
    use std::io::Write;
    writeln!(
        std::io::stderr(),
        "SKIPPED HTML layer test: Chromium or Chrome missing"
    )
    .unwrap();
    false
}

#[test]
fn pages_seek_composite_and_cache() {
    if !page_browser() {
        return;
    }
    let s = Studio::new();
    let mut p = screen_fixture(&s);
    p["scenes"]["a"]["moves"] = json!([]);
    p["scenes"]["a"]["end"] = json!(1);
    p["words"] = json!([{"text":"demo","start":0.3,"end":0.45}]);
    p["captions"] = json!(false);
    for name in ["css", "js"] {
        fs::create_dir_all(s.path(&format!("pages/{name}"))).unwrap();
    }
    fs::write(
        s.path("pages/css/index.html"),
        r#"<link rel=stylesheet href="colors.css"><style>
      @keyframes move{from{transform:translateX(0)}to{transform:translateX(300px)}}
      div{position:absolute;left:0;top:0;width:10px;height:48px;animation:move 1s linear both}
      </style><div></div>
      <b style="position:absolute;left:0;top:50px;width:10px;height:20px;background:yellow"></b>
      <script>document.querySelector("b").animate([{transform:"translateX(0px)"},{transform:"translateX(300px)"}],1000)</script>"#,
    )
    .unwrap();
    s.save(&p);
    let css = s.path("pages/css/colors.css");
    fs::write(&css, "div{background:red}").unwrap();
    fs::write(s.path("pages/js/index.html"),r#"<canvas width=640 height=360 style="position:absolute;top:0;left:0"></canvas><script>
      const {width,height,words,props,duration}=window.cutlet;
      if(width!==640||height!==360||duration!==0.5||words[0].text!=='demo'||Math.abs(words[0].start-.1)>1e-6)throw Error();
      window.seek=async t=>{await new Promise(r=>setTimeout(r,2)); const g=document.querySelector('canvas').getContext('2d');
      g.clearRect(0,0,width,height);g.fillStyle=props.color;g.fillRect(Math.round(t*300),100,10,48)}
      </script>"#).unwrap();
    let a = json!({"path":"pages/css/index.html","at":0,"duration":0.5,"width":1,"x":0.5,"y":0.5});
    let mut b = a.clone();
    b["path"] = json!("pages/js/index.html");
    b["at"] = json!(0.2);
    b["props"] = json!({"color":"lime"});
    let mut c = a.clone();
    c["y"] = json!(0.95);
    p["scenes"]["a"]["layers"] = json!([a, b, c]);
    s.save(&p);
    assert!(
        s.run(&["animate", "pages/css/index.html"])
            .contains("render page")
    );
    let log = s.run(&["render"]);
    assert_eq!(log.matches("reuse page").count(), 2, "{log}");
    let decoded = Command::new("ffmpeg")
        .arg("-i")
        .arg(s.path("out/main.mp4"))
        .args(["-an", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .output()
        .unwrap()
        .stdout;
    let rgb = |f: usize, x: usize, y: usize| {
        let k = ((f * 360 + y) * 640 + x) * 3;
        &decoded[k..k + 3]
    };
    for n in [6, 7, 12, 14] {
        assert!(rgb(n, n * 10 + 5, 20)[0] > 190, "css {n}");
        assert!(rgb(n, n * 10 + 5, 60)[1] > 190, "Web Animations {n}");
        assert!(rgb(n, n * 10 + 5, 180)[0] > 190, "reuse {n}");
        assert!(rgb(n, (n - 6) * 10 + 5, 120)[1] > 190, "seek {n}");
        assert!(rgb(n, 400, 80)[2] > 190);
    }
    assert!(rgb(15, 155, 20)[2] > 190);
    assert!(!s.run(&["render"]).contains("render page"));
    let before = s.json("out/report.json");
    s.run(&["privacy"]);
    let log = s.fail(&["release"]);
    let token = log
        .split("cutlet release ")
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    s.run(&["release", token]);
    assert_eq!(
        fs::read_to_string(s.path(&format!("out/approved/{token}/pages/css/colors.css"))).unwrap(),
        "div{background:red}"
    );
    fs::write(css, "div{background:yellow}").unwrap();
    s.fail(&["check"]);
    assert!(s.run(&["render"]).contains("render page pages/css"));
    assert_ne!(
        before["versions"]["main"]["sha256"],
        s.json("out/report.json")["versions"]["main"]["sha256"]
    );
    fs::write(s.path("pages/css/unreferenced"), "other").unwrap();
    assert!(
        s.run(&["animate", "pages/css/index.html"])
            .contains("render page")
    );
}

#[test]
fn pages_block_external_requests_and_fail_on_errors() {
    if !page_browser() {
        return;
    }
    let s = Studio::new();
    let page = "pages/bad/page.html";
    fs::create_dir_all(s.path("pages/bad")).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let network = format!(
        "<script>fetch('http://{}/').catch(()=>{{}})</script>",
        listener.local_addr().unwrap()
    );
    for html in [
        network.as_str(),
        "<script>throw Error('oops')</script>",
        "<img src=missing.png>",
        "<script>window.seek=async()=>{throw Error()}</script>",
        "<link rel=stylesheet href='../outside.css'>",
    ] {
        fs::write(s.path(page), html).unwrap();
        s.fail(&["animate", page, "--duration", "0.1"]);
    }
    assert!(listener.accept().is_err());
    fs::write(s.path(page), "<body style='background:purple'>").unwrap();
    s.run(&["animate", page, "--duration", "0.1"]);
    let opaque = Command::new("ffmpeg")
        .arg("-i")
        .arg(s.path("out/animation.mov"))
        .args([
            "-frames:v",
            "1",
            "-vf",
            "crop=2:2",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(&opaque[..4], &[128, 0, 128, 255]);
    std::os::unix::fs::symlink(s.path("edit.json"), s.path("pages/bad/link")).unwrap();
    s.fail(&["animate", page, "--duration", "0.1"]);
}

#[test]
fn rough_cuts_pauses_that_overlap_word_edges() {
    let s = Studio::new();
    // Tone, silence, tone, silence, tone. The words spill into both silences.
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=320x240:d=9:r=30",
        ])
        .args(["-f", "lavfi", "-i"])
        .arg("aevalsrc='0.3*sin(2*PI*300*t)*(lt(t,1)+between(t,4,4.2)+gt(t,8))':d=9")
        .args(["-shortest", "-c:a", "pcm_s16le"])
        .arg(s.path("media/pauses.mkv"))
        .status()
        .unwrap();
    assert!(made.success());
    let word = |text: &str, start: u32, end: u32| json!({"text":text,"start":start,"end":end});
    let words = json!({"words":[
        word("one", 0, 1400), word("two", 3900, 4300), word("three", 7600, 9000)
    ]});
    fs::write(s.path("words.json"), words.to_string()).unwrap();
    fs::remove_file(s.path("edit.json")).unwrap();
    s.run(&["init", "media/pauses.mkv", "--words", "words.json"]);
    s.run(&["plan"]);
    let edit = s.json("edit.json");
    let spans = |keep: bool| {
        edit["scenes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|v| v["keep"] == keep)
            .map(|v| (v["start"].as_f64().unwrap(), v["end"].as_f64().unwrap()))
            .collect::<Vec<_>>()
    };
    let cut = spans(false);
    assert_eq!(cut.len(), 2, "{cut:?}");
    assert!(
        (cut[0].0 - 1.5).abs() < 0.01 && (cut[0].1 - 3.8).abs() < 0.03,
        "{cut:?}"
    );
    assert!(
        (cut[1].0 - 4.4).abs() < 0.05 && (cut[1].1 - 7.5).abs() < 0.01,
        "{cut:?}"
    );
    for (start, end) in [(0., 1.4), (3.9, 4.3), (7.6, 9.)] {
        assert!(spans(true).iter().any(|k| k.0 <= start && k.1 >= end));
    }
}

#[test]
fn plain_requests_are_directions_and_none_is_never_silent() {
    let s = Studio::new();
    let mut p = s.json("edit.json");
    let say = |text: &str, from: f64| {
        text.split(' ')
            .enumerate()
            .map(|(i, w)| {
                let start = from + i as f64 * 0.1;
                json!({"text":w,"start":start,"end":start + 0.08})
            })
            .collect::<Vec<_>>()
    };
    p["words"] = json!(say("I still like this demo. It has diagrams.", 0.));
    s.save(&p);
    let none = s.run(&["directions"]);
    assert!(none.contains("0 possible directions") && none.contains("Read the whole transcript"));
    let mut words = say(
        "Hello there. Don\u{2019}t make this into a video. Just get some little clips from it.",
        0.,
    );
    words.extend(say("Something else entirely.", 6.));
    p["words"] = json!(words);
    s.save(&p);
    s.run(&["directions"]);
    let notes = s.json("out/directions.json");
    let notes = notes.as_object().unwrap();
    assert_eq!(notes.len(), 1);
    let text = notes.values().next().unwrap()["text"].as_str().unwrap();
    assert!(
        text.starts_with("Don") && text.ends_with("clips from it."),
        "{text}"
    );
}

#[test]
fn clips_pair_camera_and_screen_frame_for_frame() {
    let s = Studio::new();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("color=red:s=640x400:r=25:d=2[a];color=blue:s=640x400:r=25:d=4[b];[a][b]concat")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(s.path("media/screen.mp4"))
        .status()
        .unwrap();
    assert!(made.success());
    let mut p = s.json("edit.json");
    p["screen"] = json!("media/screen.mp4");
    s.save(&p);
    s.run(&["clip", "moment", "1.5", "3.25", "--still", "2.5"]);
    let frames = |file: &str| {
        let out = Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v"])
            .args(["-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"])
            .arg(s.path(file))
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    // 1.75 s is 52.5 frames, rounded to even.
    assert_eq!(frames("out/clips/moment.camera.mp4"), "52");
    assert_eq!(frames("out/clips/moment.screen.mp4"), "52");
    let pixel = |file: &str, at: &str| {
        let out = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", at, "-i"])
            .arg(s.path(file))
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=1:1,format=rgb24",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        out.stdout
    };
    // The screen turns blue at 2 s, half a second into the clip.
    let (before, after) = (
        pixel("out/clips/moment.screen.mp4", "0.4"),
        pixel("out/clips/moment.screen.mp4", "0.6"),
    );
    assert!(before[0] > 200 && before[2] < 60, "{before:?}");
    assert!(after[2] > 200 && after[0] < 60, "{after:?}");
    let still = pixel("out/stills/moment.screen.png", "0");
    assert!(still[2] > 200, "{still:?}");
    assert!(s.path("out/stills/moment.camera.png").exists());

    s.run(&["still", "face", "1", "--only", "camera"]);
    assert!(!s.path("out/stills/face.screen.png").exists());
    s.fail(&["clip", "moment", "3", "2"]);
    s.fail(&["clip", "../moment", "1", "2"]);
    assert!(
        s.fail(&["clip", "late", "5", "7"])
            .contains("screen ends at")
    );
    assert!(!s.path("out/clips/late.camera.mp4").exists());
    s.run(&["rough", "--apply"]);
    assert!(s.json("edit.json")["screen"].is_string());
}

#[test]
fn help_leads_with_video_and_output_can_be_cut_short() {
    let s = Studio::new();
    let help = s.run(&["--help"]);
    assert!(help.contains("storyboard") && !help.contains("stack-lander"));
    assert!(s.run(&["help"]).contains("stack-lander"));
    let mut p = s.json("edit.json");
    // More than a pipe buffer, so the reader is gone before printing ends.
    p["scenes"]["a"]["intent"] = json!("x".repeat(200_000));
    s.save(&p);
    let out = Command::new("sh")
        .args(["-c", &format!("'{BIN}' storyboard | head -c 10")])
        .current_dir(s.0.path())
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 10);
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn private_editor_http() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpStream,
        process::{Child, Stdio},
    };
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let s = Studio::new();
    let mut server = Server(
        Command::new(BIN)
            .arg("serve")
            .current_dir(s.0.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (host, token) = line
        .trim()
        .split_once("http://")
        .unwrap()
        .1
        .split_once('/')
        .unwrap();
    let send = |method: &str, path: &str, headers: &str, body: &str| {
        let mut tcp = TcpStream::connect(host).unwrap();
        // Read the HTML as a single body without HTTP/1.1 chunk framing.
        let protocol = if path == token {
            "HTTP/1.0"
        } else {
            "HTTP/1.1"
        };
        write!(tcp,"{method} /{path} {protocol}\r\nHost: {host}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        let mut response = Vec::new();
        tcp.read_to_end(&mut response).unwrap();
        String::from_utf8_lossy(&response).into_owned()
    };
    assert!(send("GET", "state", "", "").starts_with("HTTP/1.1 403"));
    assert!(send("GET", &format!("{token}../edit.json"), "", "").starts_with("HTTP/1.1 409"));
    let page = send("GET", token, "", "");
    let data: Value = serde_json::from_str(
        page.split_once("id=\"data\">")
            .unwrap()
            .1
            .split_once("</script>")
            .unwrap()
            .0,
    )
    .unwrap();
    let proxy = format!("{token}{}", data[1]["original"]["file"].as_str().unwrap());
    let range = send("GET", &proxy, "Range: bytes=4-7\r\n", "");
    assert!(range.starts_with("HTTP/1.1 206") && range.ends_with("ftyp"));
    let mut draft = data[0].clone();
    draft["base"] = data[2].clone();
    draft["scenes"]["a"]["end"] = json!(2.65);
    let save = format!("{token}save");
    let headers = format!("Origin: http://{host}\r\nContent-Type: application/json\r\n");
    let body = draft.to_string();
    assert!(
        send(
            "POST",
            &save,
            "Origin: http://other\r\nContent-Type: application/json\r\n",
            &body
        )
        .starts_with("HTTP/1.1 403")
    );
    let lock = fs::File::open(s.path(".cutlet/write.lock")).unwrap();
    lock.lock().unwrap();
    assert!(send("POST", &save, &headers, &body).contains("busy"));
    drop(lock);
    let response = send("POST", &save, &headers, &body);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(send("POST", &save, &headers, &body).contains("edit changed"));
    assert_eq!(s.json("edit.json")["scenes"]["a"]["end"], 2.65);
}

const RED: [u8; 3] = [0xc8, 0x3c, 0x28];
const FORMAT: &str = "yuv420p, tv, bt709, bt709, bt709";
fn red(s: &Studio, file: &str, size: &str, args: &[&str]) {
    assert!(
        Command::new("ffmpeg")
            .current_dir(s.0.path())
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!("color=0xC83C28:s={size}:r=30:d=2,format=gbrp"))
            .args(["-f", "lavfi", "-i", "sine=d=2"])
            .args(args)
            .arg(file)
            .status()
            .unwrap()
            .success()
    );
}
/// One second of the test card, then one second of the scene under test.
fn after_card(s: &Studio) -> Value {
    let mut p = screen_fixture(s);
    let mut plain = p["scenes"]["a"].clone();
    plain["moves"] = json!([]);
    plain["broll"] = Value::Null;
    plain["zoom"] = json!(1);
    plain.as_object_mut().unwrap().remove("target");
    plain["start"] = json!(0);
    plain["end"] = json!(1);
    p["scenes"] = json!({"card":plain,"b":plain});
    p["versions"] = json!({"main":["card","b"]});
    p
}

#[test]
fn every_input_becomes_the_same_bt709_picture() {
    let s = Studio::new();
    let mut p = after_card(&s);
    red(&s, "red.jpg", "1280x720", &["-frames:v", "1"]);
    red(&s, "red.png", "1280x720", &["-frames:v", "1"]);
    let looped = Command::new("ffmpeg")
        .current_dir(s.0.path())
        .args(["-loglevel", "error", "-loop", "1", "-i", "red.jpg"])
        .args(["-f", "lavfi", "-i", "sine=d=2", "-t", "2"])
        .args(["-r", "30", "-pix_fmt", "yuvj420p", "jpeg.mp4"])
        .status();
    assert!(looped.unwrap().success());
    // Untagged video as players show it: by size.
    let untagged = |matrix: &str| {
        format!(
            "scale=out_color_matrix={matrix}:out_range=tv,format=yuv420p,setparams=colorspace=unknown:range=unknown"
        )
    };
    red(&s, "hd.mp4", "1280x720", &["-vf", &untagged("bt709")]);
    red(&s, "sd.mp4", "640x360", &["-vf", &untagged("bt601")]);

    let timed = json!({"at":0,"duration":1,"x":0.5,"y":0.5,"width":1});
    let mut cases = vec![];
    for file in ["red.jpg", "red.png"] {
        cases.push((file, "art", json!(file)));
        cases.push((
            file,
            "slide",
            json!({"path":file,"at":0,"duration":1,"width":1,"y":0.5,"direction":"right"}),
        ));
    }
    for file in ["jpeg.mp4", "hd.mp4", "sd.mp4"] {
        cases.push((file, "broll", json!({"path":file})));
        let mut layer = timed.clone();
        layer["path"] = json!(file);
        cases.push((file, "layers", json!([layer])));
    }
    let plain = p["scenes"]["b"].clone();
    for (file, role, value) in cases {
        // Mixed with an ordinary scene, then alone, where nothing else can object.
        p["scenes"]["b"] = plain.clone();
        p["scenes"]["b"][role] = value;
        for order in [json!(["card", "b"]), json!(["b"])] {
            let alone = order.as_array().unwrap().len() == 1;
            p["versions"]["main"] = order;
            s.save(&p);
            s.build();
            assert_bt709(s.path("out/main.mp4"));
            let seen = center(&s, if alone { "0.5" } else { "1.5" });
            assert!(
                seen.iter().zip(RED).all(|(a, b)| a.abs_diff(b) <= 5),
                "{file} as {role} shows {seen:?}, not {RED:?}"
            );
        }
    }
    // The recording itself, its proxy and standalone clips.
    p["scenes"]["b"] = plain;
    p["source"] = json!("jpeg.mp4");
    p["versions"]["main"] = json!(["b"]);
    s.save(&p);
    s.build();
    assert!(
        center(&s, "0.5")
            .iter()
            .zip(RED)
            .all(|(a, b)| a.abs_diff(b) <= 5)
    );
    s.run(&["player"]);
    s.run(&["clip", "jpeg", "0", "1", "--only", "camera"]);
    for file in ["main.mp4", "source.mp4", "clips/jpeg.camera.mp4"] {
        assert_bt709(s.path("out").join(file));
    }
}

#[test]
fn wrong_colour_names_the_scene_and_old_renders_are_refused() {
    use sha2::{Digest, Sha256};
    let s = Studio::new();
    let p = after_card(&s);
    s.save(&p);
    let report = s.build();
    s.run(&["check"]);
    // Stand in for what an older renderer left in the cache, bytes and stamps alike.
    let old = |path: &Path| {
        let made = path.with_extension("old.mov");
        assert!(
            Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(path)
                .args(["-c:a", "copy", "-vf"])
                .arg("scale=out_range=pc:out_color_matrix=bt470bg,format=yuvj420p,setparams=range=pc:colorspace=bt470bg")
                .args(["-pix_fmt", "yuvj420p", "-f", "mov"])
                .arg(&made)
                .status()
                .unwrap()
                .success()
        );
        fs::rename(made, path).unwrap();
        let sha = format!("{:x}", Sha256::digest(fs::read(path).unwrap()));
        fs::write(path.with_extension("sha256"), &sha).unwrap();
        sha
    };
    let master = PathBuf::from(report["versions"]["main"]["master"].as_str().unwrap());
    let sha = old(&master);
    let kept = fs::read_dir(master.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|f| f.to_string_lossy().ends_with(".review.json"))
        .unwrap();
    let mut earlier = report.clone();
    earlier["versions"]["main"]["sha256"] = json!(sha);
    fs::write(&kept, earlier.to_string()).unwrap();
    fs::remove_file(s.path("out/main.mp4")).unwrap();
    let log = s.fail(&["check"]);
    assert!(
        log.contains("render again") && log.contains("scene card"),
        "{log}"
    );

    // Both scenes share a cut, so give b its own before spoiling only that one.
    let mut p = p;
    p["scenes"]["b"]["start"] = json!(0.5);
    p["scenes"]["b"]["end"] = json!(1.5);
    s.save(&p);
    let report = s.build();
    old(Path::new(report["scenes"]["b"]["clip"].as_str().unwrap()));
    let master = PathBuf::from(report["versions"]["main"]["master"].as_str().unwrap());
    fs::remove_file(&master).unwrap();
    let log = s.fail(&["render"]);
    assert!(
        log.contains(&format!("scene b is yuvj420p, pc, bt470bg")),
        "{log}"
    );
    assert!(
        !log.contains("scene card is") && log.contains(FORMAT),
        "{log}"
    );
}

#[test]
fn media_made_in_a_linked_tree_is_kept_checked_and_lands() {
    let s = Studio::new();
    let git = |folder: &Path, args: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(args)
            .current_dir(folder)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?} {done:?}");
    };
    let root = s.0.path().to_owned();
    fs::write(s.path(".gitignore"), "media/\nout/\n.cutlet/\ntree/\n").unwrap();
    let mut p = s.json("edit.json");
    p["versions"] = json!({"main":["a","body"]});
    s.save(&p);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "start"]);
    git(&root, &["worktree", "add", "-q", "tree", "-b", "edit"]);
    let tree = root.join("tree");
    let run = |args: &[&str], expect: bool| {
        let o = Command::new(BIN)
            .args(args)
            .current_dir(&tree)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned();
        assert_eq!(o.status.success(), expect, "{args:?} {log}");
        log
    };
    let picture = |colour: &str, file: &str| {
        fs::create_dir_all(tree.join("media")).unwrap();
        let made = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!("color={colour}:s=64x64"))
            .args(["-frames:v", "1"])
            .arg(tree.join(file))
            .status();
        assert!(made.unwrap().success());
    };

    picture("red", "media/card.png");
    p["scenes"]["a"]["art"] = json!("media/card.png");
    fs::write(tree.join("edit.json"), p.to_string()).unwrap();
    for command in [&["plan"][..], &["render"]] {
        let log = run(command, false);
        assert!(
            log.contains("only in this work tree")
                && log.contains("cutlet keep-media media/card.png"),
            "{log}"
        );
    }
    run(&["keep-media", "media/card.png"], true);
    run(&["render"], true);
    run(&["check"], true);
    // The kept copy counts from now on, not what the session leaves at the path.
    picture("blue", "media/card.png");
    run(&["check"], true);

    // Mistakes: a link, a missing file, a bad entry, a name that is taken.
    std::os::unix::fs::symlink(tree.join("media/card.png"), tree.join("media/link.png")).unwrap();
    assert!(run(&["keep-media", "media/link.png"], false).contains("link"));
    run(&["keep-media", "media/none.png"], false);
    run(&["keep-media", "edit.json"], false);
    let list = fs::read(tree.join("made.json")).unwrap();
    for (entry, says) in [
        (
            json!({"media/card.png":"0".repeat(64)}),
            "no file with that hash",
        ),
        (
            json!({"../card.png":"0".repeat(64)}),
            "expected paths under media/",
        ),
    ] {
        fs::write(tree.join("made.json"), entry.to_string()).unwrap();
        assert!(run(&["plan"], false).contains(says));
    }
    let kept: Value = serde_json::from_slice(&list).unwrap();
    let shared = s.path(".git/cutlet-media");
    let sha = kept["media/card.png"].as_str().unwrap();
    fs::copy(
        shared.join(format!("{sha}.png")),
        shared.join(format!("{sha}.mp4")),
    )
    .unwrap();
    let mut stolen = kept.clone();
    stolen["media/demo.mp4"] = kept["media/card.png"].clone();
    fs::write(tree.join("made.json"), stolen.to_string()).unwrap();
    assert!(run(&["plan"], false).contains("would replace a different file"));
    fs::write(tree.join("made.json"), &list).unwrap();
    fs::copy(tree.join("media/card.png"), tree.join("media/demo.mp4")).unwrap();
    assert!(run(&["plan"], false).contains("media/demo.mp4 would replace a different file"));
    assert!(run(&["keep-media", "media/demo.mp4"], false).contains("would replace"));
    fs::remove_file(tree.join("media/demo.mp4")).unwrap();

    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "-qm", "edit"]);
    git(&root, &["merge", "-q", "--ff-only", "edit"]);
    git(&root, &["worktree", "remove", "--force", "tree"]);
    assert!(!s.path("media/card.png").exists());
    // Same media, so the main checkout reuses what the edit was checked with.
    assert!(!s.run(&["render"]).contains("render a"));
    let shown = center(&s, "0.1");
    assert!(shown[0] > 200 && shown[2] < 60, "{shown:?}");
    // A copy whose bytes changed is not the media that was checked.
    fs::write(shared.join(format!("{sha}.png")), "damaged").unwrap();
    assert!(s.fail(&["check"]).contains("changed since it was kept"));
}
