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
    assert_eq!(joins(&old)[1]["clip"], joins(&new)[1]["clip"]);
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
    assert!(s.fail(&["release", code]).contains("Review the masters"));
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
    let r = s.build();
    fs::write(s.path("notes.json"),json!([{"version":"question","id":"a","at":0.25,"sceneTime":0.25,"text":"Trim","sha256":r["versions"]["question"]["sha256"]}]).to_string()).unwrap();
    s.run(&["notes", "notes.json"]);
    assert_eq!(s.json("edit.json")["notes"][0]["text"], "Trim");
    assert!(s.fail(&["notes", "notes.json"]).contains("edit changed"));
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
