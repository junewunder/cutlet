//! Measure the alpha boundary after the same crop, flip and resize as the
//! overlay. Keep only the portion strictly inside the canvas.
use crate::{media::*, project::*};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read},
    process::Stdio,
};

#[derive(Serialize, Deserialize)]
pub struct Slice {
    layer: usize,
    edge: String,
    longest: usize,
    solid: usize,
    frames: Vec<usize>,
}

fn contact(values: impl Iterator<Item = u8>) -> (usize, usize) {
    let (mut run, mut longest, mut solid) = (0, 0, 0);
    for alpha in values {
        if alpha >= 128 {
            run += 1;
            solid += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    (longest, solid)
}

pub fn measure(scene: &Scene, [cw, ch]: [u32; 2]) -> Result<Vec<Slice>> {
    let mut slices = vec![];
    for (i, l) in scene.layers.iter().enumerate() {
        let metadata = probe(&l.path)?;
        let pix = metadata["streams"]
            .as_array()
            .context("streams")?
            .iter()
            .find(|v| v["codec_type"] == "video")
            .and_then(|v| v["pix_fmt"].as_str())
            .context("layer pixel format")?;
        if ![
            "yuva", "gbrap", "argb", "abgr", "rgba", "bgra", "ya", "pal8", "ayuv", "vuya",
        ]
        .iter()
        .any(|prefix| pix.starts_with(prefix))
        {
            continue;
        }
        let chain = crate::encode::layer_geometry(l, cw, "");
        let mut child = ff()
            .args([
                "-ss",
                &l.start.to_string(),
                "-t",
                &l.duration.to_string(),
                "-i",
            ])
            .arg(&l.path)
            .args([
                "-an",
                "-vf",
                &format!("{chain},format=rgba,alphaextract"),
                "-f",
                "yuv4mpegpipe",
                "-",
            ])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stream = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stream.read_line(&mut line)?;
        let dim = |prefix: char| -> Result<usize> {
            Ok(line
                .split_whitespace()
                .find_map(|s| s.strip_prefix(prefix))
                .context("layer dimensions")?
                .parse()?)
        };
        let (w, h) = (dim('W')?, dim('H')?);
        // Test the intended frame boundary before chroma alignment. A flush
        // edge can move inward one pixel when overlay snaps to the 4:2:0 grid.
        let x = (l.x * cw as f64 - w as f64 / 2.).round() as i64;
        let y = (l.y * ch as f64 - h as f64 / 2.).round() as i64;
        let right = x + w as i64;
        let bottom = y + h as i64;
        let cols = (-x).clamp(0, w as i64) as usize..(cw as i64 - x).clamp(0, w as i64) as usize;
        let rows = (-y).clamp(0, h as i64) as usize..(ch as i64 - y).clamp(0, h as i64) as usize;
        let mut edges = ["top", "bottom", "left", "right"].map(|edge| Slice {
            layer: i + 1,
            edge: edge.into(),
            longest: 0,
            solid: 0,
            frames: vec![],
        });
        let mut frame = vec![0; w * h];
        let mut n = (l.at * 30.).floor() as usize;
        loop {
            line.clear();
            if stream.read_line(&mut line)? == 0 {
                break;
            }
            ensure!(line.starts_with("FRAME"), "invalid layer frame");
            stream.read_exact(&mut frame)?;
            let at = n as f64 / 30.;
            if n < scene.frames() && at >= l.at && at < l.at + l.duration {
                for (k, pos, limit) in [(0, y, ch), (1, bottom, ch), (2, x, cw), (3, right, cw)] {
                    if pos <= 0 || pos >= limit as i64 {
                        continue;
                    }
                    let (longest, solid) = match k {
                        0 => contact(cols.clone().map(|j| frame[j])),
                        1 => contact(cols.clone().map(|j| frame[(h - 1) * w + j])),
                        2 => contact(rows.clone().map(|j| frame[j * w])),
                        _ => contact(rows.clone().map(|j| frame[(j + 1) * w - 1])),
                    };
                    if solid > 0 {
                        let e = &mut edges[k];
                        e.longest = e.longest.max(longest);
                        e.solid = e.solid.max(solid);
                        e.frames.push(n);
                    }
                }
            }
            n += 1;
        }
        ensure!(child.wait()?.success(), "decoding layer alpha failed");
        slices.extend(edges.into_iter().filter(|e| !e.frames.is_empty()));
    }
    Ok(slices)
}

pub fn append(v: &mut Value, id: &str, offset: usize, slices: &[Slice]) {
    for e in slices {
        let mut ranges: Vec<[usize; 2]> = vec![];
        for frame in e.frames.iter().map(|n| n + offset) {
            if let Some(last) = ranges.last_mut()
                && last[1] == frame
            {
                last[1] += 1;
            } else {
                ranges.push([frame, frame + 1]);
            }
        }
        let when = ranges
            .iter()
            .map(|[a, b]| format!("{:.2}–{:.2}s", *a as f64 / 30., *b as f64 / 30.))
            .collect::<Vec<_>>()
            .join(", ");
        v["info"].as_array_mut().unwrap().push(json!(format!(
            "{id} layer {} {}, {when}: longest slice {} px total, {} px continuous, {} frame{}",
            e.layer,
            e.edge,
            e.solid,
            e.longest,
            e.frames.len(),
            if e.frames.len() == 1 { "" } else { "s" }
        )));
        v["slices"].as_array_mut().unwrap().push(json!({"id":id,"layer":e.layer,"edge":e.edge,"longest_px":e.solid,"longest_run_px":e.longest,"frames":e.frames.len(),"frame_ranges":ranges}));
    }
}

#[test]
fn contact_finds_the_longest_run_wherever_it_is() {
    assert_eq!(
        contact([255, 0, 200, 128, 255, 127, 255, 255].into_iter()),
        (3, 6)
    );
}
