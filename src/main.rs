mod browser;
mod cli;
mod clips;
mod color;
mod demo;
mod dialogue;
mod editing;
mod encode;
mod isolate;
mod look;
mod made;
mod media;
mod pages;
mod privacy;
mod project;
mod qc;
mod render;
mod repeats;
mod replay;
mod screen;
mod serve;
mod slices;
mod ui;
mod worker;
use std::process::ExitCode;
use wf::{
    Ask, Check, Codex, Cx, Factory, JobTarget, MustRunTests, OperatorCheck, Outcome, ReviewAsk,
    Reviewed, Run, RunCheck, Said, SignedDuration, Stop, Unit, Verdict,
};

fn main() -> ExitCode {
    if cli::video_help() {
        return ExitCode::SUCCESS;
    }
    let model = std::env::var("CUTLET_MODEL").unwrap_or_else(|_| "gpt-6.3-astra".into());
    cli::register(Factory::new("cutlet"))
        .built_from("Cargo.toml", env!("CARGO_BIN_NAME"))
        .slot("cutlet-encoder", 1)
        .env("CUTLET_MODEL", &model)
        .worker(worker::Watching(Codex::new(&model)))
        .remote("edits", "main")
        .code_also_on("origin")
        .requires("fc-match")
        .operator_job(focus())
        .job_target(JobTarget {
            job: "focus".into(),
            description: "A scene ID from edit.json, with its adjacent cuts".into(),
            args: scene_target,
        })
        .operator_job(animate())
        .job_target(JobTarget {
            job: "animate".into(),
            description: "An HTML page such as pages/title/index.html. Writes out/animation.mov"
                .into(),
            args: page_target,
        })
        .operator_job(isolate())
        .job_target(JobTarget {
            job: "isolate".into(),
            description: "NAME:START-END in recording seconds, such as dance:12-16.5. Optional :WIDTH and @TAKE follow, as in dance:12-16.5:1280@pickup. Writes and keeps media/NAME.mov".into(),
            args: isolate_target,
        })
        .operator_job(keep())
        .job_target(JobTarget {
            job: "keep-media".into(),
            description: "A file you made under media/, such as media/title.mov. Lists it in made.json so it lands with the edit".into(),
            args: keep_target,
        })
        .operator_job(words())
        .operator_job(privacy())
        .requires("ffmpeg")
        .requires("ffprobe")
        .operator_check(judges(render(), EDIT))
        .operator_check(judges(plan(), EDIT))
        .operator_check(judges(evidence_check(), EDIT))
        .operator_check(judges(
            code_check("rust", 2304),
            &["tests/check.py",
                "src/**",
                "tests/workflow.rs",
                "Cargo.*",
                "web/*.html",
                "web/dist/**",
                "examples/**",
                "workers/privacy.py",
            ],
        ))
        .operator_check(judges(
            code_check("python", 1024),
            &["tests/check.py", "workers/**", "tests/test_*.py"],
        ))
        .operator_check(judges(
            code_check("browser", 2304),
            &["tests/check.py", "web/**", "src/ui.rs", "src/serve.rs", "src/project.rs", "tests/waveform.py", "tests/pages.py", "examples/**"],
        ))
        .operator_check(judges(
            code_check("lane", 2304),
            &["tests/check.py",
                "src/main.rs",
                "src/worker.rs",
                "src/made.rs",
                "src/cli.rs",
                "src/isolate.rs",
                "src/dialogue.rs",
                "src/privacy.rs",
                "workers/matte.py",
                "workers/transcribe.py",
                "workers/privacy.py",
                "tests/lane.py",
                "Cargo.*",
            ],
        ))
        .operator_check(judges(
            RunCheck {
                command: cutlet("replay"),
                ..code_check("recordings", 512)
            },
            &[
                "src/replay.rs",
                "src/project.rs",
                "src/editing.rs",
                "src/media.rs",
                "src/color.rs",
            ],
        ))
        .program("qc", qc)
        .program("unit", edit)
        .main(wf::revision!())
}
fn scene_target(_: &std::path::Path, id: &str) -> Result<Vec<String>, String> {
    if !project::valid_id(id) {
        return Err("Expected a scene ID".into());
    }
    Ok(vec![id.to_owned()])
}

fn page_target(_: &std::path::Path, page: &str) -> Result<Vec<String>, String> {
    if !page.starts_with("pages/") || page.contains("..") || !page.ends_with(".html") {
        return Err("Expected an HTML page under pages/".into());
    }
    Ok(vec![page.to_owned()])
}

