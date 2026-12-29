//! Headless Chromium over a private, NUL-delimited DevTools pipe.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub type Files = BTreeMap<String, Vec<u8>>;
const ORIGIN: &str = "https://cutlet.invalid/";
pub fn installed() -> Result<(String, String)> {
    for bin in [
        "chromium-browser",
        "chromium",
        "google-chrome",
        "google-chrome-stable",
    ] {
        if let Ok(o) = Command::new(bin).arg("--version").output()
            && o.status.success()
        {
            return Ok((bin.into(), String::from_utf8(o.stdout)?));
        }
    }
    bail!("HTML layers need a local Chromium or Google Chrome on PATH")
}

// Inherit a network restriction in the browser and all its children. Only
// local IPC sockets are needed. Keep Chromium's own sandbox enabled too.
#[cfg(target_os = "linux")]
fn offline() -> std::io::Result<()> {
    use libc::*;
    let ins = |code, jt, jf, k| sock_filter { code, jt, jf, k };
    let mut rules = [
        ins(0x20, 0, 0, 0), // seccomp_data.nr
        ins(0x15, 0, 3, SYS_socket as u32),
        ins(0x20, 0, 0, 16), // args[0]: socket family
        ins(0x15, 1, 0, AF_UNIX as u32),
        ins(0x06, 0, 0, SECCOMP_RET_ERRNO | EACCES as u32),
        ins(0x06, 0, 0, SECCOMP_RET_ALLOW),
    ];
    let prog = sock_fprog {
        len: rules.len() as u16,
        filter: rules.as_mut_ptr(),
    };
    // SAFETY: the kernel copies the live array during prctl.
    unsafe {
        if prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            || prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &prog) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

pub struct Browser<'a> {
    process: Child,
    _profile: tempfile::TempDir,
    pipe: BufReader<UnixStream>,
    session: Option<String>,
    id: u64,
    files: &'a Files,
    loaded: Option<String>,
    document: bool,
}
impl Drop for Browser<'_> {
    fn drop(&mut self) {
        let _ = self.send("Browser.close", json!({}));
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
impl<'a> Browser<'a> {
    pub fn open(bin: &str, files: &'a Files, entry: &str, data: &Value) -> Result<Self> {
        let profile = tempfile::tempdir()?;
        let (pipe, child) = UnixStream::pair()?;
        let timeout = Some(Duration::from_secs(20));
        pipe.set_read_timeout(timeout)?;
        pipe.set_write_timeout(timeout)?;
        let fd = child.as_raw_fd();
        let mut cmd = Command::new(bin);
        cmd.env("HOME", profile.path())
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("CHROMIUM_USER_FLAGS")
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--disable-background-networking",
                "--no-first-run",
                "--disable-extensions",
                "--disable-sync",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-dev-shm-usage",
                "--disable-breakpad",
                "--no-default-browser-check",
                "--disable-gpu",
                "--host-resolver-rules=MAP * ~NOTFOUND",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: only async-signal-safe descriptor operations and the
        // Linux syscall filter run between fork and exec. fd lives through spawn.
        unsafe {
            cmd.pre_exec(move || {
                let tmp = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 5);
                if tmp < 0 || libc::dup2(tmp, 3) < 0 || libc::dup2(tmp, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                offline()?;
                Ok(())
            });
        }
        let process = cmd.spawn()?;
        drop(child);
        let mut c = Self {
            process,
            _profile: profile,
            pipe: BufReader::new(pipe),
            session: None,
            id: 0,
            files,
            loaded: None,
            document: false,
        };
        let target = c.call("Target.createTarget", json!({"url":"about:blank"}))?;
        let session = c.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
        )?;
        c.session = Some(
            session["sessionId"]
                .as_str()
                .context("no browser session")?
                .into(),
        );
        for domain in [
            "Page.enable",
            "Runtime.enable",
            "Fetch.enable",
            "Network.enable",
        ] {
            c.call(domain, json!({}))?;
        }
        c.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        c.call("Page.setLifecycleEventsEnabled", json!({"enabled":true}))?;
        c.call("Emulation.setDeviceMetricsOverride",json!({"width":data["width"],"height":data["height"],"deviceScaleFactor":1,"mobile":false}))?;
        c.call(
            "Emulation.setDefaultBackgroundColorOverride",
            json!({"color":{"r":0,"g":0,"b":0,"a":0}}),
        )?;
        // Do not let short animations finish while fonts or assets load.
        c.call("Animation.enable", json!({}))?;
        c.call("Animation.setPlaybackRate", json!({"playbackRate":0}))?;
        let init = format!(
            "window.cutlet={data};window.__cutletFailed=false;for(const event of ['error','unhandledrejection','securitypolicyviolation']) addEventListener(event,()=>window.__cutletFailed=true,true);"
        );
        c.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source":init}),
        )?;
        let entry =
            percent_encoding::utf8_percent_encode(entry, percent_encoding::NON_ALPHANUMERIC);
        let nav = c.call("Page.navigate", json!({"url":format!("{ORIGIN}{entry}")}))?;
        let loader = nav["loaderId"].as_str().context("page navigation failed")?;
        let start = Instant::now();
        while c.loaded.as_deref() != Some(loader) {
            c.read(start)?;
        }
        c.eval(
            r#"
            await document.fonts.ready;
            await Promise.all([...document.images].map(i=>i.decode()));
            if([...document.fonts].some(f=>f.status==='error'))throw Error();
        "#,
        )
        .context("page fonts or images failed")?;
        Ok(c)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.id += 1;
        let mut m = json!({"id":self.id,"method":method,"params":params});
        if let Some(session) = &self.session {
            m["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&m)?;
        bytes.push(0);
        self.pipe.get_mut().write_all(&bytes)?;
        Ok(self.id)
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        let start = Instant::now();
        loop {
            let mut m = self
                .read(start)
                .with_context(|| format!("Chromium {method}"))?;
            if m["id"] == id {
                return Ok(m["result"].take());
            }
        }
    }
    fn read(&mut self, start: Instant) -> Result<Value> {
        ensure!(start.elapsed() < Duration::from_secs(30), "page timed out");
        let mut buf = vec![];
        self.pipe.read_until(0, &mut buf)?;
        ensure!(buf.pop() == Some(0), "Chromium closed the DevTools pipe");
        let m: Value = serde_json::from_slice(&buf)?;
        ensure!(
            m.get("error").is_none(),
            "DevTools request failed: {}",
            m["error"]["message"]
        );
        let p = &m["params"];
        match m["method"].as_str().unwrap_or_default() {
            "Fetch.requestPaused" => self.serve(p)?,
            "Page.lifecycleEvent" if p["name"] == "load" => {
                self.loaded = p["loaderId"].as_str().map(String::from)
            }
            "Runtime.exceptionThrown"
            | "Page.javascriptDialogOpening"
            | "Inspector.targetCrashed" => bail!(
                "page script failed at line {}",
                p["exceptionDetails"]["lineNumber"]
            ),
            "Network.loadingFailed" | "Network.webSocketCreated" | "Page.windowOpen" => {
                bail!("missing or blocked page resource")
            }
            _ => {}
        }
        Ok(m)
    }
    fn serve(&mut self, p: &Value) -> Result<()> {
        let url = p["request"]["url"].as_str().context("missing URL")?;
        let path = url
            .strip_prefix(ORIGIN)
            .context("blocked network request")?
            .split(['?', '#'])
            .next()
            .unwrap();
        let path = percent_encoding::percent_decode_str(path).decode_utf8()?;
        if p["resourceType"] == "Document" {
            ensure!(!self.document, "blocked page navigation");
            self.document = true;
        }
        let mut status = 200;
        let body = match self.files.get(path.as_ref()) {
            Some(bytes) => STANDARD.encode(bytes),
            None if path == "favicon.ico" && p["resourceType"] == "Other" => {
                status = 204;
                String::new()
            }
            None => bail!("missing page file or blocked path outside page folder"),
        };
        let mime = match path
            .rsplit('.')
            .next()
            .unwrap()
            .to_ascii_lowercase()
            .as_str()
        {
            "html" | "htm" => "text/html; charset=utf-8",
            "js" | "mjs" => "text/javascript",
            "css" => "text/css",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "json" => "application/json",
            "woff2" => "font/woff2",
            "woff" => "font/woff",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "wasm" => "application/wasm",
            _ => "application/octet-stream",
        };
        let policy = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; object-src 'none'; frame-src 'none'; worker-src 'none'; base-uri 'none'; form-action 'none'; sandbox allow-scripts allow-same-origin";
        self.send("Fetch.fulfillRequest",json!({"requestId":p["requestId"],"responseCode":status,"body":body,"responseHeaders":[{"name":"Content-Type","value":mime},{"name":"Content-Security-Policy","value":policy}]}))?;
        Ok(())
    }
    fn eval(&mut self, code: &str) -> Result<()> {
        let expression = format!("(async()=>{{{code} return !window.__cutletFailed}})()");
        let r=self.call("Runtime.evaluate",json!({"expression":expression,"awaitPromise":true,"returnByValue":true,"timeout":15000}))?;
        ensure!(
            r["result"]["value"] == true,
            "page script failed or resource blocked"
        );
        Ok(())
    }
    pub fn frame(&mut self, n: usize) -> Result<Vec<u8>> {
        self.eval(&format!(
            r#"
            const t={n}/30;
            if (window.seek) await window.seek(t);
            for (const a of document.getAnimations()) {{
                a.pause();
                a.currentTime=t*1000;
            }}
            await document.fonts.ready;
        "#
        ))
        .with_context(|| format!("page frame {n}"))?;
        let png = self.call(
            "Page.captureScreenshot",
            json!({"format":"png","optimizeForSpeed":true}),
        )?;
        Ok(STANDARD.decode(png["data"].as_str().context("missing page screenshot")?)?)
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_page_cannot_open_a_network_connection() {
    let dial = |offline_first: bool| {
        let mut cmd = Command::new("bash");
        cmd.args(["-c", "exec 3<>/dev/tcp/127.0.0.1/1"]);
        if offline_first {
            // SAFETY: offline only makes system calls.
            unsafe { cmd.pre_exec(offline) };
        }
        String::from_utf8(cmd.output().unwrap().stderr).unwrap()
    };
    assert!(dial(false).contains("refused"), "{}", dial(false));
    assert!(dial(true).contains("Permission denied"), "{}", dial(true));
}
