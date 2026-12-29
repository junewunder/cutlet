use crate::{encode, media::*, project::*, qc};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn key(v: Value) -> String {
    hash(v.to_string())
}
pub fn input_hashes(p: &Project) -> Result<Value> {
    let mut files = std::collections::BTreeSet::from([&p.source]);
    files.extend(p.takes.values().map(|t| &t.source));
    if let Some(b) = &p.bed {
        files.insert(&b.path);
    }
    for scene in p.scenes.values().filter(|s| s.keep) {
        files.extend(scene.art.iter());
        files.extend(scene.layers.iter().map(|l| &l.path));
        files.extend(scene.slide.iter().map(|a| &a.path));
        files.extend(scene.broll.iter().chain(&scene.sfx).map(|a| &a.path));
    }
    let mut hashes = serde_json::Map::new();
    for file in files {
        let sha = if crate::pages::html(file) {
            crate::pages::fingerprint_page(file)?
        } else {
            fingerprint(file)?
        };
        ensure!(
            crate::made::expected(file)?.is_none_or(|kept| kept == sha),
            "{} changed since it was kept. Make it again and run cutlet keep-media",
            file.display()
        );
        hashes.insert(file.to_string_lossy().into_owned(), json!(sha));
    }
    Ok(Value::Object(hashes))
}

