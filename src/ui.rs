use crate::{media::*, project::Project};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn player(p: &Project) -> Result<()> {
    let duration = p.validate()?;
    fs::create_dir_all("out")?;
    let tmp = tempfile::tempdir()?;
    let mut sources = serde_json::Map::new();
    let mut add =
        |name: &str, file: &str, source: &Path, track: usize, duration: f64| -> Result<()> {
            let proxy = Path::new("out").join(file);
            let stamp = proxy.with_extension("sha256");
            ensure!(
                proxy.canonicalize().ok() != Some(source.canonicalize()?),
                "choose a source outside out/"
            );
            let color = crate::color::filter(source, tmp.path(), false)?;
            let sha = format!(
                "{}:{}:{}",
                fingerprint(source)?,
                track,
                hash(include_str!("color.rs"))
            );
            if !proxy.exists() || fs::read_to_string(&stamp).ok() != Some(sha.clone()) {
                run(ff()
                    .arg("-i")
                    .arg(source)
                    .args([
                        "-map",
                        "0:v:0",
                        "-map",
                        &audio_map(track)?,
                        "-vf",
                        &format!("{color}scale='min(iw,960)':-2"),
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
                    .args(crate::color::TAGS.into_iter().filter(|_| !color.is_empty()))
                    .arg(&proxy))?;
                write(&stamp, sha)?;
            }
            let peaks = audio(&proxy, 1)?
                .chunks(320)
                .map(|block| block.iter().map(|x| x.abs()).fold(0f32, f32::max))
                .collect::<Vec<_>>();
            sources.insert(
                name.into(),
                json!({"file":file,"duration":duration,"peaks":peaks}),
            );
            Ok(())
        };
    add("original", "source.mp4", &p.source, p.audio_track, duration)?;
    if !p.takes.is_empty() {
        fs::create_dir_all("out/takes")?;
    }
    for (name, t) in &p.takes {
        add(
            name,
            &format!("takes/{name}.mp4"),
            &t.source,
            t.audio_track,
            crate::media::duration(&probe(&t.source)?)?,
        )?;
    }
    let mut edit: Value = serde_json::from_slice(&fs::read("edit.json")?)?;
    if !p.directions.is_empty() {
        edit["directions"] = json!(p.directions);
    }
    write(
        "out/index.html",
        html(
            include_str!("../web/player.html"),
            include_str!("../web/dist/player.js"),
            &json!([edit, sources]),
        ),
    )?;
    println!("{}", Path::new("out/index.html").canonicalize()?.display());
    Ok(())
}
pub fn screening(path: &Path, report: &Value) -> Result<()> {
    write(
        path,
        html(
            include_str!("../web/review.html"),
            include_str!("../web/dist/review.js"),
            report,
        ),
    )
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
        ensure!(
            n.get("repeat_id").is_none(),
            "editor decisions are not screening notes"
        );
        if !notes.contains(&n) {
            notes.push(n)
        }
    }
    save("edit.json", &edit)
}
