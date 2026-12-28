mod browser;
mod cli;
mod clips;
mod color;
mod demo;
mod dialogue;
mod editing;
mod encode;
mod isolate;
mod media;
mod pages;
mod privacy;
mod project;
mod qc;
mod render;
mod repeats;
mod screen;
mod slices;
mod ui;
use std::process::ExitCode;
use wf::{
    Ask, Check, Codex, Cx, Factory, JobTarget, MustRunTests, Outcome, ReviewAsk, Reviewed, Run,
    RunCheck, Said, SignedDuration, Stop, Unit, Verdict,
};

fn main() -> ExitCode {
    if cli::video_help() {
        return ExitCode::SUCCESS;
    }
    let model = std::env::var("CUTLET_MODEL").unwrap_or_else(|_| "gpt-6.3-astra".into());
    cli::register(Factory::new("cutlet"))
        .built_from("Cargo.toml", env!("CARGO_BIN_NAME"))
        .env("CUTLET_MODEL", &model)
        .worker(Codex::new(&model))
        .remote("edits", "main")
        .requires("fc-match")
        .operator_job(focus())
        .job_target(JobTarget {
            job: "focus".into(),
            description: "A scene ID from edit.json, with its adjacent cuts".into(),
            args: scene_target,
        })
        .requires("ffmpeg")
        .requires("ffprobe")
        .operator_check(render())
        .operator_check(plan())
        .operator_check(evidence_check())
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

fn focus() -> Run {
    let mut job = Run::from(&media_check("focus", "focus"));
    job.command.push("--".into());
    job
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
        command: vec![
            std::env::current_exe()
                .expect("Cutlet executable")
                .to_string_lossy()
                .into_owned(),
            action.into(),
        ],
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
        Check::may_change(["edit.json", "pages/**"])?,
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
                "Edit only edit.json and pages/. Follow SKILL.md. Review cutlet directions across all recordings, including skipped material, and account for editorial requests. Audit cutlet repeats on the kept dialogue. Resolve retries internally and record exceptions in repeat_decisions. Never send repeat flags to the operator. Address the brief and run render before submitting.\n\n{}{feedback}",
                brief
            ),
            may_run: vec![plan(), render(), evidence_check()],
            time_limit: SignedDuration::from_mins(15),
            memory_max: None,
            memory_needed: None,
            slots: Vec::new(),
            may_start: vec![focus()],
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
