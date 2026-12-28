//! Generate a small RGB lookup table with zscale. The decoder can be a
//! different FFmpeg build (e.g. one with HEVC and x264 but no zscale).
use crate::media::*;
use crate::project::Project;
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
pub struct Plan {
    _tables: tempfile::TempDir,
    pub picture: BTreeMap<PathBuf, String>,
    pub layer: BTreeMap<PathBuf, String>,
    pub key: BTreeMap<PathBuf, String>,
}
impl Plan {
    pub fn new(p: &Project) -> Result<Self> {
        let tables = tempfile::tempdir()?;
        let mut picture = BTreeMap::new();
        let mut layer = BTreeMap::new();
        for s in p.scenes.values().filter(|s| s.keep) {
            let path = s
                .broll
                .as_ref()
                .map_or_else(|| p.recording(s).0, |b| b.path.as_path());
            if !picture.contains_key(path) {
                picture.insert(path.to_owned(), filter(path, tables.path(), false)?);
            }
            for l in &s.layers {
                if !layer.contains_key(&l.path) {
                    layer.insert(l.path.clone(), filter(&l.path, tables.path(), true)?);
                }
            }
        }
        let mut key = BTreeMap::new();
        for file in fs::read_dir(tables.path())? {
            let file = file?;
            key.insert(PathBuf::from(file.file_name()), fingerprint(file.path())?);
        }
        Ok(Self {
            _tables: tables,
            picture,
            layer,
            key,
        })
    }
}

pub const SET: &str = "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709";
pub const TAGS: [&str; 6] = [
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
    "-colorspace",
    "bt709",
];

pub fn filter(path: &Path, dir: &Path, alpha: bool) -> Result<String> {
    let metadata = probe(path)?;
    let video = metadata["streams"]
        .as_array()
        .context("streams")?
        .iter()
        .find(|v| v["codec_type"] == "video")
        .context("missing video")?;
    let (transfer, peak) = match video["color_transfer"].as_str() {
        Some("arib-std-b67") => ("arib-std-b67", 5),
        Some("smpte2084") => ("smpte2084", 50),
        _ => return Ok(String::new()),
    };
    let primaries = match video["color_primaries"].as_str() {
        Some("bt709") => "bt709",
        Some("smpte432") => "smpte432",
        _ => "bt2020",
    };
    let matrix = if video["color_space"] == "bt709" {
        "bt709"
    } else {
        "bt2020"
    };
    let lut = dir.join(format!("{transfer}-{primaries}.cube"));
    if !lut.exists() {
        let graph = format!(
            "setparams=color_primaries={primaries}:color_trc={transfer}:colorspace=gbr:range=full,zscale=t=linear:npl=200,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=mobius:peak={peak}:desat=0,zscale=t=bt709,format=gbrp16le,format=rgb48le"
        );
        let generate = |bin: &str| {
            run(Command::new(bin).args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "haldclutsrc=8,format=gbrp16le",
                "-frames:v",
                "1",
                "-vf",
                &graph,
                "-f",
                "rawvideo",
                "-",
            ]))
        };
        let rgb = generate("ffmpeg")
            .or_else(|_| generate("/usr/bin/ffmpeg"))
            .context(
                "HDR conversion needs FFmpeg with zscale and tonemap on PATH or at /usr/bin/ffmpeg",
            )?;
        ensure!(
            rgb.len() == 64 * 64 * 64 * 6,
            "incomplete HDR conversion table"
        );
        let mut table = String::from("LUT_3D_SIZE 64\n");
        for pixel in rgb.as_chunks::<6>().0 {
            let [r, g, b] =
                [0, 2, 4].map(|i| u16::from_le_bytes([pixel[i], pixel[i + 1]]) as f64 / 65535.);
            writeln!(table, "{r:.6} {g:.6} {b:.6}")?;
        }
        fs::write(&lut, table)?;
    }
    let (rgb, yuv) = if alpha {
        ("gbrap16le", "yuva444p")
    } else {
        ("gbrp16le", "yuv444p")
    };
    Ok(format!(
        "scale=in_color_matrix={matrix},format={rgb},lut3d=file='{}',setparams=color_primaries=bt709:color_trc=bt709:colorspace=gbr,scale=out_color_matrix=bt709:out_range=tv,format={yuv},setparams=colorspace=bt709,",
        lut.display()
    ))
}
