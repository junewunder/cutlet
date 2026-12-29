//! Pictures and sound of one moment in a finished version, for someone who
//! cannot play the video.
use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path};

const PICTURES: usize = 6;

pub fn look(p: &Project, version: &str, start: f64, end: Option<f64>) -> Result<()> {
    // The shared cache has it from any work tree. A render that failed its
    // checks is only in out/.
    let sha = fingerprint("edit.json")?;
    let shared = cache()?.join(format!("{sha}.review.json"));
    let (text, key) = match fs::read(shared) {
        Ok(text) => (text, "master"),
        Err(_) => (
            fs::read("out/report.json").context("no finished video yet, run cutlet render")?,
            "file",
        ),
    };
    let report: Value = serde_json::from_slice(&text)?;
    ensure!(
        report["edit"] == sha,
        "the edit changed since the last render, run cutlet render again"
    );
    let v = &report["versions"][version];
    let timeline = v["timeline"].as_array().context("unknown version")?;
    let master = Path::new(v[key].as_str().context("missing master")?);
    ensure!(
        v["sha256"] == fingerprint(master)?,
        "the finished video changed, run cutlet render again"
    );
    let frames = v["frames"].as_u64().context("missing length")?;
    let length = frames as f64 / 30.;
    let end = end.unwrap_or(start + 2.).min(length);
    ensure!(
        start >= 0. && end - start >= 0.1 && end - start <= 60.,
        "choose 0.1 to 60 seconds of {version}, which lasts {length:.2}s"
    );
    let number = |row: &Value, key: &str| row[key].as_f64().unwrap_or_default();
    let dir = Path::new(".cutlet/look").join(format!("{version}-{start:.2}-{end:.2}"));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let dir = dir.canonicalize()?;

    println!("{version} {start:.2}–{end:.2}s of {length:.2}s");
    let (first, last) = ((start * 30.).round() as u64, (end * 30.).round() as u64 - 1);
    let mut shown = (0..PICTURES as u64)
        .map(|i| first + (last - first) * i / (PICTURES as u64 - 1))
        .collect::<Vec<_>>();
    shown.dedup();
    for n in shown {
        let at = n as f64 / 30.;
        let row = timeline
            .iter()
            .rfind(|r| r["frame"].as_u64().is_some_and(|first| first <= n))
            .context("no scene here")?;
        let id = row["id"].as_str().context("missing scene")?;
        let inside = at - number(row, "at");
        let file = dir.join(format!("{at:.2}s-{id}.jpg"));
        run(ff()
            // Half a frame early, so rounding never picks the next one.
            .args(["-ss", &(at - 1. / 60.).max(0.).to_string(), "-i"])
            .arg(master)
            .args(["-frames:v", "1", "-update", "1", "-q:v", "3"])
            .args(["-vf", "scale='min(iw,1280)':-2"])
            .arg(&file))?;
        ensure!(file.is_file(), "no picture at {at:.2}s");
        println!(
            "{at:.2}s scene {id} +{inside:.2}s, recording {:.2}s  {}",
            p.scenes[id].start + inside,
            file.display()
        );
    }
    for j in v["joins"].as_array().into_iter().flatten() {
        if (start..end).contains(&number(j, "at")) {
            let pair = j["pair"].as_str().unwrap_or_default();
            println!("Cut at {:.2}s, {pair}", number(j, "at"));
        }
    }

    let sound = dir.join("sound.wav");
    run(ff()
        .args(["-ss", &start.to_string(), "-i"])
        .arg(master)
        .args(["-t", &(end - start).to_string(), "-vn"])
        .args(["-c:a", "pcm_s16le"])
        .arg(&sound))?;
    println!("Sound  {}", sound.display());
    let samples = audio(&sound, 1)?;
    let peak = samples.iter().fold(0f32, |m, x| m.max(x.abs()));
    let mean = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    if peak < 0.001 {
        println!("Silent");
    } else {
        println!(
            "Average {:.1} dBFS, peak {:.1} dBFS",
            20. * mean.log10(),
            20. * peak.log10()
        );
    }
    let said = crate::dialogue::intended(p, timeline).unwrap_or_default();
    let said = said
        .iter()
        .filter(|w| w["timed"] == true && (start..end).contains(&number(w, "at")))
        .filter_map(|w| w["text"].as_str())
        .collect::<Vec<_>>();
    if !said.is_empty() {
        println!("Transcript says: {}", said.join(" "));
    }
    Ok(())
}