fn keep_target(_: &std::path::Path, file: &str) -> Result<Vec<String>, String> {
    if !file.starts_with("media/") || file.contains("..") {
        return Err("Expected a file under media/".into());
    }
    Ok(vec![file.to_owned()])
}

fn isolate_target(_: &std::path::Path, target: &str) -> Result<Vec<String>, String> {
    let parse = || {
        let (range, take) = target
            .split_once('@')
            .map_or((target, None), |(range, take)| (range, Some(take)));
        let mut parts = range.split(':');
        let name = parts.next().filter(|name| project::valid_id(name))?;
        let (start, end) = parts.next()?.split_once('-')?;
        let (start, end) = (start.parse::<f64>().ok()?, end.parse::<f64>().ok()?);
        let width = parts.next().unwrap_or("960").parse::<u32>().ok()?;
        if parts.next().is_some() || !take.is_none_or(project::valid_id) {
            return None;
        }
        let mut args = vec![
            format!("--start={start}"),
            format!("--end={end}"),
            format!("--width={width}"),
            format!("--output=media/{name}.mov"),
        ];
        args.extend(take.map(|take| format!("--take={take}")));
        Some(args)
    };
    parse().ok_or_else(|| "Expected NAME:START-END[:WIDTH][@TAKE], such as dance:12-16.5".into())
}

fn focus() -> Run {
    let mut job = Run::from(&media_check("focus", "focus"));
    job.command.push("--".into());
    job
}

// A session's own shell cannot write to the shared caches, start a browser or
// load a local model. These run outside its sandbox, in its work tree.
fn session_job(name: &str, command: &str, minutes: i64, memory_mib: u64) -> Run {
    Run {
        name: name.into(),
        command: cutlet(command),
        time_limit: SignedDuration::from_mins(minutes),
        memory_max: None,
        memory_needed: Some(memory_mib * 1024 * 1024),
        slots: vec!["cutlet-encoder".into()],
    }
}
fn animate() -> Run {
    session_job("animate", "animate", 15, 768)
}
fn isolate() -> Run {
    session_job("isolate", "isolate", 45, 1536)
}
fn keep() -> Run {
    session_job("keep-media", "keep-media", 5, 128)
}
fn words() -> Run {
    session_job("words", "check-words", 30, 3072)
}
fn privacy() -> Run {
    session_job("privacy", "privacy", 30, 1536)
}

fn cutlet(command: &str) -> Vec<String> {
    let program = std::env::current_exe().expect("Cutlet executable");
    vec![program.to_string_lossy().into_owned(), command.into()]
}

// What a check says nothing about, it must not claim. An unscoped check counts
// as covering every file.
const EDIT: &[&str] = &["edit.json", "made.json", "pages/**"];
fn judges(check: RunCheck, files: &[&str]) -> OperatorCheck {
    OperatorCheck::from(check)
        .covers(files.iter().copied())
        .expect("valid paths")
}

// A first build peaks at 2.2 GB, more than the tests do. The lane's own jobs
// reserve what they need themselves.
fn code_check(name: &str, memory_mib: u64) -> RunCheck {
    RunCheck {
        name: name.into(),
        command: vec!["python3".into(), "tests/check.py".into(), name.into()],
        time_limit: SignedDuration::from_mins(20),
        memory_max: None,
        memory_needed: Some(memory_mib * 1024 * 1024),
        slots: vec![],
        keyed: None,
        red_at_base: None,
        must_run_tests: MustRunTests::OnATarget,
    }
}

fn plan() -> RunCheck {
    media_check("plan", "plan")
}
fn render() -> RunCheck {
    media_check("render", "render")
}

fn evidence_check() -> RunCheck {
    media_check("evidence", "check")
}
fn media_check(name: &str, action: &str) -> RunCheck {
    let encode = matches!(action, "render" | "focus");
    RunCheck {
        name: name.into(),
        command: cutlet(action),
        time_limit: SignedDuration::from_mins(if encode { 45 } else { 3 }),
        memory_max: None,
        memory_needed: encode.then_some(512 * 1024 * 1024),
        slots: if encode {
            vec!["cutlet-encoder".into()]
        } else {
            vec![]
        },
        keyed: None,
        red_at_base: None,
        must_run_tests: MustRunTests::OnATarget,
    }
}

