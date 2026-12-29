use crate::{media::*, project::Project};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn player(p: &Project) -> Result<()> {
    let page = player_page(p, false)?;
    write("out/index.html", page)?;
    println!("{}", Path::new("out/index.html").canonicalize()?.display());
    Ok(())
}
pub fn player_page(p: &Project, live: bool) -> Result<String> {
    let bytes = fs::read("edit.json")?;
    let mut checked = Project::parse(&bytes)?;
    crate::editing::scan(&mut checked);
    ensure!(json!(checked) == json!(p), "edit changed, reload");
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
            ensure!(
                !proxy.is_symlink() && !stamp.is_symlink(),
                "unsafe proxy path"
            );
            let color = crate::color::filter(source, tmp.path(), false)?;
            let sha = format!(
                "{}:{}:{}",
                fingerprint(source)?,
                track,
                hash(include_str!("color.rs"))
            );
            if !proxy.exists() || fs::read_to_string(&stamp).ok() != Some(sha.clone()) {
                let temp = tempfile::Builder::new().suffix(".mp4").tempfile_in("out")?;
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
                    .args(crate::color::TAGS)
                    .arg(temp.path()))?;
                temp.persist(&proxy)?;
                write(&stamp, sha)?;
            }
            let file = if live {
                format!("{file}?{}", fingerprint(&proxy)?)
            } else {
                file.to_owned()
            };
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
    let edit: Value = serde_json::from_slice(&bytes)?;
    ensure!(bytes == fs::read("edit.json")?, "edit changed, reload");
    Ok(html(
        include_str!("../web/player.html"),
        include_str!("../web/dist/player.js"),
        &json!([edit, sources, hash(bytes), live, p.directions]),
    ))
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

// All checkout-local Cutlet writers take this before reading their base edit.
pub fn lock() -> Result<fs::File> {
    fs::create_dir_all(".cutlet")?;
    let file = fs::File::options()
        .create(true)
        .append(true)
        .open(".cutlet/write.lock")?;
    file.try_lock()
        .context("Cutlet is busy building or saving. Retry when finished")?;
    Ok(file)
}

pub fn cut(edit: &Value) -> String {
    let mut timeline = edit.clone();
    if let Some(notes) = timeline["notes"].as_array_mut() {
        notes.retain(|n| n.get("repeat_id").is_some());
    }
    hash(timeline.to_string())
}

fn commit(base: &[u8], edit: &Value) -> Result<String> {
    use std::io::Write;
    if serde_json::from_slice::<Value>(base)? == *edit {
        return Ok(hash(base));
    }
    let bytes = serde_json::to_vec_pretty(edit)?;
    let mut temp = tempfile::NamedTempFile::new_in(".")?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    fs::create_dir_all(".cutlet/history")?;
    write(format!(".cutlet/history/{}.json", hash(base)), base)?;
    ensure!(
        !Path::new("edit.json").is_symlink() && fs::read("edit.json")? == base,
        "edit changed during save. Export your draft and reload"
    );
    temp.persist("edit.json")?;
    Ok(hash(bytes))
}