pub fn build(p: &Project, focus: Option<&str>) -> Result<Value> {
    let edit_bytes = fs::read("edit.json")?;
    let mut checked = Project::parse(&edit_bytes)?;
    crate::editing::scan(&mut checked);
    ensure!(json!(checked) == json!(p), "edit changed before render");
    let cut = crate::ui::cut(&serde_json::from_slice(&edit_bytes)?);
    p.validate()?;
    let output = match focus {
        Some(id) => {
            ensure!(valid_id(id), "invalid ID");
            PathBuf::from("out/focus").join(id)
        }
        None => PathBuf::from("out"),
    };
    fs::create_dir_all(&output)?;
    let dir = cache()?;
    let face = String::from_utf8(run(Command::new("fc-match").args([
        "-f",
        "%{file}",
        p.font.as_deref().unwrap_or("Noto Sans:bold"),
    ]))?)?;
    let bytes = fs::read(face)?;
    let font_hash = hash(&bytes);
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .map_err(anyhow::Error::msg)?;
    let inputs = input_hashes(p)?;
    let original = p;
    let resolved = crate::pages::resolve(p, &inputs, focus)?;
    let p = resolved.as_ref();
    let colors = crate::color::Plan::new(p)?;
    let base = key(json!([
        colors.key,
        p.size,
        font_hash,
        hash(include_str!("encode.rs")),
        hash(include_str!("color.rs")),
        hash(include_str!("screen.rs")),
        hash(include_str!("project.rs")),
        hash(include_str!("render.rs")),
        hash(run(ff().arg("-version"))?)
    ]));
    let bed = p.bed.as_ref().filter(|_| focus.is_none());
    let mix = if let Some(b) = bed {
        json!([b, inputs[b.path.to_string_lossy().as_ref()]])
    } else {
        Value::Null
    };
    let mut report =
        json!({"edit":hash(&edit_bytes),"cut":cut,"inputs":inputs,"scenes":{},"versions":{}});
    let mut failed = false;
    let mut editor_flags = Vec::new();
    let mut slices = std::collections::BTreeMap::new();
    for (name, order) in &p.versions {
        let active = order
            .iter()
            .filter(|k| p.scenes[*k].keep)
            .collect::<Vec<_>>();
        let ids = if let Some(id) = focus {
            let Some(i) = active.iter().position(|k| k.as_str() == id) else {
                continue;
            };
            &active[i.saturating_sub(1)..(i + 2).min(active.len())]
        } else {
            &active[..]
        };
        let mut clips = Vec::new();
        let mut timeline = vec![];
        let mut joins = vec![];
        let mut total = 0usize;
        for (i, &id) in ids.iter().enumerate() {
            let s = &p.scenes[id];
            if report["scenes"][id].is_null() {
                let mut assets = original.scenes[id]
                    .layers
                    .iter()
                    .map(|l| &inputs[l.path.to_string_lossy().as_ref()])
                    .collect::<Vec<_>>();
                for a in [
                    s.art.as_ref(),
                    s.slide.as_ref().map(|a| &a.path),
                    s.broll.as_ref().map(|a| &a.path),
                    s.sfx.as_ref().map(|a| &a.path),
                ]
                .into_iter()
                .flatten()
                {
                    assets.push(&inputs[a.to_string_lossy().as_ref()])
                }
                let captions = p.cues(s);
                let (source, track, _) = p.recording(s);
                let k = key(json!([
                    inputs[source.to_string_lossy().as_ref()],
                    track,
                    s.layers,
                    base,
                    assets,
                    s.start,
                    s.end,
                    s.gain,
                    s.zoom,
                    s.target,
                    s.moves,
                    s.redact,
                    s.title,
                    s.broll,
                    s.sfx,
                    s.slide,
                    captions
                ]));
                let clip = dir.join(format!("{k}.mov"));
                let made = cached(&clip, |dest| encode::scene(p, s, &font, &colors, dest))?;
                if made && clip.with_extension("frames").exists() {
                    fs::remove_file(clip.with_extension("frames"))?
                }
                if !s.layers.is_empty() {
                    let path = dir.join(format!("{k}-{}.json", hash(include_str!("slices.rs"))));
                    cached(&path, |tmp| save(tmp, &crate::slices::measure(s, p.size)?))?;
                    slices.insert(
                        id.as_str(),
                        serde_json::from_slice::<Vec<crate::slices::Slice>>(&fs::read(path)?)?,
                    );
                }
                println!("{} {id}", if made { "render" } else { "reuse" });
                report["scenes"][id] =
                    json!({"key":k,"clip":clip,"intent":s.intent,"captions":captions});
            }
            clips.push(PathBuf::from(
                report["scenes"][id]["clip"]
                    .as_str()
                    .context("scene path")?,
            ));
            let at = total as f64 / 30.;
            if i > 0 {
                joins.push(json!({"pair":format!("{} → {id}",ids[i-1]),"frame":total,"at":at}))
            }
            timeline.push(json!({"id":id,"at":at,"duration":s.frames()as f64/30.,"frame":total,"frames":s.frames()}));
            total += s.frames();
        }
        let k = key(json!([clips, mix, p.sound()?]));
        let master = dir.join(format!("{k}.mp4"));
        cached(&master, |dest| {
            encode::assemble(&clips, bed, p.sound()?, total, dest)
        })?;
        let local = output.join(format!("{name}.mp4"));
        ensure!(
            local.canonicalize().ok().is_none_or(|path| !inputs
                .as_object()
                .unwrap()
                .keys()
                .any(|input| Path::new(input).canonicalize().ok().as_ref() == Some(&path))),
            "output would overwrite source"
        );
        let temp = tempfile::NamedTempFile::new_in(&output)?;
        fs::copy(&master, temp.path())?;
        temp.persist(&local)?;
        for (i, j) in joins.iter_mut().enumerate() {
            let cut = j["at"].as_f64().unwrap();
            let offset = timeline[i]["duration"].as_f64().unwrap().min(1.25);
            let len = offset + timeline[i + 1]["duration"].as_f64().unwrap().min(1.25);
            let pair = key(json!([k, cut]));
            let window = dir.join(format!("join-{pair}.mp4"));
            cached(&window, |dest| {
                run(ff()
                    .args(["-ss", &(cut - offset).to_string(), "-i"])
                    .arg(&local)
                    .args([
                        "-t",
                        &len.to_string(),
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-c:a",
                        "aac",
                    ])
                    .arg(dest))?;
                Ok(())
            })?;
            j["offset"] = json!(offset);
            j["clip"] = json!(window);
            j["sha256"] = json!(fingerprint(&window)?);
        }
        let mut repeats = if focus.is_none() {
            crate::repeats::scan(p, name, order)
        } else {
            vec![]
        };
        let mut v = qc::inspect(
            &local,
            p,
            total,
            &clips,
            &timeline,
            &mut joins,
            &mut repeats,
        )?;
        v["slices"] = json!([]);
        for row in &timeline {
            let id = row["id"].as_str().unwrap();
            if let Some(edges) = slices.get(id) {
                crate::slices::append(&mut v, id, row["frame"].as_u64().unwrap() as usize, edges);
            }
        }
        editor_flags.extend(repeats);
        v["file"] = json!(local.canonicalize()?);
        v["master"] = json!(master);
        v["sha256"] = json!(fingerprint(&local)?);
        for kind in ["errors", "info"] {
            for msg in v[kind].as_array().unwrap() {
                println!("{name} {kind}: {}", msg.as_str().unwrap_or_default());
                failed |= kind == "errors";
            }
        }
        report["versions"][name] = v;
    }
    ensure!(
        !report["versions"].as_object().unwrap().is_empty(),
        "no active scene with that ID"
    );
    ensure!(
        report["edit"] == fingerprint("edit.json")?,
        "edit changed during render"
    );
    if focus.is_none() {
        fs::create_dir_all(".cutlet")?;
        save(".cutlet/repeats.json", &editor_flags)?;
    }
    report["requests"] = crate::editing::open(p, &report["versions"]);
    save(output.join("report.json"), &report)?;
    crate::ui::screening(&output.join("review.html"), &report)?;
    println!("{}", output.canonicalize()?.join("review.html").display());
    crate::editing::remind(&report["requests"]);
    ensure!(!failed, "QC failed");
    if focus.is_none() {
        save(
            dir.join(format!("{}.review.json", hash(&edit_bytes))),
            &report,
        )?
    }
    Ok(report)
}

