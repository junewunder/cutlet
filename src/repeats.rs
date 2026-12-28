//! Review possible retries on the edited dialogue, including across joins.
use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Serialize)]
pub struct Finding {
    pub kind: &'static str,
    pub preview: Option<String>,
    pub splice: Option<[f64; 2]>,
    pub key: String,
    pub version: String,
    pub id: String,
    pub at: f64,
    pub until: f64,
    pub retry_at: f64,
    pub retry_scene: String,
    pub source_start: f64,
    pub retry_source_start: f64,
    pub phrase: String,
    pub adjacent: bool,
    pub context: String,
    pub decision: String,
    pub reason: String,
}
impl Finding {
    pub fn unresolved(&self) -> bool {
        matches!(self.decision.as_str(), "pending" | "trim")
    }
}
struct Token<'a> {
    word: &'a Word,
    id: &'a str,
    take: &'a str,
    at: f64,
    end: f64,
    norm: String,
}

fn normalized(text: &str) -> String {
    // Keep a leading decimal point so "5 .5" isn't a retry.
    let s = text.trim();
    let decimal = s
        .strip_prefix('.')
        .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    let mut key = s
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase();
    if decimal {
        key.insert(0, '.');
    }
    key
}

fn filler(word: &str) -> bool {
    matches!(
        word,
        "uh" | "um" | "er" | "ah" | "uhm" | "umm" | "uhh" | "erm"
    )
}
fn retry(words: &[Token], i: usize) -> Option<(usize, usize)> {
    let mut best = None;
    for j in i + 1..words.len().min(i + 19) {
        if words[j].at - words[i].at > 9. {
            break;
        }
        if words[j].norm != words[i].norm {
            continue;
        }
        let n = (0..(j - i).min(words.len() - j).min(12))
            .take_while(|&k| words[i + k].norm == words[j + k].norm)
            .count();
        let gap = &words[i + n..j];
        let fillers = gap.iter().all(|w| filler(&w.norm));
        if words[j].at - words[i + n - 1].end > 4.
            || !(gap.is_empty()
                || (fillers && gap.len() <= 2)
                || (n >= 2 && gap.len() <= 2)
                || (n >= 3 && gap.len() <= 6))
        {
            continue;
        }
        if best.is_none_or(|(_, len)| n > len) {
            best = Some((j, n))
        }
    }
    best
}

