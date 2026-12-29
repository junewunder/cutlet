use crate::{
    editing,
    media::{fingerprint, hash, html},
    project::{Project, valid_id},
    ui,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tiny_http::{Header, Method, Request, Response, ResponseBox, Server};

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).unwrap()
}
fn field<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}
fn text(body: String, mime: &str) -> ResponseBox {
    Response::from_data(body.into_bytes())
        .with_header(header("Content-Type", mime))
        .boxed()
}
fn json_reply(body: Value) -> ResponseBox {
    text(body.to_string(), "application/json")
}
fn page(body: String) -> ResponseBox {
    text(body, "text/html; charset=utf-8")
}

pub fn run() -> Result<()> {
    Project::load()?;
    let server = Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("{e}"))?;
    let host = server.server_addr().to_string();
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("{e}"))?;
    let prefix = format!("/{}/", hash(secret));
    println!("Private editor (Ctrl+C to stop) http://{host}{prefix}");
    const POLICY: &str = concat!(
        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; ",
        "media-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    );
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for mut req in server.incoming_requests() {
                    let reply = route(&mut req, &host, &prefix).unwrap_or_else(|e| {
                        text(format!("{e:#}"), "text/plain; charset=utf-8").with_status_code(409)
                    });
                    let _ = req.respond(
                        reply
                            .with_header(header("Cache-Control", "no-store"))
                            .with_header(header("Referrer-Policy", "no-referrer"))
                            .with_header(header("Cross-Origin-Resource-Policy", "same-origin"))
                            .with_header(header("X-Content-Type-Options", "nosniff"))
                            .with_header(header("Content-Security-Policy", POLICY)),
                    );
                }
            });
        }
    });
    Ok(())
}

fn route(req: &mut Request, host: &str, prefix: &str) -> Result<ResponseBox> {
    let denied = || Response::empty(403).boxed();
    let Some(path) = req.url().strip_prefix(prefix).map(str::to_owned) else {
        return Ok(denied());
    };
    if field(req, "Host") != Some(host) {
        return Ok(denied());
    }
    if req.method() == &Method::Post {
        if field(req, "Origin") != Some(format!("http://{host}").as_str())
            || field(req, "Content-Type") != Some("application/json")
            || !matches!(path.as_str(), "save" | "notes")
        {
            return Ok(denied());
        }
        const LIMIT: usize = 32 * 1024 * 1024;
        ensure!(
            req.body_length().is_some_and(|n| n <= LIMIT),
            "invalid draft size"
        );
        let mut bytes = Vec::new();
        req.as_reader().take(LIMIT as u64).read_to_end(&mut bytes)?;
        let data: Value = serde_json::from_slice(&bytes)?;
        let _guard = ui::lock()?;
        let revision = if path == "save" {
            ui::apply(&data)?
        } else {
            ui::append(&data["notes"], Some(&data["report"]))?
        };
        return Ok(json_reply(json!({"revision":revision})));
    }
    if !matches!(req.method(), Method::Get | Method::Head) {
        return Ok(denied());
    }
    match path.as_str() {
        "" => {
            let _guard = ui::lock()?;
            ensure!(
                !Path::new("out").is_symlink() && !Path::new("out/takes").is_symlink(),
                "unsafe output directory"
            );
            let mut p = Project::load()?;
            editing::scan(&mut p);
            Ok(page(ui::player_page(&p, true)?))
        }
        "state" => Ok(json_reply(
            json!({"revision":fingerprint("edit.json")?, "report":fingerprint("out/report.json").ok()}),
        )),
        "review" => {
            let _guard = ui::lock()?;
            let bytes = fs::read("edit.json")?;
            let edit: Value = serde_json::from_slice(&bytes)?;
            let report = ui::report(&edit, &hash(&bytes))?;
            let notes: Vec<_> = edit["notes"]
                .as_array()
                .context("missing notes")?
                .iter()
                .filter(|n| {
                    n.get("repeat_id").is_none()
                        && n["sha256"].is_string()
                        && n["sha256"]
                            == report["versions"][n["version"].as_str().unwrap_or("")]["sha256"]
                })
                .collect();
            let data = json!({"screening":report,"report":hash(report.to_string()),"file":fingerprint("out/report.json")?,"saved":notes,"revision":hash(bytes)});
            Ok(page(html(
                include_str!("../web/review.html"),
                include_str!("../web/dist/review.js"),
                &data,
            )))
        }
        _ => media(req, &path),
    }
}

