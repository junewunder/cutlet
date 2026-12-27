use crate::{media::*, project::Project};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn player(p: &Project) -> Result<()> {
    let duration = p.validate()?;
    fs::create_dir_all("out")?;
    let proxy = Path::new("out/source.mp4");
    ensure!(
        proxy.canonicalize().ok() != Some(p.source.canonicalize()?),
        "choose a source outside out/"
    );
    let sha = fingerprint(&p.source)?;
    if !proxy.exists() || fs::read_to_string("out/source.sha256").ok() != Some(sha.clone()) {
        run(ff()
            .arg("-i")
            .arg(&p.source)
            .args([
                "-vf",
                "scale='min(iw,960)':-2",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-g",
                "15",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart",
            ])
            .arg(proxy))?;
        write("out/source.sha256", sha)?;
    }
    let peaks = audio(proxy)?
        .chunks(320)
        .map(|block| block.iter().map(|x| x.abs()).fold(0f32, f32::max))
        .collect::<Vec<_>>();
    let edit: Value = serde_json::from_slice(&fs::read("edit.json")?)?;
    write(
        "out/index.html",
        html(
            include_str!("../web/player.html"),
            include_str!("../web/dist/player.js"),
            &json!([edit, duration, peaks]),
        ),
    )?;
    println!("{}", Path::new("out/index.html").canonicalize()?.display());
    Ok(())
}
pub fn notes(file: &Path) -> Result<()> {
    let report: Value = serde_json::from_slice(&fs::read("out/report.json")?)?;
    ensure!(
        report["edit"] == fingerprint("edit.json")?,
        "edit changed since screening"
    );
    let mut edit: Value = serde_json::from_slice(&fs::read("edit.json")?)?;
    let notes = edit["notes"].as_array_mut().context("missing notes")?;
    for n in serde_json::from_slice::<Vec<Value>>(&fs::read(file)?)? {
        let v = &report["versions"][n["version"].as_str().context("missing version")?];
        ensure!(
            v["sha256"].is_string() && v["sha256"] == n["sha256"],
            "different cut"
        );
        let at = n["at"].as_f64().context("missing timestamp")?;
        ensure!(
            v["timeline"]
                .as_array()
                .context("missing timeline")?
                .iter()
                .any(|r| {
                    let t = r["at"].as_f64().unwrap_or(-1.);
                    n["id"] == r["id"]
                        && at >= t
                        && at <= t + r["duration"].as_f64().unwrap_or_default()
                }),
            "invalid timestamp"
        );
        if !notes.contains(&n) {
            notes.push(n)
        }
    }
    save("edit.json", &edit)
}