pub fn scan(p: &Project, version: &str, ids: &[String]) -> Vec<Finding> {
    let mut words = Vec::new();
    let mut frames = 0;
    for id in ids {
        let s = &p.scenes[id];
        if !s.keep {
            continue;
        }
        let offset = frames as f64 / 30.;
        frames += s.frames();
        let end = frames as f64 / 30.;
        for w in p
            .recording(s)
            .2
            .iter()
            .filter(|w| w.start >= s.start && w.start < s.end)
        {
            let norm = normalized(&w.text);
            if norm.is_empty() {
                continue;
            }
            words.push(Token {
                word: w,
                id,
                take: s.take.as_deref().unwrap_or("original"),
                at: (offset + (w.start - s.start)).min(end - 0.001),
                end: (offset + (w.end - s.start)).min(end),
                norm,
            });
        }
    }
    let mut findings = vec![];
    let mut i = 0;
    while i < words.len() {
        let pair = retry(&words, i);
        let standalone = pair.is_none() && filler(&words[i].norm);
        let Some((j, n)) = pair.or_else(|| standalone.then_some((i, 1))) else {
            i += 1;
            continue;
        };
        let a = &words[i];
        let mut stop = j + n;
        // One review for "I, I, I" and longer repeated runs.
        while !standalone
            && stop + n <= words.len()
            && words[stop].at - words[stop - 1].end <= 4.
            && (0..n).all(|k| words[stop + k].norm == words[i + k].norm)
        {
            stop += n;
        }
        let b = &words[stop - n];
        let anchors = words[i..stop]
            .iter()
            .map(|w| (w.take, w.id, w.word.start, w.word.end, &w.norm))
            .collect::<Vec<_>>();
        let key = format!("r-{}", &hash(json!([version, anchors]).to_string())[..16]);
        let note = p
            .extra
            .get("repeat_decisions")
            .and_then(|m| m.get(&key))
            .or_else(|| {
                // Read decisions made by earlier builds without adding new viewer notes.
                p.notes
                    .iter()
                    .rev()
                    .find(|v| v["repeat_id"] == key && v["version"] == version)
            });
        let decision = note
            .and_then(|v| v["decision"].as_str())
            .unwrap_or("pending");
        let reason = note.and_then(|v| v["text"].as_str()).unwrap_or_default();
        let decision = if validate_decision(decision, reason).is_ok() {
            decision
        } else {
            "pending"
        };
        let text = |slice: &[Token]| {
            slice
                .iter()
                .map(|w| w.word.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        };
        findings.push(Finding {
            kind: if standalone { "filler" } else { "repeat" },
            preview: None,
            splice: None,
            key,
            version: version.into(),
            id: a.id.into(),
            at: a.at,
            until: words[stop - 1].end,
            retry_at: if standalone { a.end } else { b.at },
            retry_scene: b.id.into(),
            source_start: a.word.start,
            retry_source_start: if standalone { a.word.end } else { b.word.start },
            adjacent: i + n == j,
            phrase: text(&words[i..i + n]),
            context: text(&words[i.saturating_sub(5)..(stop + 6).min(words.len())]),
            decision: decision.into(),
            reason: reason.into(),
        });
        i = stop;
    }
    findings
}
pub fn validate_decision(decision: &str, reason: &str) -> Result<()> {
    ensure!(
        matches!(
            decision,
            "intentional" | "unavoidable" | "transcript" | "pending" | "trim"
        ),
        "expected intentional, unavoidable, transcript, trim or pending"
    );
    ensure!(
        decision == "pending" || !reason.trim().is_empty(),
        "explain this review decision"
    );
    Ok(())
}
pub fn all(p: &Project) -> Vec<Finding> {
    p.versions
        .iter()
        .flat_map(|(name, ids)| scan(p, name, ids))
        .collect()
}
pub fn review(
    p: &Project,
    key: Option<&str>,
    decision: Option<&str>,
    reason: Option<&str>,
    strict: bool,
) -> Result<()> {
    p.validate()?;
    let missing = p.versions.values().flatten().any(|id| {
        let s = &p.scenes[id];
        s.keep && p.recording(s).2.is_empty()
    });
    if missing {
        println!("Incomplete scan: one or more recordings have no timed transcript");
    }
    let mut items = all(p);
    if let Some(key) = key {
        let item = items
            .iter_mut()
            .find(|f| f.key == key)
            .context("unknown or stale repeat ID")?;
        let decision = decision.context("provide --decision")?;
        let reason = reason.unwrap_or_default().trim();
        validate_decision(decision, reason)?;
        let mut edit: Value = serde_json::from_slice(&fs::read("edit.json")?)?;
        edit["repeat_decisions"][key] = json!({"decision":decision,"text":reason});
        save("edit.json", &edit)?;
        item.decision = decision.into();
        item.reason = reason.into();
    } else {
        ensure!(
            decision.is_none() && reason.is_none(),
            "provide a repeat ID"
        );
    }
    fs::create_dir_all(".cutlet")?;

    let mut pending = 0;
    for f in &items {
        if f.unresolved() {
            pending += 1;
        }
        println!(
            "{} {} {:.2}s {} → {} [{}] {}  {}",
            f.key, f.version, f.at, f.id, f.retry_scene, f.decision, f.context, f.reason
        );
    }
    println!(
        "{pending} pending of {} possible repeats or fillers",
        items.len()
    );
    // Audition only a verified render of this edit.
    let path = Path::new("out/report.json");
    if path.exists() {
        let report: Value = serde_json::from_slice(&fs::read(path)?)?;
        if report["edit"] == fingerprint("edit.json")? {
            for (name, v) in report["versions"].as_object().context("missing versions")? {
                let master = Path::new("out").join(format!("{name}.mp4"));
                if p.versions.contains_key(name)
                    && master.exists()
                    && v["sha256"] == fingerprint(&master)?
                {
                    let first = items.partition_point(|f| f.version.as_str() < name.as_str());
                    let last = items.partition_point(|f| f.version.as_str() <= name.as_str());
                    if first < last {
                        previews(&audio(&master, 1)?, &mut items[first..last])?;
                    }
                }
            }
        } else {
            println!("Screening is stale. Run cutlet render to refresh it.");
        }
    }
    save(".cutlet/repeats.json", &items)?;
    ensure!(!strict || !missing, "missing transcript");
    ensure!(
        !strict || !items.iter().any(|f| f.kind == "repeat" && f.unresolved()),
        "unreviewed repeats"
    );
    Ok(())
}

// Compare a short section of the actual master with a proposed splice.
// Search near the ASR boundaries for a quiet 8ms window, never shifting
// more than a third of a short word. Leave the edit itself unchanged.
fn quiet(samples: &[f32], target: usize, radius: usize) -> usize {
    (target.saturating_sub(radius)..=(target + radius).min(samples.len()))
        .step_by(8)
        .min_by_key(|&i| {
            let window = &samples[i.saturating_sub(64)..(i + 64).min(samples.len())];
            let energy = window.iter().map(|v| v * v).sum::<f32>() / window.len().max(1) as f32;
            ((energy.sqrt() + 0.005 * i.abs_diff(target) as f32 / radius.max(1) as f32) * 1e8)
                as u64
        })
        .unwrap_or(target)
}
pub fn previews(samples: &[f32], items: &mut [Finding]) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let dir = Path::new(".cutlet/retries");
    fs::create_dir_all(dir)?;

    let index = |t: f64| ((t * 16000.).round() as usize).min(samples.len());
    for f in items {
        let start = index(f.at - 1.8);
        let end = index(f.until + 1.8);
        let a = index(f.at);
        let b = index(f.retry_at);
        if b <= a + 320 || b >= end {
            continue;
        }
        let radius = 960.min((b - a) / 3);
        let left = quiet(samples, a, radius);
        let right = quiet(samples, b, radius);
        if right >= end || left >= right {
            continue;
        }
        let mut clip = samples[start..end].to_vec();
        clip.extend([0.; 7200]);
        clip.extend_from_slice(&samples[start..left]);
        let join = clip.len();
        clip.extend_from_slice(&samples[right..end]);
        for i in 0..128.min(left - start).min(end - right) {
            let gain = i as f32 / 128.;
            clip[join - 1 - i] *= gain;
            clip[join + i] *= gain;
        }
        let raw = tempfile::NamedTempFile::new()?;
        fs::write(
            raw.path(),
            clip.iter()
                .flat_map(|v| ((*v * 32768.) as i16).to_le_bytes())
                .collect::<Vec<_>>(),
        )?;
        let file = format!("{}.wav", f.key);
        run(ff()
            .args(["-f", "s16le", "-ar", "16000", "-ac", "1", "-i"])
            .arg(raw.path())
            .arg(dir.join(&file)))?;
        f.preview = Some(format!("retries/{file}"));
        f.splice = Some([left as f64 / 16000., right as f64 / 16000.]);
    }
    Ok(())
}
