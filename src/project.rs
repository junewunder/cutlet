use crate::media::*;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Asset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    pub path: PathBuf,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub gain: f64,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Left,
    Right,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Slide {
    pub path: PathBuf,
    pub at: f64,
    pub duration: f64,
    pub width: f64,
    pub y: f64,
    pub direction: Direction,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub color: String,
    pub width: u32,
}
impl Outline {
    pub fn rgb(&self) -> Result<[u8; 3]> {
        let hex = self
            .color
            .strip_prefix('#')
            .context("outline color must be #RRGGBB")?;
        ensure!(
            hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "outline color must be #RRGGBB"
        );
        let [_, r, g, b] = u32::from_str_radix(hex, 16)?.to_be_bytes();
        Ok([r, g, b])
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Layer {
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub props: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    pub path: PathBuf,
    pub at: f64,
    #[serde(default)]
    pub start: f64,
    pub duration: f64,
    pub width: f64,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub flip: bool,
    pub crop: Option<[f64; 4]>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Cover {
    pub at: f64,
    pub until: f64,
    #[serde(rename = "box")]
    pub region: [f64; 4],
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Scene {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redact: Vec<Cover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<String>,
    pub start: f64,
    pub end: f64,
    pub gain: f64,
    pub zoom: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::screen::Target>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<crate::screen::Move>,
    pub keep: bool,
    pub title: String,
    pub intent: String,
    pub text: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide: Option<Slide>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broll: Option<Asset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sfx: Option<Asset>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Scene {
    pub fn frames(&self) -> usize {
        ((self.end - self.start) * 30.).round_ties_even() as usize
    }
}
fn first_track() -> usize {
    1
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Take {
    pub source: PathBuf,
    #[serde(default = "first_track")]
    pub audio_track: usize,
    #[serde(default)]
    pub words: Vec<Word>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Project {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub takes: BTreeMap<String, Take>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub directions: BTreeMap<String, crate::editing::DirectionNote>,
    pub source: PathBuf,
    /// Desktop recording on the camera clock, for clips and stills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<PathBuf>,
    #[serde(default = "first_track")]
    pub audio_track: usize,
    pub size: [u32; 2],
    pub words: Vec<Word>,
    pub scenes: BTreeMap<String, Scene>,
    pub versions: BTreeMap<String, Vec<String>>,
    pub notes: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed: Option<Asset>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    pub lufs: f64,
    pub true_peak: f64,
}
impl Default for Sound {
    fn default() -> Self {
        Self {
            lufs: -14.,
            true_peak: -1.,
        }
    }
}
impl Project {
    pub fn sound(&self) -> Result<Sound> {
        let target: Sound = self
            .extra
            .get("sound")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            (-36.0..=-9.).contains(&target.lufs) && (-9.0..=0.).contains(&target.true_peak),
            "invalid sound target"
        );
        Ok(target)
    }
    pub fn load() -> Result<Self> {
        Self::parse(&fs::read("edit.json").context("run cutlet init first")?)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut p: Self = serde_json::from_slice(bytes)?;
        let places = crate::made::Places::find()?;
        p.source = places.resolve(&p.source);
        p.screen = p.screen.map(|s| places.resolve(&s));
        for take in p.takes.values_mut() {
            take.source = places.resolve(&take.source);
        }
        if let Some(b) = &mut p.bed {
            b.path = places.resolve(&b.path)
        }
        for s in p.scenes.values_mut() {
            for layer in &mut s.layers {
                if !crate::pages::html(&layer.path) {
                    layer.path = places.resolve(&layer.path)
                }
            }
            if let Some(a) = &mut s.slide {
                a.path = places.resolve(&a.path)
            }
            if let Some(a) = &mut s.art {
                *a = places.resolve(a)
            }
            for a in [&mut s.broll, &mut s.sfx].into_iter().flatten() {
                a.path = places.resolve(&a.path)
            }
        }
        Ok(p)
    }
    pub fn recording(&self, s: &Scene) -> (&Path, usize, &[Word]) {
        if let Some(id) = &s.take {
            let t = &self.takes[id];
            (&t.source, t.audio_track, &t.words)
        } else {
            (&self.source, self.audio_track, &self.words)
        }
    }
    /// Every media file the project names, whether or not its scene is kept.
    fn media(&self) -> impl Iterator<Item = &PathBuf> {
        let scenes = self.scenes.values().flat_map(|s| {
            let layers = s.layers.iter().map(|l| &l.path);
            let inserts = s.broll.iter().chain(&s.sfx).map(|a| &a.path);
            layers
                .filter(|path| !crate::pages::html(path))
                .chain(&s.art)
                .chain(s.slide.iter().map(|a| &a.path))
                .chain(inserts)
        });
        std::iter::once(&self.source)
            .chain(&self.screen)
            .chain(self.takes.values().map(|t| &t.source))
            .chain(self.bed.iter().map(|b| &b.path))
            .chain(scenes)
    }
    pub fn validate(&self) -> Result<f64> {
        crate::made::Places::find()?.check(self.media())?;
        self.sound()?;
        ensure!(
            self.size
                .iter()
                .all(|i| (240..=4096).contains(i) && i % 2 == 0),
            "invalid canvas"
        );
        let check = |source: &Path, track: usize| -> Result<f64> {
            let info = probe(source)?;
            let d = duration(&info)?;
            for kind in ["video", "audio"] {
                ensure!(
                    info["streams"]
                        .as_array()
                        .context("missing streams")?
                        .iter()
                        .any(|s| s["codec_type"] == kind),
                    "missing {kind}"
                )
            }
            let count = info["streams"]
                .as_array()
                .context("missing streams")?
                .iter()
                .filter(|s| s["codec_type"] == "audio")
                .count();
            ensure!(
                (1..=count).contains(&track),
                "audio track {} outside 1..={count}",
                track
            );
            Ok(d)
        };
        let d = check(&self.source, self.audio_track)?;
        let mut lengths = BTreeMap::new();
        for (name, t) in &self.takes {
            ensure!(valid_id(name) && name != "original", "invalid take {name}");
            lengths.insert(name, check(&t.source, t.audio_track)?);
        }
        ensure!(!self.versions.is_empty(), "no versions");
        for (name, ids) in &self.versions {
            ensure!(
                valid_id(name)
                    && !name.eq_ignore_ascii_case("source")
                    && ids.iter().collect::<HashSet<_>>().len() == ids.len(),
                "invalid version or duplicate ID: {name}"
            );
            ensure!(
                ids.iter().all(|id| self.scenes.contains_key(id))
                    && ids.iter().any(|id| self.scenes[id].keep),
                "missing or empty scenes in {name}"
            );
        }
        for (id, s) in &self.scenes {
            let d = match &s.take {
                Some(name) => *lengths
                    .get(name)
                    .with_context(|| format!("{id}: unknown take {name}"))?,
                None => d,
            };
            ensure!(
                valid_id(id) && s.start >= 0. && s.end <= d + 0.001 && s.end - s.start >= 0.19999,
                "{id} invalid range"
            );
            ensure!(
                (-30.0..=18.).contains(&s.gain) && (1.0..=6.).contains(&s.zoom),
                "{id} invalid gain or zoom"
            );
            s.validate_motion(id)?;
            for c in &s.redact {
                ensure!(
                    c.at >= 0.
                        && c.at < c.until
                        && c.until <= s.end - s.start + 0.017
                        && crate::screen::valid_box(c.region),
                    "{id}: invalid redaction"
                );
            }
            if let Some(b) = &s.broll {
                let speed = b.speed.unwrap_or(1.);
                ensure!((0.25..=16.).contains(&speed), "{id}: invalid B-roll speed");
                ensure!(
                    b.start >= 0.
                        && b.start + (s.end - s.start) * speed
                            <= duration(&probe(&b.path)?)? + 0.001,
                    "{id} short B-roll"
                )
            }
            for l in &s.layers {
                let page = crate::pages::html(&l.path);
                if page {
                    ensure!(l.start == 0., "HTML layers start at zero");
                    crate::pages::fingerprint_page(&l.path)?;
                }
                if let Some(outline) = &l.outline {
                    ensure!(
                        (1..=64).contains(&outline.width),
                        "{id}: outline width must be 1–64 pixels"
                    );
                    outline.rgb()?;
                }
                ensure!(
                    l.at >= 0.
                        && l.start >= 0.
                        && l.duration >= 1. / 30.
                        && l.at + l.duration <= s.end - s.start + 0.017
                        && (0.01..=4.).contains(&l.width)
                        && (page || l.start + l.duration <= duration(&probe(&l.path)?)? + 0.04),
                    "{id} invalid layer timing or scale"
                );
                if let Some([x, y, w, h]) = l.crop {
                    ensure!(
                        x >= 0.
                            && y >= 0.
                            && w > 0.
                            && h > 0.
                            && x + w <= 1.00001
                            && y + h <= 1.00001,
                        "{id} invalid crop"
                    )
                }
            }
            if let Some(a) = &s.slide {
                ensure!(
                    a.path.is_file()
                        && a.at >= 0.
                        && a.duration >= 0.2
                        && a.at + a.duration <= s.end - s.start + 0.001
                        && (0.01..=1.).contains(&a.width)
                        && (0.0..=1.).contains(&a.y),
                    "{id} invalid slide path, geometry or timing"
                );
            }
            if let Some(a) = &s.art {
                ensure!(a.is_file(), "{id} missing art")
            }
            if let Some(a) = &s.sfx {
                ensure!(
                    a.speed.is_none()
                        && a.path.is_file()
                        && (0.0..s.end - s.start).contains(&a.at)
                        && (-60.0..=0.).contains(&a.gain),
                    "{id} invalid cue"
                )
            }
            if s.keep {
                for w in self.recording(s).2 {
                    ensure!(
                        ![s.start, s.end]
                            .iter()
                            .any(|&t| t > w.start + 0.045 && t < w.end - 0.045),
                        "{id} cuts through {} at {}",
                        w.text,
                        w.start
                    )
                }
            }
        }
        if let Some(b) = &self.bed {
            ensure!(
                b.speed.is_none() && b.path.is_file() && (-60.0..=0.).contains(&b.gain),
                "invalid bed"
            )
        }
        Ok(d)
    }
    pub fn cues(&self, s: &Scene) -> Vec<(f64, f64, String)> {
        let mut out: Vec<(f64, f64, String)> = vec![];
        if self.captions == Some(false) {
            return out;
        }
        for w in self
            .recording(s)
            .2
            .iter()
            .filter(|w| w.start >= s.start && w.start < s.end)
        {
            if let Some(last) = out.last_mut()
                && last.2.chars().count() + w.text.chars().count() <= 25
                && w.start - s.start - last.1 <= 0.35
            {
                last.1 = w.end - s.start;
                last.2.push(' ');
                last.2.push_str(&w.text)
            } else {
                out.push((w.start - s.start, w.end - s.start, w.text.clone()))
            }
        }
        out
    }
}
pub fn transcript(file: &Path) -> Result<Vec<Word>> {
    let value: Value = serde_json::from_slice(&fs::read(file)?)?;
    let mut out = Vec::new();
    if let Some(segments) = value["segments"].as_array() {
        for segment in segments {
            for w in segment["words"]
                .as_array()
                .context("expected Whisper word timestamps")?
            {
                out.push(Word {
                    text: w["word"].as_str().context("missing word")?.trim().into(),
                    start: w["start"].as_f64().context("missing start")?,
                    end: w["end"].as_f64().context("missing end")?,
                })
            }
        }
    } else {
        out = serde_json::from_value(value["words"].clone())?;
        for w in &mut out {
            w.start /= 1000.;
            w.end /= 1000.;
        }
    }
    ensure!(
        out.iter().all(|w| w.start >= 0. && w.end >= w.start)
            && out.windows(2).all(|w| w[0].start <= w[1].start),
        "invalid transcript timing"
    );
    Ok(out)
}
/// The parts of a quiet stretch that no timed word reaches, with room to breathe.
fn between_words(words: &[Word], start: f64, end: f64) -> Vec<(f64, f64)> {
    const HANDLE: f64 = 0.1;
    const SHORTEST: f64 = 0.33;
    let mut out = vec![];
    let mut x = start;
    for w in words {
        if w.start - HANDLE >= end {
            break;
        }
        if w.end + HANDLE <= x {
            continue;
        }
        if w.start - HANDLE - x >= SHORTEST {
            out.push((x, w.start - HANDLE));
        }
        x = x.max(w.end + HANDLE);
    }
    if end - x >= SHORTEST {
        out.push((x, end));
    }
    out
}
pub fn rough(
    source: &Path,
    words: Vec<Word>,
    size: [u32; 2],
    audio_track: usize,
) -> Result<Project> {
    let d = duration(&probe(source)?)?;
    let directions = crate::editing::detect("original", &words);
    let samples = audio(source, audio_track)?;
    let mut spans = vec![];
    let mut last = 0.;
    let mut quiet = 0;
    for (i, block) in samples
        .as_chunks::<320>()
        .0
        .iter()
        .map(|s| s.as_slice())
        .chain(std::iter::once(&[][..]))
        .enumerate()
    {
        if !block.is_empty() && block.iter().map(|v| v * v).sum::<f32>() / 320. < 10f32.powf(-3.8) {
            quiet += 1;
            continue;
        }
        if quiet >= 33 {
            let x = (i - quiet) as f64 * 0.02 + 0.14;
            let y = (i as f64 * 0.02 - 0.18).min(d);
            // Quiet word endings fall under the threshold, so a pause usually
            // overlaps the words around it. Keep the words and cut between them.
            for (mut x, y) in between_words(&words, x, y) {
                // A sliver between pauses goes with them, unless someone speaks in it.
                if x - last >= 0.35 || words.iter().any(|w| w.start < x && w.end > last) {
                    spans.push((last, x, true))
                } else {
                    x = last
                }
                spans.push((x, y, false));
                last = y
            }
        }
        quiet = 0;
    }
    let spoken = d - last >= 0.2 && words.iter().any(|w| w.end > last);
    if d - last >= 0.35 || spoken || spans.is_empty() {
        spans.push((last, d, true))
    } else if let Some(span) = spans.last_mut() {
        span.1 = d
    }
    let mut scenes = BTreeMap::<String, Scene>::new();
    let mut order = vec![];
    let mut seen = BTreeMap::<Vec<String>, (String, Vec<String>)>::new();
    for (mut start, end, keep) in spans {
        while start < end {
            let stop = if keep && end - start > 15. {
                words
                    .iter()
                    .rev()
                    .find(|w| w.end > start + 6. && w.end <= start + 12.)
                    .map_or(end, |w| w.end)
            } else {
                end
            };
            let id = format!("s{:03}", order.len() + 1);
            let speech = &words[words.partition_point(|w| w.start < start)
                ..words.partition_point(|w| w.start < stop)];
            let direction = keep && directions.values().any(|n| n.covers(speech));
            let keep = keep && !direction;
            let text = speech
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let norm = text
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect::<Vec<_>>();
            if keep && norm.len() >= 4 {
                let prefix = norm[..4].to_vec();
                if let Some((old, line)) = seen.get(&prefix)
                    && norm.starts_with(line)
                    && let Some(s) = scenes.get_mut(old)
                {
                    s.keep = false;
                    s.reason = "possible retake".into()
                }
                seen.insert(prefix, (id.clone(), norm));
            }
            let reason = if direction {
                "spoken direction"
            } else if keep {
                "speech"
            } else {
                "pause"
            };
            scenes.insert(
                id.clone(),
                Scene {
                    take: None,
                    start,
                    end: stop,
                    keep,
                    gain: 0.,
                    zoom: 1.,
                    target: None,
                    moves: vec![],
                    redact: vec![],
                    title: String::new(),
                    intent: if text.is_empty() {
                        reason.into()
                    } else {
                        text.clone()
                    },
                    text,
                    reason: reason.into(),
                    art: None,
                    slide: None,
                    layers: vec![],
                    broll: None,
                    sfx: None,
                    extra: BTreeMap::new(),
                },
            );
            order.push(id);
            start = stop;
        }
    }
    Ok(Project {
        takes: BTreeMap::new(),
        directions,
        source: source.canonicalize()?,
        screen: None,
        audio_track,
        size,
        words,
        scenes,
        versions: BTreeMap::from([("main".into(), order)]),
        notes: vec![],
        captions: None,
        font: None,
        bed: None,
        extra: BTreeMap::new(),
    })
}
