use crate::{demo, media::*, project::*, render, ui};
use anyhow::{Result, ensure};
use clap::{Arg, ArgAction, ArgMatches, Command};
use std::{fs, path::Path, process::ExitCode};
use wf::{Factory, Handler};

fn flag(id: &'static str) -> Arg {
    Arg::new(id).long(id).action(ArgAction::SetTrue)
}
fn value<'a>(m: &'a ArgMatches, key: &str) -> Option<&'a str> {
    m.get_one::<String>(key).map(String::as_str)
}
fn words() -> Arg {
    Arg::new("words").long("words").value_name("TRANSCRIPT")
}
pub fn register(mut factory: Factory) -> Factory {
    // Store-free handlers also work inside a running lane's check process.
    macro_rules! add {
        ($name:literal, $about:literal $(, $arg:expr)*) => {
            factory = factory.command_with_subcommands(
                Command::new($name).about($about)$(.arg($arg))*,
                1,
                Handler::WithoutStore(|m, _| {
                    execute($name, m)?;
                    Ok(ExitCode::SUCCESS)
                }),
                [],
            );
        }
    }
    add!(
        "init",
        "Import a recording and propose reversible cuts",
        Arg::new("source").required(true),
        words(),
        flag("vertical"),
        flag("replace-demo")
    );
    add!(
        "transcribe",
        "Generate word timings using optional local Whisper",
        Arg::new("model").long("model").default_value("small")
    );
    add!(
        "rough",
        "Propose new cuts in out/rough.json, or replace the current edit with --apply",
        words(),
        flag("apply")
    );
    add!(
        "isolate",
        "Extract a person on transparent video with optional RVM",
        Arg::new("start").long("start").required(true),
        Arg::new("end").long("end").required(true),
        Arg::new("width").long("width").default_value("960"),
        Arg::new("output").long("output").required(true)
    );
    add!(
        "markers",
        "Find source transients and dark intervals for sync and ending cuts"
    );
    add!("storyboard", "List visual directions and source intervals");
    add!("plan", "Validate the timeline and media");
    add!("demo", "Generate the narrated example footage");
    add!("player", "Build the waveform editor");
    add!(
        "notes",
        "Apply timestamped screening notes",
        Arg::new("file").required(true)
    );
    add!(
        "focus",
        "Render a scene and the adjacent joins",
        Arg::new("scene").required(true)
    );
    add!("render", "Render all versions and measure the masters");
    add!("check", "Validate and verify the rendered cuts");
    add!("review", "Prepare a screening with playable joins");
    add!("evidence", "Read the verified candidate report");
    add!(
        "release",
        "Snapshot an approved set of masters",
        Arg::new("approval")
    );
    factory
}

fn execute(action: &str, m: &ArgMatches) -> Result<()> {
    match action {
        "demo" => return demo::generate(),
        "evidence" | "check" => {
            let report = render::evidence()?;
            if action == "evidence" {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("Verified edited sources, masters and join clips");
            }
            return Ok(());
        }
        "notes" => return ui::notes(Path::new(value(m, "file").unwrap())),
        "init" => {
            let edit = Path::new("edit.json");
            ensure!(
                !edit.exists()
                    || (m.get_flag("replace-demo")
                        && fs::read(edit)? == include_bytes!("../examples/demo.json")),
                "edit.json exists. Use --replace-demo only for the unchanged example"
            );
            let size = if m.get_flag("vertical") {
                [1080, 1920]
            } else {
                [1920, 1080]
            };
            let timings = value(m, "words")
                .map(|path| transcript(Path::new(path)))
                .transpose()?
                .unwrap_or_default();
            let project = rough(Path::new(value(m, "source").unwrap()), timings, size)?;
            return save(edit, &project);
        }
        _ => {}
    }
    let p = Project::load()?;
    match action {
        "isolate" => crate::isolate::isolate(
            &p.source,
            value(m, "start").unwrap().parse()?,
            value(m, "end").unwrap().parse()?,
            value(m, "width").unwrap().parse()?,
            Path::new(value(m, "output").unwrap()),
        )?,
        "transcribe" => {
            fs::create_dir_all("media")?;
            ensure!(
                !Path::new("media/words.json").exists(),
                "media/words.json exists. Move the previous transcript first"
            );
            let worker = tempfile::Builder::new().suffix(".py").tempfile()?;
            fs::write(worker.path(), include_bytes!("../workers/transcribe.py"))?;
            let status = std::process::Command::new("uv")
                .arg("run")
                .arg(worker.path())
                .arg(p.source)
                .args(["--model", value(m, "model").unwrap()])
                .status()?;
            ensure!(status.success(), "transcription failed");
            println!(
                "Saved media/words.json. Run cutlet rough --words media/words.json --apply to recut."
            );
        }
        "markers" => {
            let markers = crate::qc::markers(&p.source)?;
            fs::create_dir_all("out")?;
            save("out/markers.json", &markers)?;
            println!("{}", serde_json::to_string_pretty(&markers)?);
        }
        "rough" => {
            let timings = value(m, "words")
                .map(|path| transcript(Path::new(path)))
                .transpose()?
                .unwrap_or(p.words);
            let edit = rough(&p.source, timings, p.size)?;
            fs::create_dir_all("out")?;
            save("out/rough.json", &edit)?;
            if m.get_flag("apply") {
                fs::copy("edit.json", "out/before-rough.json")?;
                save("edit.json", &edit)?
            }
        }
        "plan" => {
            p.validate()?;
            println!(
                "Validated {} scenes and {} versions",
                p.scenes.len(),
                p.versions.len()
            );
        }
        "storyboard" => {
            p.validate()?;
            for (version, ids) in &p.versions {
                println!("{version}");
                for id in ids {
                    let s = &p.scenes[id];
                    println!(
                        "{id} {:.3}–{:.3} {} {}",
                        s.start,
                        s.end,
                        if s.keep { "keep" } else { "skip" },
                        s.intent
                    )
                }
            }
        }
        "player" => ui::player(&p)?,
        "focus" => {
            render::build(&p, value(m, "scene"))?;
        }
        "release" => render::release(&p, value(m, "approval"))?,
        "render" | "review" => {
            render::build(&p, None)?;
        }
        _ => unreachable!(),
    }
    Ok(())
}