pub fn evidence() -> Result<Value> {
    let sha = fingerprint("edit.json")?;
    let mut report: Value = serde_json::from_slice(
        &fs::read(cache()?.join(format!("{sha}.review.json"))).context("render this edit first")?,
    )?;
    ensure!(report["edit"] == sha, "edit changed");
    let mut p = Project::load()?;
    crate::editing::scan(&mut p);
    report["requests"] = crate::editing::open(&p, &report["versions"]);
    ensure!(
        report["inputs"] == input_hashes(&p)?,
        "source assets changed since render"
    );
    for v in report["versions"]
        .as_object()
        .context("invalid report")?
        .values()
    {
        ensure!(
            v["sha256"] == fingerprint(v["master"].as_str().context("missing master")?)?,
            "master changed"
        );
        // A report can outlive the renderer that made it.
        let colours = qc::colours(
            Path::new(v["master"].as_str().unwrap()),
            v["timeline"].as_array().context("missing timeline")?,
        )?;
        ensure!(
            colours.is_empty(),
            "wrong colour format, render again: {}",
            colours.join("; ")
        );
        let local = Path::new(v["file"].as_str().context("missing filename")?);
        if local.is_file() && local.parent() == Path::new("out").canonicalize().ok().as_deref() {
            ensure!(v["sha256"] == fingerprint(local)?, "local master changed");
        }
        for j in v["joins"].as_array().context("missing joins")? {
            ensure!(
                j["sha256"] == fingerprint(j["clip"].as_str().context("missing join clip")?)?,
                "join changed"
            );
        }
    }
    Ok(report)
}
pub fn release(p: &Project, approval: Option<&str>) -> Result<()> {
    let report = build(p, None)?;
    let versions = report["versions"].as_object().unwrap();
    let privacy = crate::privacy::cleared(&report)?;
    let digest = key(json!([
        privacy,
        report["inputs"],
        report["edit"],
        versions.values().map(|v| &v["sha256"]).collect::<Vec<_>>()
    ]));
    let token = &digest[..16];
    ensure!(
        approval == Some(token),
        "Review the masters first. To approve these exact bytes run cutlet release {token}"
    );
    let folder = Path::new("out/approved").join(token);
    fs::create_dir_all(&folder)?;
    for (name, v) in versions {
        let dest = folder.join(format!("{name}.mp4"));
        fs::copy(v["master"].as_str().unwrap(), &dest)?;
        ensure!(v["sha256"] == fingerprint(dest)?, "master changed")
    }
    crate::pages::snapshot(p, &folder, &report["inputs"])?;
    save(folder.join("privacy.json"), &privacy)?;
    save(folder.join("report.json"), &report)?;
    fs::copy("edit.json", folder.join("edit.json"))?;
    println!("{}", folder.canonicalize()?.display());
    Ok(())
}
