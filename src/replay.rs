//! Replay this machine's own recordings through the rough cut and compare with
//! what was saved. The list, the footage and the results stay out of the repo.
use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    source: PathBuf,
    words: PathBuf,
    #[serde(default = "first")]
    audio_track: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expect: Option<Found>,
}
fn first() -> usize {
    1
}

/// Numbers only. Nothing here repeats what was said.
#[derive(Serialize, Deserialize, Clone)]
struct Found {
    kept_seconds: f64,
    lost_words: usize,
    /// When each spoken request starts, in recording seconds.
    requests: Vec<f64>,
    longest_pause_kept: f64,
    /// The average colour halfway through, after conversion to BT.709.
    colour: [u8; 3],
}

impl Found {
    fn changes(&self, now: &Found) -> Vec<String> {
        let mut out = vec![];
        if (self.kept_seconds - now.kept_seconds).abs() > 1. {
            out.push(format!(
                "keeps {:.1}s, was {:.1}s",
                now.kept_seconds, self.kept_seconds
            ));
        }
        if self.lost_words != now.lost_words {
            out.push(format!(
                "loses {} spoken words, was {}",
                now.lost_words, self.lost_words
            ));
        }
        let missing = |from: &Found, other: &Found| {
            from.requests
                .iter()
                .filter(|a| !other.requests.iter().any(|b| (*a - b).abs() < 1.))
                .map(|at| format!("{at:.1}s"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (what, at) in [
            ("misses the spoken request at", missing(self, now)),
            ("finds a new spoken request at", missing(now, self)),
        ] {
            if !at.is_empty() {
                out.push(format!("{what} {at}"));
            }
        }
        if (self.longest_pause_kept - now.longest_pause_kept).abs() > 0.1 {
            out.push(format!(
                "keeps a pause of {:.2}s, the longest was {:.2}s",
                now.longest_pause_kept, self.longest_pause_kept
            ));
        }
        if (0..3).any(|i| self.colour[i].abs_diff(now.colour[i]) > 3) {
            out.push(format!(
                "shows average colour {:?}, was {:?}",
                now.colour, self.colour
            ));
        }
        out
    }
}

fn colour(source: &Path, at: f64) -> Result<[u8; 3]> {
    let tables = tempfile::tempdir()?;
    let convert = crate::color::filter(source, tables.path(), false)?;
    run(ff().args(["-ss", &at.to_string(), "-i"]).arg(source).args([
        "-frames:v",
        "1",
        "-vf",
        &format!("{convert}scale=1:1:flags=area,format=rgb24"),
        "-f",
        "rawvideo",
        "-",
    ]))?
    .try_into()
    .ok()
    .context("no picture halfway through")
}

fn measure(r: &Recording) -> Result<Found> {
    let words = transcript(&r.words)?;
    ensure!(!words.is_empty(), "the transcript has no words");
    let cut = rough(&r.source, words, [1920, 1080], r.audio_track)?;
    let scenes = cut.versions["main"]
        .iter()
        .map(|id| &cut.scenes[id])
        .collect::<Vec<_>>();
    ensure!(
        scenes.windows(2).all(|s| s[1].start >= s[0].end - 1e-6),
        "the rough cut has overlapping scenes"
    );
    // A retake or a request is set aside on purpose. A word cut away with a pause is lost.
    let lost = cut.words.iter().filter(|w| {
        let cut_away = scenes
            .iter()
            .filter(|s| s.reason == "pause")
            .map(|s| (s.end.min(w.end) - s.start.max(w.start)).max(0.))
            .sum::<f64>();
        cut_away > (w.end - w.start) / 2.
    });
    let pause = |s: &Scene| {
        let inside = cut
            .words
            .iter()
            .filter(|w| w.end > s.start && w.start < s.end)
            .collect::<Vec<_>>();
        inside
            .windows(2)
            .map(|w| w[1].start - w[0].end)
            .fold(0., f64::max)
    };
    let kept = || scenes.iter().filter(|s| s.keep);
    Ok(Found {
        kept_seconds: kept().map(|s| s.end - s.start).sum(),
        lost_words: lost.count(),
        requests: cut.directions.values().map(|n| n.start()).collect(),
        longest_pause_kept: kept().map(|s| pause(s)).fold(0., f64::max),
        colour: colour(&r.source, duration(&probe(&r.source)?)? / 2.)?,
    })
}

fn no_verdict(why: &str) -> ! {
    eprintln!("No verdict: {why}");
    std::process::exit(75)
}

pub fn replay(config: Option<&str>, save_now: bool) -> Result<()> {
    let config = match config {
        Some(path) => PathBuf::from(path),
        None => std::env::home_dir()
            .context("home directory")?
            .join(".config/cutlet/recordings.json"),
    };
    if !config.exists() {
        no_verdict(&format!(
            "list recordings in {} to compare rough cuts with. GUIDE.md shows how",
            config.display()
        ));
    }
    let mut list: BTreeMap<String, Recording> = serde_json::from_slice(&fs::read(&config)?)
        .with_context(|| format!("cannot read {}", config.display()))?;
    ensure!(!list.is_empty(), "{} lists nothing", config.display());
    let (mut wrong, mut unknown) = (0, vec![]);
    for (name, r) in &mut list {
        if !r.source.exists() || !r.words.exists() {
            println!("{name}: not on this machine");
            unknown.push(name.clone());
            continue;
        }
        let now = measure(r).with_context(|| name.clone())?;
        println!(
            "{name}: keeps {:.1}s, loses {} spoken words, finds {} spoken requests, longest pause kept {:.2}s",
            now.kept_seconds,
            now.lost_words,
            now.requests.len(),
            now.longest_pause_kept
        );
        if save_now {
            r.expect = Some(now);
            continue;
        }
        match &r.expect {
            Some(expect) => {
                for change in expect.changes(&now) {
                    println!("  CHANGED: {change}");
                    wrong += 1;
                }
            }
            None => unknown.push(name.clone()),
        }
    }
    if save_now {
        save(&config, &list)?;
        println!("Saved as the results to expect in {}", config.display());
        return Ok(());
    }
    ensure!(
        wrong == 0,
        "The rough cut of a real recording changed. If it is better now, run cutlet replay --save"
    );
    if !unknown.is_empty() {
        no_verdict(&format!(
            "nothing to compare {} with. Bring back the files, or run cutlet replay --save",
            unknown.join(", ")
        ));
    }
    Ok(())
}