fn edit(cx: &mut Cx<'_>, unit: &Unit) -> Result<Outcome, Stop> {
    let gate = [
        // made.json holds only names and hashes of media the edit created, and the
        // plan check refuses an entry that would replace a recording.
        Check::may_change(["edit.json", "made.json", "pages/**"])?,
        Check::Run(plan()),
        Check::Run(render()),
        Check::Run(evidence_check()),
    ];
    let workspace = cx.workspace()?;
    let brief = format!("{}\n{}", unit.title, unit.body);
    let mut feedback = String::new();
    for _ in 0..3 {
        let ask = Ask {
            prompt: format!(
                "Edit only edit.json and pages/. New media goes under media/ and is listed in made.json by the isolate and keep-media jobs. Your shell is sandboxed, so use run_check for render and start_job for focus, animate, isolate, keep-media, words and privacy. Follow SKILL.md. Review cutlet directions across all recordings, including skipped material, and account for editorial requests. Audit cutlet repeats on the kept dialogue. Resolve retries internally and record exceptions in repeat_decisions. Never send repeat flags to the operator. Address the brief and run render before submitting.\n\n{}{feedback}",
                brief
            ),
            may_run: vec![plan(), render(), evidence_check()],
            time_limit: SignedDuration::from_mins(15),
            memory_max: None,
            memory_needed: None,
            slots: Vec::new(),
            may_start: vec![focus(), animate(), isolate(), keep(), words(), privacy()],
            may_prove: Vec::new(),
            read_first: Vec::new(),
            worker: None,
            continues: None,
            silent_after: None,
            asks_once_for: Vec::new(),
        };
        let candidate = match cx.session_until_settled(&workspace, &ask, 2)? {
            Said::Done { candidate, .. } => candidate,
            Said::Cant { why, .. } => return Ok(Outcome::Cant { why }),
            Said::Needs { question, .. } => return Ok(Outcome::Needs { question }),
            Said::HandsBack { why, .. } | Said::Waits { report: why, .. } => {
                return Ok(Outcome::HandedBack { why });
            }
            Said::Silent => {
                return Ok(Outcome::HandedBack {
                    why: String::from("the session ended without submitting"),
                });
            }
            Said::Lost { how } => return Ok(Outcome::HandedBack { why: how }),
        };
        match cx.check(&workspace, &candidate, &gate)? {
            Verdict::Pass(checked) => {
                let review = ReviewAsk {
                    prompt: format!(
                        "Follow REVIEW.md. Run {:?} evidence and inspect the candidate master and join clips. Brief: {}",
                        std::env::current_exe().expect("Cutlet executable"),
                        brief
                    ),
                    read_first: vec![],
                    time_limit: SignedDuration::from_mins(30),
                    worker: None,
                    asks_what_else: false,
                    another_approach: None,
                };
                match cx.review(&workspace, &candidate, &review)? {
                    Reviewed::Pass { .. } => {}
                    Reviewed::Fix { findings } | Reviewed::AnotherApproach { why: findings } => {
                        feedback = format!("\nReview requested edits: {findings}");
                        continue;
                    }
                    Reviewed::NoVerdict { why } => return Ok(Outcome::HandedBack { why }),
                }
                return Ok(match cx.land(&workspace, checked, &gate)? {
                    Ok(landed) => Outcome::Landed(landed),
                    Err(refusal) => Outcome::HandedBack {
                        why: format!("the landing refused it: {refusal:?}"),
                    },
                });
            }
            Verdict::Fail(findings) => {
                feedback = format!("\n\nThe last try did not pass: {findings}");
            }
            Verdict::NoVerdict { check, why } => {
                return Ok(Outcome::HandedBack {
                    why: format!("{check} gave no verdict: {why}"),
                });
            }
        }
    }
    Ok(Outcome::Cant {
        why: format!("Three attempts exhausted. Last findings {feedback}"),
    })
}

// A queueable, model-free pass over the branch tip.
fn qc(cx: &mut Cx<'_>, _unit: &Unit) -> Result<Outcome, Stop> {
    let workspace = cx.workspace_at_tip()?;
    let measurements = cx.measure(&workspace, &[plan(), render(), evidence_check()])?;
    let mut report = String::new();
    for step in measurements {
        match step.judged {
            wf::Judged::Pass => {
                report.push_str(&format!("{} passed at {}. ", step.check, step.commit))
            }
            wf::Judged::Fail { why, .. } | wf::Judged::NoVerdict { why } => {
                return Ok(Outcome::HandedBack {
                    why: format!(
                        "{}: {} {}",
                        step.check,
                        why,
                        step.output_tail.unwrap_or_default()
                    ),
                });
            }
        }
    }
    Ok(Outcome::finished(report))
}
