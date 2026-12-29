use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Serialize, Deserialize, Clone)]
pub struct DirectionNote {
    take: String,
    start: f64,
    end: f64,
    text: String,
    status: String,
    #[serde(default)]
    resolution: String,
}

impl DirectionNote {
    pub fn start(&self) -> f64 {
        self.start
    }
    // Only suggest cutting an entire speech block when every word belongs
    // to an explicit address. Mixed blocks need a person or editor to split.
    pub fn covers(&self, words: &[Word]) -> bool {
        let text = self.text.to_lowercase().replace([',', ':'], "");
        [
            "editor agent",
            "hey editor",
            "note to editor",
            "note to the editor",
            "editing note",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
            && !words.is_empty()
            && words
                .iter()
                .all(|w| w.start >= self.start && w.end <= self.end)
    }
}

// The transcript can contain quoted speech. Keep candidates separate from edit actions.
pub fn detect(take: &str, words: &[Word]) -> BTreeMap<String, DirectionNote> {
    let mut found = BTreeMap::new();
    let mut i = 0;
    while i < words.len() {
        let phrase = words[i..]
            .iter()
            .take(8)
            .map(|w| {
                w.text
                    .trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .collect::<Vec<_>>()
            .join(" ");
        let cue = [
            "editor agent",
            "hey editor",
            "note to editor",
            "note to the editor",
            "editing note",
            "cut this out",
            "cut me out",
            "cut out the background",
            "return to camera",
            "switch to the screen",
            "switch to camera",
            "in post production",
            "for the editor",
            "editor please",
            "dear editor",
            "editing agent",
            "agent please",
            "put me on",
            "use the next take",
            "use the previous take",
            "replace the background",
        ];
        if !cue
            .iter()
            .any(|c| phrase == *c || phrase.starts_with(&format!("{c} ")))
        {
            i += 1;
            continue;
        }
        let first = i;
        let start = words[i].start;
        i += 1;
        while i < words.len()
            && words[i].start - start < 35.
            && words[i].start - words[i - 1].end < 5.
        {
            if (words[i].start - words[i - 1].end > 2. && !phrase.starts_with("editor agent"))
                || (i > first + 1
                    && words[i - 2].text.eq_ignore_ascii_case("end")
                    && words[i - 1]
                        .text
                        .trim_end_matches('.')
                        .eq_ignore_ascii_case("direction"))
            {
                break;
            }
            i += 1;
        }
        let text = words[first..i]
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let id = format!(
            "{take}-{}-{}",
            (start * 1000.).round() as u64,
            &hash(&text)[..8]
        );
        found.insert(
            id,
            DirectionNote {
                take: take.into(),
                start,
                end: words[i - 1].end,
                text,
                status: "pending".into(),
                resolution: String::new(),
            },
        );
    }
    for (first, last) in requests(words) {
        let (start, end) = (words[first].start, words[last].end);
        if found.values().any(|n| n.start < end && n.end > start) {
            continue;
        }
        let text = words[first..=last]
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let id = format!(
            "{take}-{}-{}",
            (start * 1000.).round() as u64,
            &hash(&text)[..8]
        );
        found.insert(
            id,
            DirectionNote {
                take: take.into(),
                start,
                end,
                text,
                status: "pending".into(),
                resolution: String::new(),
            },
        );
    }
    found
}

/// Sentences that ask for something to be done with the recording itself, such
/// as "don't make this into a video" or "get some little clips from it".
/// Returns inclusive word ranges, joining neighbouring sentences.
fn requests(words: &[Word]) -> Vec<(usize, usize)> {
    const ASKS: &[&str] = &[
        "don't",
        "dont",
        "please",
        "just get",
        "get some",
        "get me",
        "maybe we can",
        "i would love for",
        "i'd love for",
        "i want this",
        "i want the",
        "make this",
        "make sure",
        "turn this",
        "put this",
        "can you",
        "could you",
        "do not",
    ];
    const OBJECTS: &[&str] = &[
        "video",
        "clip",
        "clips",
        "screenshot",
        "screenshots",
        "stills",
        "thumbnail",
        "edit",
        "footage",
        "recording",
        "audio",
        "transcript",
        "rough cut",
        "b-roll",
    ];
    // How many words may separate the ask from the thing asked about.
    const REACH: usize = 14;
    let plain = words
        .iter()
        .map(|w| {
            w.text
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
                .replace('’', "'")
        })
        .collect::<Vec<_>>();
    let matches = |i: usize, end: usize, phrases: &[&str]| {
        phrases.iter().any(|p| {
            let n = p.split(' ').count();
            i + n <= end && p.split(' ').eq(plain[i..i + n].iter().map(String::as_str))
        })
    };
    let mut out: Vec<(usize, usize)> = vec![];
    let mut first = 0;
    for i in 0..words.len() {
        let ends = words[i].text.trim_end().ends_with(['.', '?', '!'])
            || words.get(i + 1).is_none_or(|n| n.start - words[i].end > 2.)
            || i - first >= 40;
        if !ends {
            continue;
        }
        let asks = (first..=i)
            .filter(|&k| matches(k, i + 1, ASKS))
            .collect::<Vec<_>>();
        if (first..=i)
            .filter(|&k| matches(k, i + 1, OBJECTS))
            .any(|k| asks.iter().any(|a| a.abs_diff(k) <= REACH))
        {
            match out.last_mut() {
                Some(last)
                    if last.1 + 1 == first
                        && words[first].start - words[last.1].end < 2.
                        && words[i].end - words[last.0].start < 35. =>
                {
                    last.1 = i
                }
                _ => out.push((first, i)),
            }
        }
        first = i + 1;
    }
    out
}

/// Spoken requests nobody has marked done or dismissed, and where each is still
/// heard in a finished version.
pub fn open(p: &Project, versions: &serde_json::Value) -> serde_json::Value {
    p.directions
        .iter()
        .filter(|(_, n)| n.status == "pending")
        .map(|(id, n)| {
            let mut heard = serde_json::Map::new();
            for (version, v) in versions.as_object().into_iter().flatten() {
                for row in v["timeline"].as_array().into_iter().flatten() {
                    let Some(s) = row["id"].as_str().and_then(|id| p.scenes.get(id)) else {
                        continue;
                    };
                    if s.take.as_deref().unwrap_or("original") == n.take
                        && (s.start..s.end).contains(&n.start)
                        && let Some(at) = row["at"].as_f64()
                    {
                        heard.insert(version.clone(), (at + n.start - s.start).into());
                    }
                }
            }
            serde_json::json!({"id":id,"take":n.take,"start":n.start,"text":n.text,"heard":heard})
        })
        .collect()
}

/// Say what is still asked for. It never fails a render: the answer may be no.
pub fn remind(open: &serde_json::Value) {
    let Some(open) = open.as_array().filter(|open| !open.is_empty()) else {
        return;
    };
    println!(
        "{} spoken request{} still open. Settle each with cutlet directions ID --status done or dismissed --reason WHY",
        open.len(),
        if open.len() == 1 { " is" } else { "s are" }
    );
    for n in open {
        let heard = n["heard"].as_object().into_iter().flatten();
        let heard = heard
            .map(|(version, at)| format!(", heard in {version} at {:.2}s", at.as_f64().unwrap()))
            .collect::<String>();
        println!(
            "  {} at {:.2}s of {}{heard}: {}",
            n["id"].as_str().unwrap_or_default(),
            n["start"].as_f64().unwrap_or_default(),
            n["take"].as_str().unwrap_or_default(),
            n["text"].as_str().unwrap_or_default()
        );
    }
}

/// Phrase matching misses requests, so an empty list must never read as "none".
pub fn summarize(notes: &BTreeMap<String, DirectionNote>, timed: bool) {
    if !timed {
        println!("No timed words to search. Transcribe the recording first.");
        return;
    }
    println!(
        "{} possible direction{} found by phrase. Read the whole transcript for others.",
        notes.len(),
        if notes.len() == 1 { "" } else { "s" }
    );
}

pub fn scan(p: &mut Project) {
    for (name, words) in std::iter::once(("original", &p.words))
        .chain(p.takes.iter().map(|(k, t)| (k.as_str(), &t.words)))
    {
        for (id, n) in detect(name, words) {
            p.directions.entry(id).or_insert(n);
        }
    }
}
pub fn show(p: &Project) {
    show_notes(&p.directions);
}
pub fn show_notes(notes: &BTreeMap<String, DirectionNote>) {
    for (id, n) in notes {
        println!(
            "{} [{:.2}–{:.2}] {}: {} {}",
            id, n.start, n.end, n.status, n.text, n.resolution
        );
    }
}
pub fn review(
    mut p: Project,
    id: Option<&str>,
    status: Option<&str>,
    reason: Option<&str>,
) -> Result<()> {
    if let Some(id) = id {
        let n = p.directions.get_mut(id).context("unknown direction")?;
        let status = status.context("provide --status pending, done or dismissed")?;
        ensure!(
            matches!(status, "pending" | "done" | "dismissed"),
            "invalid status"
        );
        n.status = status.into();
        n.resolution = reason.unwrap_or_default().trim().into();
        ensure!(
            status == "pending" || !n.resolution.is_empty(),
            "explain the decision with --reason"
        );
        let mut edit: serde_json::Value = serde_json::from_slice(&fs::read("edit.json")?)?;
        edit["directions"] = serde_json::to_value(&p.directions)?;
        save("edit.json", &edit)?;
    } else {
        ensure!(
            status.is_none() && reason.is_none(),
            "provide a direction ID"
        );
    }
    show(&p);
    summarize(
        &p.directions,
        !p.words.is_empty() || p.takes.values().any(|t| !t.words.is_empty()),
    );
    fs::create_dir_all("out")?;
    save("out/directions.json", &p.directions)
}

pub fn script(p: Project, version: &str) -> Result<()> {
    p.validate()?;
    let mut lines = vec![];
    for id in p.versions.get(version).context("unknown version")? {
        let s = &p.scenes[id];
        if !s.keep {
            continue;
        }
        let words = p.recording(s).2;
        let line = if words.is_empty() {
            s.text.trim().to_owned()
        } else {
            words
                .iter()
                .filter(|w| w.start >= s.start && w.start < s.end)
                .map(|w| w.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        };
        if !line.is_empty() {
            lines.push(line);
        }
    }
    ensure!(
        !lines.is_empty(),
        "no spoken text available, provide a transcript or scene text"
    );
    fs::create_dir_all("out")?;
    let path = format!("out/{version}.txt");
    write(&path, format!("{}\n", lines.join(" ")))?;
    show(&p);
    println!("Teleprompter script: {path}");
    Ok(())
}

pub fn add_take(
    mut p: Project,
    name: &str,
    path: &Path,
    track: usize,
    words: Vec<Word>,
    from: &str,
    replace: Option<&str>,
) -> Result<()> {
    ensure!(
        valid_id(name)
            && name != "original"
            && !p.takes.contains_key(name)
            && !p.versions.contains_key(name),
        "choose a new take and version name"
    );
    let mut order = p
        .versions
        .get(from)
        .context("unknown base version")?
        .clone();
    let range = if let Some(ids) = replace {
        let (first, last) = ids.split_once("..").unwrap_or((ids, ids));
        let pos = |id: &str| {
            order
                .iter()
                .position(|k| k == id)
                .with_context(|| format!("unknown scene {id}"))
        };
        let (a, b) = (pos(first)?, pos(last)?);
        ensure!(a <= b, "replacement range is reversed");
        a..b + 1
    } else {
        order.len()..order.len()
    };
    let take = rough(path, words, p.size, track)?;
    ensure!(
        take.scenes.values().any(|s| s.keep),
        "no speech detected in take"
    );
    let mut new_ids = vec![];
    for id in &take.versions["main"] {
        let key = format!("{name}_{id}");
        let mut scene = take.scenes[id].clone();
        scene.take = Some(name.into());
        ensure!(
            p.scenes.insert(key.clone(), scene).is_none(),
            "duplicate scene {key}"
        );
        new_ids.push(key);
    }
    order.splice(range, new_ids.iter().cloned());
    p.takes.insert(
        name.into(),
        Take {
            source: take.source,
            audio_track: track,
            words: take.words,
        },
    );
    p.versions.insert(name.into(), order);
    scan(&mut p);
    p.validate()?;
    fs::create_dir_all("out")?;
    fs::copy("edit.json", format!("out/before-{name}.json"))?;
    // Keep relative paths, extension fields and existing scene definitions intact.
    let mut edit: serde_json::Value = serde_json::from_slice(&fs::read("edit.json")?)?;
    edit["takes"][name] = serde_json::to_value(&p.takes[name])?;
    edit["versions"][name] = serde_json::to_value(&p.versions[name])?;
    for id in new_ids {
        edit["scenes"][&id] = serde_json::to_value(&p.scenes[&id])?;
    }
    edit["directions"] = serde_json::to_value(&p.directions)?;
    save("edit.json", &edit)?;
    show(&p);
    println!("Created {name} from {from}");
    Ok(())
}
