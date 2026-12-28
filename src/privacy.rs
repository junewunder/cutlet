//! Private OCR evidence. Publish a complete set atomically or leave no pass.
use crate::{media::*, render, screen::valid_box};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Stdio},
};

const FILE: &str = ".cutlet/privacy.json";
const STAMP: &str = ".cutlet/privacy.sha256";
const WORKER: &[u8] = include_bytes!("../workers/privacy.py");
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Email,
    Home,
    Password,
    Token,
    Account,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Finding {
    frame: usize,
    kind: Kind,
    #[serde(rename = "box")]
    region: [f64; 4],
    #[serde(default)]
    user_approved_reason: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    samples: usize,
    findings: Vec<Finding>,
}
#[derive(Serialize, Deserialize)]
struct Record {
    sha256: String,
    scan: Scan,
}
#[derive(Serialize, Deserialize)]
pub struct Audit {
    worker: String,
    versions: BTreeMap<String, Record>,
}

fn validate(scan: &Scan, frames: usize) -> Result<()> {
    ensure!(
        frames > 0
            && scan.samples == frames.div_ceil(15) + usize::from(!(frames - 1).is_multiple_of(15))
            && scan
                .findings
                .iter()
                .all(|f| f.frame < frames && valid_box(f.region)),
        "incomplete privacy check"
    );
    Ok(())
}
fn store(audit: &Audit) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(audit)?;
    write(FILE, &bytes)?;
    write(STAMP, hash(bytes))
}
fn read(report: &Value) -> Result<Audit> {
    let bytes = fs::read(FILE).context("run cutlet privacy before release")?;
    ensure!(
        fs::read_to_string(STAMP).ok() == Some(hash(&bytes)),
        "privacy evidence changed, rerun cutlet privacy"
    );
    let audit: Audit = serde_json::from_slice(&bytes)?;
    let versions = report["versions"].as_object().context("missing versions")?;
    ensure!(
        audit.worker == hash(WORKER)
            && audit.versions.len() == versions.len()
            && !versions.is_empty(),
        "rerun cutlet privacy"
    );
    for (name, v) in versions {
        let r = audit.versions.get(name).context("missing privacy check")?;
        ensure!(
            v["sha256"] == r.sha256,
            "master changed, rerun cutlet privacy"
        );
        validate(
            &r.scan,
            v["frames"].as_u64().context("missing frame count")? as usize,
        )?;
    }
    Ok(audit)
}
pub fn cleared(report: &Value) -> Result<Audit> {
    let audit = read(report)?;
    ensure!(
        audit
            .versions
            .values()
            .all(|r| r.scan.findings.iter().all(|f| f
                .user_approved_reason
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty()))),
        "unresolved privacy findings in .cutlet/privacy.json"
    );
    Ok(audit)
}
pub fn run_check(allow: Option<&str>, reason: Option<&str>, approved: bool) -> Result<()> {
    if let Some(id) = allow {
        ensure!(approved, "explicit user approval required");
        let reason = reason
            .filter(|s| !s.trim().is_empty())
            .context("give a reason without sensitive text")?;
        let mut audit = read(&render::evidence()?)?;
        let (name, n) = id.rsplit_once('/').context("expected VERSION/INDEX")?;
        let hit = audit
            .versions
            .get_mut(name)
            .and_then(|r| r.scan.findings.get_mut(n.parse::<usize>().ok()?))
            .context("unknown privacy finding")?;
        hit.user_approved_reason = Some(reason.to_owned());
        return store(&audit);
    }
    ensure!(
        !approved && reason.is_none(),
        "provide --allow VERSION/INDEX"
    );
    fs::create_dir_all(".cutlet")?;
    if Path::new(FILE).try_exists()? {
        fs::remove_file(FILE)?;
    }
    let report = render::evidence()?;
    let dir = tempfile::tempdir()?;
    let worker = dir.path().join("privacy.py");
    fs::write(&worker, WORKER)?;
    let mut audit = Audit {
        worker: hash(WORKER),
        versions: BTreeMap::new(),
    };
    for (name, v) in report["versions"].as_object().context("missing versions")? {
        let frames = v["frames"].as_u64().context("missing frame count")? as usize;
        let file = v["master"].as_str().context("missing master")?;
        let output = dir.path().join(format!("{name}.json"));
        let status = Command::new("uv")
            .arg("run")
            .arg(&worker)
            .arg(file)
            .arg(frames.to_string())
            .arg(&output)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("local privacy check requires uv")?;
        ensure!(
            status.success(),
            "local OCR failed, check uv and RapidOCR installation"
        );
        let scan: Scan = serde_json::from_slice(&fs::read(output)?)
            .map_err(|_| anyhow::anyhow!("invalid OCR result"))?;
        validate(&scan, frames)?;
        let sha256 = fingerprint(file)?;
        ensure!(
            v["sha256"] == sha256
                && scan
                    .findings
                    .iter()
                    .all(|f| f.user_approved_reason.is_none()),
            "invalid privacy evidence"
        );
        println!(
            "{name}: {} samples, {} masked findings",
            scan.samples,
            scan.findings.len()
        );
        for (i, f) in scan.findings.iter().enumerate() {
            println!(
                "{name}/{i} {:.2}s {} [masked]",
                f.frame as f64 / 30.,
                serde_json::to_string(&f.kind)?
            );
        }
        audit.versions.insert(name.clone(), Record { sha256, scan });
    }
    store(&audit)
}
