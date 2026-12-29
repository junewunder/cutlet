//! Cut standalone clips and stills straight from the recordings.
use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Picture {
    label: &'static str,
    source: PathBuf,
    filter: String,
    length: f64,
}

// The screen file must already be on the camera clock, as sync_screen.py writes it.
fn pictures(
    camera: &Path,
    screen: Option<PathBuf>,
    only: Option<&str>,
    tables: &Path,
) -> Result<Vec<Picture>> {
    ensure!(
        only != Some("screen") || screen.is_some(),
        "no screen recording. Pass --screen FILE or set \"screen\" in edit.json"
    );
    let mut out = vec![];
    for (label, source) in [("camera", Some(camera.to_owned())), ("screen", screen)] {
        if only.is_some_and(|o| o != label) {
            continue;
        }
        let Some(source) = source else { continue };
        out.push(Picture {
            label,
            length: duration(&probe(&source).with_context(|| source.display().to_string())?)?,
            filter: crate::color::filter(&source, tables, false)?,
            source,
        });
    }
    Ok(out)
}

fn inside(p: &Picture, start: f64, end: f64) -> Result<()> {
    ensure!(
        end <= p.length + 0.001,
        "{} ends at {:.3}, before {end:.3} (asked for {start:.3}–{end:.3})",
        p.label,
        p.length
    );
    Ok(())
}

pub struct Cut<'a> {
    pub name: &'a str,
    pub camera: &'a Path,
    pub track: usize,
    pub words: &'a [Word],
    pub screen: Option<PathBuf>,
    pub only: Option<&'a str>,
    pub sound: Sound,
}

impl Cut<'_> {
    pub fn clip(self, start: f64, end: f64, still: Option<f64>) -> Result<()> {
        ensure!(valid_id(self.name), "invalid name {}", self.name);
        // Every file gets the same frame count, so the pair lines up from frame zero.
        let frames = ((end - start) * 30.).round_ties_even();
        ensure!(
            start >= 0. && end.is_finite() && frames >= 1.,
            "expected 0 <= START < END in seconds"
        );
        ensure!(
            still.is_none_or(|t| (start..end).contains(&t)),
            "--still must fall inside the clip, in recording seconds"
        );
        let tables = tempfile::tempdir()?;
        let pictures = pictures(self.camera, self.screen.clone(), self.only, tables.path())?;
        for p in &pictures {
            inside(p, start, end)?;
        }
        for t in [start, end] {
            if let Some(w) = self
                .words
                .iter()
                .find(|w| t > w.start + 0.045 && t < w.end - 0.045)
            {
                println!(
                    "note: {t} cuts through \"{}\" ({:.2}–{:.2})",
                    w.text, w.start, w.end
                );
            }
        }
        let dir = Path::new("out/clips");
        fs::create_dir_all(dir)?;
        let work = tempfile::tempdir_in(dir)?;
        // Neither decoder keeps a modern CPU busy, so encode the pair together.
        let done = std::thread::scope(|threads| {
            pictures
                .iter()
                .map(|p| threads.spawn(|| self.encode(p, start, frames as usize, work.path())))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|t| t.join().expect("encoder thread"))
                .collect::<Result<Vec<_>>>()
        })?;
        // Move only once every file has encoded, so a pair is never half updated.
        for tmp in done {
            let file = dir.join(tmp.file_name().context("clip name")?);
            fs::rename(tmp, &file)?;
            println!("{}", file.canonicalize()?.display());
        }
        if let Some(t) = still {
            stills(self.name, t, &pictures)?;
        }
        Ok(())
    }

    fn encode(&self, p: &Picture, start: f64, frames: usize, work: &Path) -> Result<PathBuf> {
        let start = start.to_string();
        let raw = work.join(format!("{}.mov", p.label));
        run(ff()
            .args(["-ss", &start, "-i"])
            .arg(&p.source)
            .args(["-ss", &start, "-i"])
            .arg(self.camera)
            .args(["-map", "0:v:0", "-map"])
            .arg(audio_map(self.track)?.replacen('0', "1", 1))
            .arg("-vf")
            .arg(format!(
                "{}fps=30:start_time=0,tpad=stop_mode=clone:stop=-1,scale=trunc(iw/2)*2:trunc(ih/2)*2,setsar=1",
                p.filter
            ))
            .args([
                "-af",
                "aresample=48000:async=1:first_pts=0,apad",
                "-t",
                &(frames as f64 / 30.).to_string(),
                "-ac",
                "2",
                "-c:a",
                "pcm_f32le",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-pix_fmt",
                crate::color::PIXELS,
            ])
            .args(crate::color::TAGS)
            .arg(&raw))?;
        // The same loudness and peak target as a rendered master.
        let file = work.join(format!("{}.{}.mp4", self.name, p.label));
        crate::encode::assemble(&[raw], None, self.sound, frames, &file)?;
        Ok(file)
    }

    pub fn still(self, at: f64) -> Result<()> {
        ensure!(valid_id(self.name), "invalid name {}", self.name);
        ensure!(at >= 0. && at.is_finite(), "expected AT in seconds");
        let tables = tempfile::tempdir()?;
        stills(
            self.name,
            at,
            &pictures(self.camera, self.screen, self.only, tables.path())?,
        )
    }
}

fn stills(name: &str, at: f64, pictures: &[Picture]) -> Result<()> {
    let dir = Path::new("out/stills");
    fs::create_dir_all(dir)?;
    let work = tempfile::tempdir_in(dir)?;
    for p in pictures {
        inside(p, at, at)?;
        let file = format!("{name}.{}.png", p.label);
        let tmp = work.path().join(&file);
        run(ff()
            .args(["-ss", &at.to_string(), "-i"])
            .arg(&p.source)
            .args(["-map", "0:v:0", "-vf"])
            .arg(format!("{}format=rgb24", p.filter))
            .args(["-frames:v", "1", "-update", "1"])
            .arg(&tmp))?;
        ensure!(tmp.is_file(), "{} has no frame at {at}", p.label);
        let file = dir.join(file);
        fs::rename(tmp, &file)?;
        println!("{}", file.canonicalize()?.display());
    }
    Ok(())
}
