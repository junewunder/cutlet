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
fn spans(items: impl Iterator<Item = bool>, minimum: usize) -> Vec<(usize, usize)> {
    let mut first = None;
    let mut spans = Vec::new();
    for (i, active) in items.chain([false]).enumerate() {
        if active {
            first.get_or_insert(i);
        } else if let Some(start) = first.take()
            && i - start >= minimum
        {
            spans.push((start, i));
        }
    }
    spans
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

/// Say which scenes of a finished master are not in Cutlet's one colour format.
/// Every scene starts on a keyframe, so reading those covers each one.
pub fn colours(path: &Path, timeline: &[Value]) -> Result<Vec<String>> {
    const KEYS: [&str; 5] = [
        "pix_fmt",
        "color_range",
        "color_space",
        "color_primaries",
        "color_transfer",
    ];
    let want = [crate::color::PIXELS, "tv", "bt709", "bt709", "bt709"].join(", ");
    let seen: Value = serde_json::from_slice(&run(Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-skip_frame",
            "nokey",
        ])
        .args(["-show_entries"])
        .arg(format!(
            "stream={0}:frame=best_effort_timestamp_time,{0}",
            KEYS.join(",")
        ))
        .args(["-of", "json"])
        .arg(path))?)?;
    let has = |v: &Value| KEYS.map(|k| v[k].as_str().unwrap_or("unknown")).join(", ");
    let mut wrong = std::collections::BTreeMap::new();
    let mut starts = std::collections::BTreeSet::new();
    for frame in seen["frames"].as_array().context("no decoded frames")? {
        let at = frame["best_effort_timestamp_time"]
            .as_str()
            .context("frame time")?
            .parse::<f64>()?;
        let n = (at * 30.).round() as u64;
        let Some(row) = timeline
            .iter()
            .rev()
            .find(|r| r["frame"].as_u64() <= Some(n))
        else {
            continue;
        };
        let id = row["id"].as_str().context("scene ID")?;
        starts.extend((row["frame"] == n).then_some(id));
        if has(frame) != want {
            wrong.entry(id).or_insert(has(frame));
        }
    }
    let mut errors = vec![];
    let file = has(&seen["streams"][0]);
    if file != want {
        errors.push(format!("the file is tagged {file}, expected {want}"));
    }
    for row in timeline {
        let id = row["id"].as_str().context("scene ID")?;
        if let Some(found) = wrong.get(id) {
            errors.push(format!("scene {id} is {found}, expected {want}"));
        } else if !starts.contains(id) {
            errors.push(format!("scene {id} has no readable first frame"));
        }
    }
    Ok(errors)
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
    let mut measurements = Vec::<String>::new();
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
    errors.extend(colours(path, timeline)?);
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
    if !spans(black.iter().copied(), 6).is_empty() {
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
    for (start, end) in spans(delta.iter().map(|&x| x < 0.12), 45) {
        measurements.push(format!(
            "{:.2}–{:.2}s: mean frame-to-frame luma change below 0.12 for {} frames",
            start as f64 / 30.,
            (end + 1) as f64 / 30.,
            end - start + 1
        ));
    }
    for (i, pair) in delta
        .windows(2)
        .enumerate()
        .filter(|(_, v)| v[0] > 40. && v[1] > 40.)
    {
        measurements.push(format!(
            "Frame {}: mean luma changes {:.1} in, {:.1} out (0–255)",
            i + 1,
            pair[0],
            pair[1]
        ));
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
    for (start, end) in spans(samples.iter().map(|x| x.abs() < 0.001), 32001) {
        measurements.push(format!(
            "{:.2}–{:.2}s: mono peak below −60 dBFS",
            start as f64 / 16000.,
            end as f64 / 16000.
        ));
    }
    for j in joins.iter_mut() {
        let i = j["frame"].as_u64().unwrap() as usize;
        let n = ((i * 16000 + 15) / 30).min(samples.len());
        let l = db(&samples[n.saturating_sub(4800)..n]);
        let r = db(&samples[n..(n + 4800).min(samples.len())]);
        j["left_db"] = json!(l);
        j["right_db"] = json!(r);
        j["visual_delta"] = json!(delta[i - 1]);
        let cut = format!(
            "{:.2}s {}",
            i as f64 / 30.,
            j["pair"].as_str().unwrap_or_default()
        );
        if l.min(r) < -55. {
            j["quiet_edge"] = json!(true)
        } else if (l - r).abs() > 12. {
            measurements.push(format!("{cut}: 300 ms levels {l:.1} → {r:.1} dBFS"))
        }
        if black[i - 1] || black[i] {
            measurements.push(format!(
                "{cut}: mean luma below 5 on {} adjacent frame(s)",
                u8::from(black[i - 1]) + u8::from(black[i])
            ))
        }
        if delta[i - 1] < 0.15 {
            measurements.push(format!(
                "{cut}: mean luma change {:.3} (0–255)",
                delta[i - 1]
            ))
        }
    }
    let meter = loudness(path)?;
    let peak = meter["input_tp"].as_str().context("missing peak")?;
    let lufs = meter["input_i"].as_str().context("missing LUFS")?;
    if peak.parse::<f64>()? > target.true_peak {
        errors.push(format!("true peak {peak} dBTP"))
    }
    if (lufs.parse::<f64>()? - target.lufs).abs() > 1. {
        measurements.push(format!(
            "program loudness {lufs} LUFS, target {}",
            target.lufs
        ))
    }
    Ok(
        json!({"target":target,"errors":errors,"info":measurements,"lufs":lufs,"true_peak":peak,"frames":frames,"rms_db":level,"joins":joins,"timeline":timeline}),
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
