//! Compare the final decoded soundtrack to the words used to construct captions.
use crate::{media::*, project::Project, render};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

pub fn intended(p: &Project, timeline: &[Value]) -> Result<Vec<Value>> {
    let mut words = Vec::new();
    for scene in timeline {
        let id = scene["id"].as_str().context("missing scene")?;
        let s = p.scenes.get(id).context("unknown scene")?;
        let at = scene["at"].as_f64().context("missing scene time")?;
        let transcript = p.recording(s).2;
        if transcript.is_empty() {
            for text in s.text.split_whitespace() {
                words.push(json!({"id":id,"at":at,"text":text,"timed":false}));
            }
        } else {
            for w in transcript
                .iter()
                .filter(|w| w.start >= s.start && w.start < s.end)
            {
                words.push(json!({"id":id,"at":at+w.start-s.start,"text":w.text,"timed":true}));
            }
        }
    }
    ensure!(
        !words.is_empty(),
        "no intended dialogue, provide timed words or scene text"
    );
    Ok(words)
}

pub fn check(p: &Project, model: &str, verbatim: bool) -> Result<()> {
    const FILE: &str = ".cutlet/words.json";
    fs::create_dir_all(".cutlet")?;
    if Path::new(FILE).try_exists()? {
        fs::remove_file(FILE)?;
    }
    let report = render::evidence()?;
    let dir = tempfile::tempdir()?;
    let worker = dir.path().join("transcribe.py");
    fs::write(&worker, include_bytes!("../workers/transcribe.py"))?;
    let mut audit = json!({"edit":report["edit"],"model":model,"verbatim":verbatim,"versions":{}});
    for (name, v) in report["versions"].as_object().context("missing versions")? {
        let expected = intended(p, v["timeline"].as_array().context("missing timeline")?)?;
        let input = dir.path().join("expected.json");
        save(&input, &expected)?;
        let out = dir.path().join(format!("result-{name}.json"));
        let master = v["master"].as_str().context("missing master")?;
        let status = Command::new("uv")
            .arg("run")
            .arg(&worker)
            .arg(master)
            .args(["--model", model])
            .args(verbatim.then_some("--verbatim"))
            .arg("--expected")
            .arg(input)
            .arg("--output")
            .arg(&out)
            .status()?;
        ensure!(status.success(), "master transcription failed");
        ensure!(v["sha256"] == fingerprint(master)?, "master changed");
        let mut result: Value = serde_json::from_slice(&fs::read(out)?)?;
        let count = result["differences"]
            .as_array()
            .context("missing comparison")?
            .len();
        println!("{name}: {count} passages to listen to in .cutlet/words.json");
        result["sha256"] = v["sha256"].clone();
        audit["versions"][name] = result;
    }
    ensure!(audit["edit"] == fingerprint("edit.json")?, "edit changed");
    save(FILE, &audit)
}