fn media(req: &Request, path: &str) -> Result<ResponseBox> {
    let (file, digest) = path.split_once('?').context("unknown resource")?;
    let stem = file.strip_suffix(".mp4").context("unknown resource")?;
    ensure!(
        valid_id(stem.strip_prefix("takes/").unwrap_or(stem)),
        "invalid media"
    );
    let path = Path::new("out").join(file);
    ensure!(
        !Path::new("out").is_symlink()
            && !path.parent().unwrap().is_symlink()
            && !path.is_symlink(),
        "unsafe media"
    );
    let project = Project::load()?;
    ensure!(
        stem == "source"
            || project.versions.contains_key(stem)
            || stem
                .strip_prefix("takes/")
                .is_some_and(|id| project.takes.contains_key(id)),
        "unknown media"
    );
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid media revision"
    );
    let mut stream = fs::File::open(path)?;
    let len = stream.metadata()?.len();
    ensure!(len > 0, "empty media");
    verify(&mut stream, digest)?;
    let range = field(req, "Range");
    let (start, end) = if let Some(raw) = range {
        let Some((start, end)) = byte_range(raw, len) else {
            return Ok(Response::empty(416)
                .with_header(header("Content-Range", &format!("bytes */{len}")))
                .boxed());
        };
        (start, end)
    } else {
        (0, len - 1)
    };
    stream.seek(SeekFrom::Start(start))?;
    let size = end - start + 1;
    let mut reply = Response::new(
        tiny_http::StatusCode(200),
        vec![
            header("Content-Type", "video/mp4"),
            header("Accept-Ranges", "bytes"),
        ],
        stream.take(size),
        Some(size as usize),
        None,
    );
    if range.is_some() {
        reply = reply.with_status_code(206).with_header(header(
            "Content-Range",
            &format!("bytes {start}-{end}/{len}"),
        ));
    }
    Ok(reply.boxed())
}
fn byte_range(raw: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = raw.strip_prefix("bytes=")?.split_once('-')?;
    let start = if a.is_empty() {
        len.saturating_sub(b.parse().ok()?)
    } else {
        a.parse().ok()?
    };
    let end = if b.is_empty() || a.is_empty() {
        len.checked_sub(1)?
    } else {
        b.parse::<u64>().ok()?.min(len.checked_sub(1)?)
    };
    (start <= end).then_some((start, end))
}

// A seek may request many byte ranges. Hash the opened file once per inode and
// change time. A render publishes by rename, leaving ongoing streams intact.
fn verify(stream: &mut fs::File, digest: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::{
        collections::HashMap,
        os::unix::fs::MetadataExt,
        sync::{LazyLock, Mutex},
    };
    type Identity = (u64, u64, i64, i64);
    static VERIFIED: LazyLock<Mutex<HashMap<String, Identity>>> = LazyLock::new(Default::default);
    let m = stream.metadata()?;
    let key = (m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
    if VERIFIED.lock().unwrap().get(digest) == Some(&key) {
        return Ok(());
    }
    let mut sha = Sha256::new();
    std::io::copy(stream, &mut sha)?;
    ensure!(
        format!("{:x}", sha.finalize()) == digest,
        "media changed, reload"
    );
    VERIFIED.lock().unwrap().insert(digest.into(), key);
    Ok(())
}

#[test]
fn ranges() {
    assert_eq!(byte_range("bytes=2-4", 10), Some((2, 4)));
    assert_eq!(byte_range("bytes=5-", 10), Some((5, 9)));
    assert_eq!(byte_range("bytes=-2", 10), Some((8, 9)));
    assert_eq!(byte_range("bytes=10-", 10), None);
    assert_eq!(byte_range("bytes=5-3", 10), None);
    assert_eq!(byte_range("bytes=1-2,4-5", 10), None);
}
