use crate::media::*;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

const URL: &str = "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_mobilenetv3_fp32.onnx";
const SHA: &str = "88d4531297118f595bf2fd60f6f566aec2e559393802d1f436c380f0cbbd2828";

pub fn isolate(source: &Path, start: f64, end: f64, width: u32, output: &Path) -> Result<()> {
    let info = probe(source)?;
    ensure!(
        start >= 0.
            && end > start
            && end <= duration(&info)? + 0.001
            && (128..=4096).contains(&width)
            && width.is_multiple_of(2),
        "invalid isolation range or width"
    );
    ensure!(
        !output.exists() && output.extension().is_some_and(|s| s == "mov"),
        "choose a new .mov output"
    );
    let video = info["streams"]
        .as_array()
        .context("streams")?
        .iter()
        .find(|s| s["codec_type"] == "video")
        .context("missing video")?;
    let mut w = video["width"].as_f64().context("width")?;
    let mut h = video["height"].as_f64().context("height")?;
    if video["side_data_list"].as_array().is_some_and(|a| {
        a.iter()
            .any(|x| x["rotation"].as_i64().is_some_and(|d| d % 180 != 0))
    }) {
        std::mem::swap(&mut w, &mut h)
    }
    let height = (width as f64 * h / w / 2.).round() as u32 * 2;
    ensure!((2..=8192).contains(&height), "invalid image height");
    let dir = std::env::home_dir()
        .context("home directory")?
        .join(".cache/cutlet");
    fs::create_dir_all(&dir)?;
    let model = dir.join("rvm.onnx");
    if !model.exists() {
        let file = tempfile::NamedTempFile::new_in(&dir)?;
        run(Command::new("curl")
            .args(["-fsSL", "--retry", "2", "-o"])
            .arg(file.path())
            .arg(URL))?;
        ensure!(
            fingerprint(file.path())? == SHA,
            "model download failed verification"
        );
        file.persist(&model)?;
    }
    ensure!(fingerprint(&model)? == SHA, "unexpected RVM model checksum");
    let worker = tempfile::Builder::new().suffix(".py").tempfile()?;
    fs::write(worker.path(), include_bytes!("../workers/matte.py"))?;
    let parent = output.parent().context("output directory")?;
    fs::create_dir_all(parent)?;
    let tmp = tempfile::Builder::new()
        .suffix(".mov")
        .tempfile_in(parent)?;
    let tables = tempfile::tempdir()?;
    let color = crate::color::filter(source, tables.path(), false)?;
    let mut decoder = ff()
        .args(["-ss", &start.to_string(), "-i"])
        .arg(source)
        .args([
            "-t",
            &(end - start).to_string(),
            "-an",
            "-vf",
            &format!("fps=30,{color}scale={width}:{height}"),
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut matte = Command::new("uv")
        .arg("run")
        .arg(worker.path())
        .arg(&model)
        .args([width.to_string(), height.to_string()])
        .stdin(decoder.stdout.take().unwrap())
        .stdout(Stdio::piped())
        .spawn()?;
    let encoded = ff()
        .args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-video_size",
            &format!("{width}x{height}"),
            "-framerate",
            "30",
            "-i",
            "-",
            "-c:v",
            "qtrle",
            "-pix_fmt",
            "argb",
        ])
        .args(
            ["-vf", crate::color::SET, "-movflags", "+write_colr"]
                .into_iter()
                .filter(|_| !color.is_empty()),
        )
        .arg(tmp.path())
        .stdin(matte.stdout.take().unwrap())
        .status()?;
    let inference = matte.wait()?;
    let decoded = decoder.wait()?;
    ensure!(
        decoded.success() && inference.success() && encoded.success(),
        "matting failed"
    );
    ensure!(duration(&probe(tmp.path())?)? > 0., "empty matte");
    tmp.persist_noclobber(output)?;
    println!("{}", output.display());
    Ok(())
}
