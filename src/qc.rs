use crate::media::*;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn db(samples: &[f32]) -> f64 {
    let power =
        samples.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    10. * power.max(1e-14).log10()
}
fn consecutive(items: impl Iterator<Item = bool>, limit: usize) -> bool {
    let mut length = 0;
    for item in items {
        if item {
            length += 1;
            if length >= limit {
                return true;
            }
        } else {
            length = 0
        }
    }
    false
}
fn thumbnails(file: &Path) -> Result<Vec<u8>> {
    run(ff().arg("-i").arg(file).args([
        "-an",
        "-vf",
        "scale=40:24,format=gray",
        "-f",
        "rawvideo",
        "-",
    ]))
}
pub fn loudness(file: &Path) -> Result<Value> {
    let o = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-i"])
        .arg(file)
        .args([
            "-vn",
            "-af",
            "loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json",
            "-f",
            "null",
            "-",
        ])
        .output()?;
    ensure!(o.status.success(), "loudness meter failed");
    let text = String::from_utf8_lossy(&o.stderr);
    let start = text.rfind('{').context("missing loudness")?;
    Ok(serde_json::Deserializer::from_str(&text[start..])
        .into_iter::<Value>()
        .next()
        .context("missing measurement")??)
}

pub fn inspect(
    path: &Path,
    project: &crate::project::Project,
    frames: usize,
    clips: &[PathBuf],
    timeline: &[Value],
    joins: &mut [Value],
    repeats: &mut [crate::repeats::Finding],
) -> Result<Value> {
    let size = project.size;
    let target = project.sound()?;
    let info = probe(path)?;
    let streams = info["streams"].as_array().context("missing streams")?;
    let video = streams
        .iter()
        .find(|v| v["codec_type"] == "video")
        .context("no video")?;
    let sound = streams
        .iter()
        .find(|v| v["codec_type"] == "audio")
        .context("no audio")?;
    let mut errors = Vec::<String>::new();
    let mut warnings = Vec::<String>::new();
    if video["width"] != size[0]
        || video["height"] != size[1]
        || video["nb_frames"]
            .as_str()
            .and_then(|s| s.parse::<usize>().ok())
            != Some(frames)
    {
        errors.push("wrong size or frame count".into())
    }
    if (sound["duration"]
        .as_str()
        .context("missing audio duration")?
        .parse::<f64>()?
        - frames as f64 / 30.)
        .abs()
        > 0.05
    {
        errors.push("audio drift >50ms".into())
    }
    let gray = thumbnails(path)?;
    ensure!(gray.len() == frames * 960, "decoded frame count mismatch");
    for (clip, row) in clips.iter().zip(timeline) {
        let a = row["frame"].as_u64().unwrap() as usize;
        let b = a + row["frames"].as_u64().unwrap() as usize;
        let stamp = clip.with_extension("frames");
        if !stamp.exists() {
            write(&stamp, hash(thumbnails(clip)?))?
        }
        if hash(&gray[a * 960..b * 960]) != fs::read_to_string(stamp)? {
            errors.push(format!(
                "{} at frame {a}: assembled frames differ",
                row["id"]
            ))
        }
    }
    let black = gray
        .as_chunks::<960>()
        .0
        .iter()
        .map(|chunk| chunk.iter().map(|&x| x as usize).sum::<usize>() < 4800)
        .collect::<Vec<_>>();
    if consecutive(black.iter().copied(), 6) {
        errors.push("black for >=200ms".into())
    }
    let delta = gray
        .as_chunks::<960>()
        .0
        .iter()
        .zip(gray[960..].as_chunks::<960>().0.iter())
        .map(|(a, b)| {
            a.iter()
                .zip(b)
                .map(|(&x, &y)| x.abs_diff(y) as u32)
                .sum::<u32>() as f64
                / 960.
        })
        .collect::<Vec<_>>();
    if consecutive(delta.iter().map(|&x| x < 0.12), 45) {
        warnings.push("possible freeze >=1.5s".into())
    }
    for (i, _) in delta
        .windows(2)
        .enumerate()
        .filter(|(_, v)| v[0] > 40. && v[1] > 40.)
        .take(8)
    {
        warnings.push(format!("possible flash at frame {}", i + 1))
    }
    let samples = audio(path, 1)?;
    crate::repeats::previews(&samples, repeats)?;
    let level = db(&samples);
    if level < -43. {
        errors.push("program silent or too quiet".into())
    }
    if samples.iter().filter(|x| x.abs() > 0.999).count() * 10000 > samples.len() {
        errors.push("repeated clipping".into())
    }
    if consecutive(samples.iter().map(|x| x.abs() < 0.001), 32001) {
        warnings.push("quiet interval >2s".into())
    }
    for j in joins.iter_mut() {
        let i = j["frame"].as_u64().unwrap() as usize;
        let n = ((i * 16000 + 15) / 30).min(samples.len());
        let l = db(&samples[n.saturating_sub(4800)..n]);
        let r = db(&samples[n..(n + 4800).min(samples.len())]);
        j["left_db"] = json!(l);
        j["right_db"] = json!(r);
        j["visual_delta"] = json!(delta[i - 1]);
        if l.min(r) < -55. {
            j["quiet_edge"] = json!(true)
        } else if (l - r).abs() > 12. {
            warnings.push(format!("{} level step {l:.1} → {r:.1} dBFS", j["pair"]))
        }
        if black[i - 1] || black[i] {
            warnings.push(format!("{} black edge", j["pair"]))
        }
        if delta[i - 1] < 0.15 {
            warnings.push(format!("{} visually repeated edge", j["pair"]))
        }
    }
    let meter = loudness(path)?;
    let peak = meter["input_tp"].as_str().context("missing peak")?;
    let lufs = meter["input_i"].as_str().context("missing LUFS")?;
    if peak.parse::<f64>()? > target.true_peak {
        errors.push(format!("true peak {peak} dBTP"))
    }
    if (lufs.parse::<f64>()? - target.lufs).abs() > 1. {
        warnings.push(format!(
            "program loudness {lufs} LUFS, target {}",
            target.lufs
        ))
    }
    Ok(
        json!({"target":target,"errors":errors,"warnings":warnings,"lufs":lufs,"true_peak":peak,"frames":frames,"rms_db":level,"joins":joins,"timeline":timeline}),
    )
}

