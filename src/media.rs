use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

pub fn run(c: &mut Command) -> Result<Vec<u8>> {
    let o = c
        .output()
        .with_context(|| format!("launching {:?}", c.get_program()))?;
    ensure!(
        o.status.success(),
        "{:?} failed: {}",
        c.get_program(),
        String::from_utf8_lossy(&o.stderr)
    );
    Ok(o.stdout)
}
pub fn ff() -> Command {
    let mut c = Command::new("ffmpeg");
    c.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-y",
    ]);
    c
}
pub fn probe(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&run(Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path))?)?)
}
pub fn duration(info: &Value) -> Result<f64> {
    Ok(info["format"]["duration"]
        .as_str()
        .context("missing duration")?
        .parse()?)
}
pub fn audio_map(track: usize) -> Result<String> {
    let index = track.checked_sub(1).context("audio tracks start at 1")?;
    Ok(format!("0:a:{index}"))
}
pub fn audio(path: &Path, track: usize) -> Result<Vec<f32>> {
    Ok(run(ff().arg("-i").arg(path).args([
        "-map",
        &audio_map(track)?,
        "-vn",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-f",
        "s16le",
        "-",
    ]))?
    .as_chunks::<2>()
    .0
    .iter()
    .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.)
    .collect())
}
pub fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
pub fn fingerprint(path: impl AsRef<Path>) -> Result<String> {
    let mut h = Sha256::new();
    let mut file = fs::File::open(&path).with_context(|| path.as_ref().display().to_string())?;
    std::io::copy(&mut file, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
pub fn root() -> Result<PathBuf> {
    let bytes =
        run(Command::new("git").args(["rev-parse", "--path-format=absolute", "--git-common-dir"]))?;
    Ok(PathBuf::from(String::from_utf8(bytes)?.trim()))
}
pub fn cache() -> Result<PathBuf> {
    let dir = root()?.join("cutlet");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> Result<()> {
    let path = path.as_ref();
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(data.as_ref())?;
    tmp.persist(path)?;
    Ok(())
}
pub fn save(path: impl AsRef<Path>, data: &impl serde::Serialize) -> Result<()> {
    write(path, serde_json::to_vec_pretty(data)?)
}
pub fn cached(path: &Path, produce: impl FnOnce(&Path) -> Result<()>) -> Result<bool> {
    let stamp = path.with_extension("sha256");
    if path.exists() && fs::read_to_string(&stamp).ok() == Some(fingerprint(path)?) {
        return Ok(false);
    }
    let dir = tempfile::tempdir_in(path.parent().context("cache directory")?)?;
    let tmp = dir.path().join(path.file_name().context("cache filename")?);
    produce(&tmp)?;
    let sha = fingerprint(&tmp)?;
    fs::rename(tmp, path)?;
    write(stamp, sha)?;
    Ok(true)
}
pub fn html(template: &str, script: &str, data: &Value) -> String {
    template
        .replace("/*SCRIPT*/", script)
        .replace("/*DATA*/", &data.to_string().replace('<', "\\u003c"))
}