// A player draft only controls storyboard fields. Keep paths, effects, transcripts,
// internal decisions and extension fields from the original project.
pub fn apply(draft: &Value) -> Result<String> {
    let base = fs::read("edit.json")?;
    ensure!(
        draft["base"] == hash(&base),
        "edit changed. Export your draft and reload the latest cut"
    );
    let mut edit: Value = serde_json::from_slice(&base)?;
    let mut scenes = serde_json::Map::new();
    for (id, patch) in draft["scenes"].as_object().context("missing scenes")? {
        let mut parent = id.as_str();
        let mut scene = loop {
            if let Some(existing) = edit["scenes"].get(parent) {
                break existing.clone();
            }
            // New waveform ranges start clean. Only splits inherit scene effects.
            if parent
                .strip_prefix("range_")
                .is_some_and(|n| n.parse::<u32>().is_ok())
            {
                let mut fresh = json!({"text":"", "reason":"Waveform selection"});
                if let Some(take) = patch.get("take") {
                    ensure!(
                        take.as_str()
                            .is_some_and(|name| edit["takes"].get(name).is_some()),
                        "unknown take"
                    );
                    fresh["take"] = take.clone();
                }
                break fresh;
            }
            parent = parent.strip_suffix("_2").context("unknown scene")?;
        };
        for field in ["start", "end", "title", "intent", "keep", "gain", "zoom"] {
            // Browsers serialize 1.0 as 1. Preserve the existing representation
            // when a note-only save round-trips a numeric scene field.
            if !scene[field].is_number() || scene[field].as_f64() != patch[field].as_f64() {
                scene[field] = patch[field].clone();
            }
        }
        scenes.insert(id.clone(), scene);
    }
    edit["scenes"] = Value::Object(scenes);
    edit["versions"] = draft["versions"].clone();
    let protected = |n: &&Value| n.get("repeat_id").is_some() || n.get("sha256").is_some();
    let mut originals = edit["notes"]
        .as_array()
        .context("missing notes")?
        .iter()
        .filter(protected);
    let mut notes = vec![];
    for n in draft["notes"].as_array().context("missing notes")? {
        if protected(&n) {
            // Browser numeric round trips can change the representation of offsets.
            // Always take the complete screening or internal record from disk.
            let old = originals
                .next()
                .context("unexpected screening note or editor decision")?;
            ensure!(
                old["sha256"] == n["sha256"]
                    && old["repeat_id"] == n["repeat_id"]
                    && old["id"] == n["id"]
                    && old["text"] == n["text"],
                "screening notes or editor decisions changed"
            );
            notes.push(old.clone());
        } else {
            ensure!(
                edit["notes"].as_array().unwrap().contains(n)
                    || (n["at"].as_f64().is_some_and(|t| t >= 0.)
                        && n["text"].as_str().is_some_and(|s| !s.trim().is_empty())
                        && n["version"]
                            .as_str()
                            .and_then(|v| edit["versions"][v].as_array())
                            .is_some_and(|ids| ids.contains(&n["id"]))),
                "invalid rough note"
            );
            notes.push(n.clone());
        }
    }
    ensure!(
        originals.next().is_none(),
        "missing screening notes or editor decisions"
    );
    edit["notes"] = Value::Array(notes);
    Project::parse(&serde_json::to_vec(&edit)?)?.validate()?;
    commit(&base, &edit)
}

pub fn report(edit: &Value, revision: &str) -> Result<Value> {
    let report: Value =
        serde_json::from_slice(&fs::read("out/report.json").context("run cutlet render first")?)?;
    ensure!(
        report["cut"] == cut(edit) || (report.get("cut").is_none() && report["edit"] == revision),
        "edit changed since screening. Run cutlet render"
    );
    ensure!(
        report["inputs"]
            == crate::render::input_hashes(&Project::parse(&serde_json::to_vec(edit)?)?)?,
        "assets changed since screening. Run cutlet render"
    );
    Ok(report)
}

pub fn notes(file: &Path) -> Result<()> {
    append(&serde_json::from_slice(&fs::read(file)?)?, None).map(drop)
}

pub fn append(batch: &Value, expected: Option<&Value>) -> Result<String> {
    let base = fs::read("edit.json")?;
    let mut edit: Value = serde_json::from_slice(&base)?;
    let report = report(&edit, &hash(&base))?;
    if let Some(expected) = expected {
        ensure!(
            *expected == hash(report.to_string()),
            "screening changed. Reload to see the latest render"
        );
    }
    let notes = edit["notes"].as_array_mut().context("missing notes")?;
    let mut verified = std::collections::HashSet::new();
    for n in batch.as_array().context("expected notes array")? {
        ensure!(
            n.get("cut").is_none_or(|cut| cut == &report["cut"]),
            "different timeline"
        );
        let name = n["version"].as_str().context("missing version")?;
        let v = &report["versions"][name];
        ensure!(
            crate::project::valid_id(name) && v["sha256"].is_string() && v["sha256"] == n["sha256"],
            "different cut"
        );
        if verified.insert(name) {
            ensure!(
                v["sha256"] == fingerprint(format!("out/{name}.mp4"))?,
                "master changed since screening"
            );
        }
        let at = n["at"].as_f64().context("missing timestamp")?;
        let row = v["timeline"]
            .as_array()
            .context("missing timeline")?
            .iter()
            .find(|r| n["id"] == r["id"])
            .context("unknown scene")?;
        let offset = at - row["at"].as_f64().context("missing start")?;
        ensure!(
            offset >= 0.
                && offset <= row["duration"].as_f64().context("missing duration")?
                && n.get("sceneTime")
                    .is_none_or(|t| t.as_f64().is_some_and(|s| (s - offset).abs() < 0.00001)),
            "invalid timestamp"
        );
        ensure!(
            n.get("repeat_id").is_none(),
            "editor decisions are not screening notes"
        );
        ensure!(
            n["text"].as_str().is_some_and(|s| !s.trim().is_empty()),
            "empty note"
        );
        if !notes.contains(n) {
            notes.push(n.clone());
        }
    }
    commit(&base, &edit)
}