/// Candidate edit points only. A transient can be speech and darkness can be intentional.
pub fn markers(path: &Path, track: usize) -> Result<Value> {
    let sound = audio(path, track)?;
    let envelope = sound
        .as_chunks::<160>()
        .0
        .iter()
        .map(|chunk| db(chunk))
        .collect::<Vec<_>>();
    let mut hits = Vec::new();
    for (i, w) in envelope.windows(21).enumerate() {
        let peak = w[10];
        let floor = w[..9].iter().sum::<f64>() / 9.;
        if peak > -26. && peak - floor > 12. && w.iter().all(|&v| v <= peak) {
            hits.push(json!({"at":(i+10) as f64/100.,"db":peak,"rise_db":peak-floor}));
        }
    }
    let frames = run(ff().arg("-i").arg(path).args([
        "-an",
        "-vf",
        "fps=30,scale=16:9,format=gray",
        "-f",
        "rawvideo",
        "-",
    ]))?;
    let mut dark = vec![];
    let mut first = None;
    for (i, black) in frames
        .as_chunks::<144>()
        .0
        .iter()
        .map(|f| f.iter().map(|&x| x as u32).sum::<u32>() < 144 * 18)
        .chain([false])
        .enumerate()
    {
        if black {
            first.get_or_insert(i);
        } else if let Some(start) = first.take() {
            dark.push(json!({"start":start as f64/30.,"end":i as f64/30.}));
        }
    }
    Ok(json!({"transients":hits,"dark":dark}))
}
