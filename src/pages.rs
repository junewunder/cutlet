use crate::{
    browser::{self, Files},
    media::*,
    project::*,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
};

pub fn html(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("html") || x.eq_ignore_ascii_case("htm"))
}

fn walk(base: &Path, path: &Path, files: &mut Files) -> Result<()> {
    for item in fs::read_dir(path)? {
        let item = item?;
        let kind = item.file_type()?;
        let path = item.path();
        if kind.is_dir() {
            walk(base, &path, files)?;
        } else {
            ensure!(
                kind.is_file(),
                "page folders may contain only regular files and directories"
            );
            files.insert(
                path.strip_prefix(base)?
                    .to_str()
                    .context("page paths must be UTF-8")?
                    .into(),
                fs::read(path)?,
            );
        }
    }
    Ok(())
}

fn folder(path: &Path) -> Result<Files> {
    ensure!(
        html(path)
            && path.starts_with("pages")
            && path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
        "HTML layers must be relative paths under pages/"
    );
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        ensure!(
            !fs::symlink_metadata(ancestor)
                .context("missing page file")?
                .is_symlink(),
            "symlinks not allowed in page paths"
        );
    }
    ensure!(path.is_file(), "missing HTML page");
    let base = path.parent().unwrap();
    let mut files = Files::new();
    walk(base, base, &mut files)?;
    Ok(files)
}

fn digest(files: &Files) -> String {
    hash(serde_json::to_vec(&files.iter().map(|(k, v)| (k, hash(v))).collect::<Vec<_>>()).unwrap())
}
pub fn fingerprint_page(path: &Path) -> Result<String> {
    Ok(digest(&folder(path)?))
}

pub fn snapshot(p: &Project, dest: &Path, inputs: &Value) -> Result<()> {
    for l in p
        .scenes
        .values()
        .filter(|s| s.keep)
        .flat_map(|s| &s.layers)
        .filter(|l| html(&l.path))
    {
        let files = folder(&l.path)?;
        ensure!(
            inputs[l.path.to_str().unwrap()] == digest(&files),
            "page changed since render"
        );
        for (name, data) in files {
            let path = dest.join(l.path.parent().unwrap()).join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            write(path, data)?;
        }
    }
    Ok(())
}

fn data(size: [u32; 2], duration: f64, words: Vec<Value>, props: &Value) -> Value {
    json!({"width":size[0],"height":size[1],"duration":duration,"fps":30,"words":words,"props":props})
}
fn settings(p: &Project, s: &Scene, l: &Layer) -> Value {
    let begin = s.start + l.at;
    let words = p
        .recording(s)
        .2
        .iter()
        .filter(|w| w.start < s.end && w.end > s.start)
        .map(|w| json!({"text":w.text,"start":w.start-begin,"end":w.end-begin}))
        .collect();
    data(p.size, l.duration, words, &l.props)
}

fn render(page: &Path, data: Value, expected: Option<&Value>) -> Result<PathBuf> {
    let files = folder(page)?;
    let digest = digest(&files);
    ensure!(
        expected.is_none_or(|e| *e == digest),
        "page changed during render"
    );
    let entry = page
        .file_name()
        .unwrap()
        .to_str()
        .context("invalid page name")?;
    let (bin, version) = browser::installed()?;
    let key = hash(
        json!([
            entry,
            digest,
            version,
            data,
            hash(include_str!("browser.rs")),
            hash(include_str!("pages.rs")),
            hash(run(ff().arg("-version"))?)
        ])
        .to_string(),
    );
    let clip = cache()?.join(format!("page-{key}.mov"));
    let made = cached(&clip, |dest| {
        let mut browser = browser::Browser::open(&bin, &files, entry, &data)
            .with_context(|| format!("loading {}", page.display()))?;
        let mut encoder = ff()
            .args([
                "-f",
                "image2pipe",
                "-framerate",
                "30",
                "-c:v",
                "png",
                "-i",
                "pipe:0",
                "-c:v",
                "qtrle",
                "-pix_fmt",
                "argb",
            ])
            .arg(dest)
            .stdin(Stdio::piped())
            .spawn()?;
        let frames = (data["duration"].as_f64().unwrap() * 30.).ceil() as usize;
        let result = (|| -> Result<()> {
            let mut pipe = encoder.stdin.take().unwrap();
            for n in 0..frames {
                pipe.write_all(&browser.frame(n)?)?;
            }
            Ok(())
        })();
        let status = encoder.wait()?;
        result?;
        ensure!(status.success(), "page encoding failed");
        Ok(())
    })?;
    println!(
        "{} page {}",
        if made { "render" } else { "reuse" },
        page.display()
    );
    Ok(clip)
}
pub fn resolve<'a>(
    p: &'a Project,
    inputs: &Value,
    focus: Option<&str>,
) -> Result<Cow<'a, Project>> {
    if !p
        .scenes
        .values()
        .any(|s| s.keep && s.layers.iter().any(|l| html(&l.path)))
    {
        return Ok(Cow::Borrowed(p));
    }
    let mut out = p.clone();
    let mut visible = std::collections::BTreeSet::new();
    for order in p.versions.values() {
        let kept = order
            .iter()
            .filter(|id| p.scenes[*id].keep)
            .collect::<Vec<_>>();
        if let Some(f) = focus {
            if let Some(i) = kept.iter().position(|id| id.as_str() == f) {
                visible.extend(
                    kept[i.saturating_sub(1)..(i + 2).min(kept.len())]
                        .iter()
                        .copied(),
                );
            }
        } else {
            visible.extend(kept);
        }
    }
    for (id, s) in &p.scenes {
        let layers = &mut out.scenes.get_mut(id).unwrap().layers;
        if !visible.contains(id) {
            layers.retain(|l| !html(&l.path));
            continue;
        }
        for l in layers.iter_mut().filter(|l| html(&l.path)) {
            l.path = render(
                &l.path,
                settings(p, s, l),
                Some(&inputs[l.path.to_str().unwrap()]),
            )?;
        }
    }
    Ok(Cow::Owned(out))
}
pub fn animate(
    page: &Path,
    width: Option<u32>,
    height: Option<u32>,
    duration: Option<f64>,
) -> Result<()> {
    let mut config = data([1920, 1080], 3., vec![], &Value::Null);
    if Path::new("edit.json").exists() {
        let p = Project::load()?;
        config = data(p.size, 3., vec![], &Value::Null);
        for s in p.scenes.values().filter(|s| s.keep) {
            if let Some(l) = s.layers.iter().find(|l| l.path == page) {
                ensure!(
                    s.take.as_ref().is_none_or(|id| p.takes.contains_key(id)),
                    "unknown take"
                );
                config = settings(&p, s, l);
                break;
            }
        }
    }
    if let Some(w) = width {
        config["width"] = json!(w);
    }
    if let Some(h) = height {
        config["height"] = json!(h);
    }
    if let Some(d) = duration {
        config["duration"] = json!(d);
    }
    ensure!(
        ["width", "height"]
            .iter()
            .all(|k| (1..=4096).contains(&config[*k].as_u64().unwrap()))
            && config["duration"].as_f64().is_some_and(|d| d >= 1. / 30.),
        "invalid page size or duration"
    );
    let path = render(page, config, None)?;
    fs::create_dir_all("out")?;
    fs::copy(path, "out/animation.mov")?;
    println!(
        "{}",
        Path::new("out/animation.mov").canonicalize()?.display()
    );
    Ok(())
}
