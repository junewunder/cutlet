//! Source-space framing and a lightweight screen activity index.
use crate::{media::*, project::Scene};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{io::Read, path::Path, process::Stdio};

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Point([f64; 2]),
    Region([f64; 4]),
}
impl Target {
    fn center(&self) -> [f64; 2] {
        match *self {
            Self::Point(p) => p,
            Self::Region([x, y, w, h]) => [x + w / 2., y + h / 2.],
        }
    }
    fn valid(&self) -> bool {
        match *self {
            Self::Point(p) => p.iter().all(|v| (0.0..=1.).contains(v)),
            Self::Region(b) => valid_box(b),
        }
    }
}
pub fn valid_box([x, y, w, h]: [f64; 4]) -> bool {
    x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1.000001 && y + h <= 1.000001
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    at: f64,
    zoom: f64,
    target: Target,
}
impl Scene {
    pub fn validate_motion(&self, id: &str) -> Result<()> {
        ensure!(
            !self.extra.contains_key("speed"),
            "{id}: speed is supported only inside broll, never on narration"
        );
        ensure!(
            self.target.as_ref().is_none_or(Target::valid),
            "{id}: invalid target"
        );
        let mut last = 0.;
        for m in &self.moves {
            ensure!(
                m.at > last
                    && m.at <= self.end - self.start + 1e-6
                    && (1.0..=6.).contains(&m.zoom)
                    && m.target.valid(),
                "{id}: invalid zoom move"
            );
            last = m.at;
        }
        Ok(())
    }
    pub fn framing(&self, [w, h]: [u32; 2]) -> String {
        if self.target.is_none() && self.moves.is_empty() {
            let [zw, zh] = [w, h].map(|x| 2 * (x as f64 * self.zoom / 2.).ceil() as u32);
            return format!("scale={zw}:{zh}:force_original_aspect_ratio=increase,crop={w}:{h}");
        }
        let [x, y] = self
            .target
            .as_ref()
            .map(Target::center)
            .unwrap_or([0.5, 0.5]);
        let mut prev = [self.zoom, x, y];
        let mut expr = prev.map(|v| v.to_string());
        let mut last = 0.;
        // Each eased delta stays applied after reaching its keyframe.
        for m in &self.moves {
            let [x, y] = m.target.center();
            let next = [m.zoom, x, y];
            for i in 0..3 {
                let delta = next[i] - prev[i];
                if delta != 0. {
                    expr[i].push_str(&format!(
                        "+({delta})*(1-cos(PI*clip((t-{last})/{},0,1)))/2",
                        m.at - last
                    ));
                }
            }
            last = m.at;
            prev = next;
        }
        let [z, x, y] = expr;
        format!(
            "scale=w='ceil({w}*({z})/2)*2':h='ceil({h}*({z})/2)*2':eval=frame:force_original_aspect_ratio=increase,crop={w}:{h}:x='clip(iw*({x})-ow/2,0,iw-ow)':y='clip(ih*({y})-oh/2,0,ih-oh)'"
        )
    }
}

pub fn index(path: &Path) -> Result<()> {
    let end = duration(&probe(path)?)?;
    let mut child = ff()
        .arg("-i")
        .arg(path)
        .args([
            "-an",
            "-vf",
            "fps=5,scale=320:180",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let mut prev = vec![0u8; 320 * 180 * 3];
    let mut frame = prev.clone();
    let mut events = vec![];
    let mut last = 0.;
    let mut n = 0;
    while pipe.read(&mut frame[..1])? != 0 {
        pipe.read_exact(&mut frame[1..])?;
        let at = n as f64 / 5.;
        if n > 0 {
            let (mut x, mut y, mut right, mut bottom, mut changed) = (320, 180, 0, 0, 0);
            for (i, (a, b)) in frame
                .as_chunks::<3>()
                .0
                .iter()
                .zip(prev.as_chunks::<3>().0)
                .enumerate()
            {
                if a.iter().zip(b).any(|(u, v)| u.abs_diff(*v) > 32) {
                    changed += 1;
                    x = x.min(i % 320);
                    y = y.min(i / 320);
                    right = right.max(i % 320 + 1);
                    bottom = bottom.max(i / 320 + 1);
                }
            }
            if changed >= 20 {
                if at - last >= 1.2 {
                    events.push(json!({"kind":"idle","at":last,"until":at-0.2}));
                }
                let area = (right - x) * (bottom - y);
                let kind = if changed > 11520 || (area > 34560 && changed > 1800) {
                    "page"
                } else {
                    "region"
                };
                events.push(json!({"kind":kind,"at":at,"box":[x as f64/320.,y as f64/180.,(right-x) as f64/320.,(bottom-y) as f64/180.]}));
                last = at;
            }
        }
        std::mem::swap(&mut frame, &mut prev);
        n += 1;
    }
    ensure!(child.wait()?.success() && n > 0, "screen decode failed");
    if end - last >= 1. {
        events.push(json!({"kind":"idle","at":last,"until":end}));
    }
    std::fs::create_dir_all("out")?;
    save("out/events.json", &events)?;
    println!("{} events in out/events.json", events.len());
    Ok(())
}
