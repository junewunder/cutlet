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
        "animate",
        "Render one local HTML layer",
        Arg::new("page").required(true),
        Arg::new("width").long("width"),
        Arg::new("height").long("height"),
        Arg::new("duration").long("duration")
    );
    add!(
        "privacy",
        "Scan rendered masters locally or record explicit user consent",
        Arg::new("allow").long("allow"),
        Arg::new("reason").long("reason"),
        flag("user-approved")
    );
    add!(
        "activity",
        "Index screen changes and waits",
        Arg::new("source").required(true)
    );
    add!(
        "init",
        "Import a recording and propose reversible cuts",
        Arg::new("source").required(true),
        Arg::new("audio-track")
            .long("audio-track")
            .default_value("1")
            .help("Audio stream in file order, starting at 1"),
        words(),
        flag("vertical"),
        flag("replace-demo")
    );
    add!(
        "check-words",
        "Compare finished speech with intended words privately",
        Arg::new("model").long("model").default_value("medium.en"),
        flag("plain")
    );
    add!(
        "transcribe",
        "Generate word timings using optional local Whisper",
        flag("verbatim"),
        Arg::new("model").long("model").default_value("small"),
        Arg::new("source").long("source"),
        Arg::new("output")
            .long("output")
            .default_value("media/words.json"),
        Arg::new("audio-track").long("audio-track")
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
        Arg::new("take").long("take"),
        Arg::new("start").long("start").required(true),
        Arg::new("end").long("end").required(true),
        Arg::new("width").long("width").default_value("960"),
        Arg::new("output").long("output").required(true)
    );
    add!(
        "markers",
        "Find source transients and dark intervals for sync and ending cuts",
        Arg::new("take").long("take")
    );
    add!("storyboard", "List visual directions and source intervals");
    add!("plan", "Validate the timeline and media");
    add!(
        "directions",
        "Review spoken editing requests, including skipped footage",
        Arg::new("id"),
        Arg::new("status").long("status"),
        Arg::new("reason").long("reason")
    );
    add!(
        "script",
        "Export a version for a teleprompter",
        Arg::new("version").required(true)
    );
    add!(
        "take",
        "Append a recording or replace a scene range in a new version",
        Arg::new("name").required(true),
        Arg::new("file").required(true),
        Arg::new("from").long("from").default_value("main"),
        Arg::new("replace")
            .long("replace")
            .value_name("FIRST[..LAST]"),
        Arg::new("audio-track")
            .long("audio-track")
            .default_value("1"),
        words()
    );
    add!(
        "repeats",
        "Audit edited dialogue for retries and fillers",
        Arg::new("id"),
        Arg::new("decision").long("decision"),
        Arg::new("reason").long("reason"),
        flag("strict")
    );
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
        "animate" => {
            return crate::pages::animate(
                Path::new(value(m, "page").unwrap()),
                value(m, "width").map(str::parse).transpose()?,
                value(m, "height").map(str::parse).transpose()?,
                value(m, "duration").map(str::parse).transpose()?,
            );
        }
        "privacy" => {
            return crate::privacy::run_check(
                value(m, "allow"),
                value(m, "reason"),
                m.get_flag("user-approved"),
            );
        }
        "activity" => return crate::screen::index(Path::new(value(m, "source").unwrap())),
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
            let project = rough(
                Path::new(value(m, "source").unwrap()),
                timings,
                size,
                value(m, "audio-track").unwrap().parse()?,
            )?;
            crate::editing::show(&project);
            return save(edit, &project);
        }
        _ => {}
    }
    let mut p = Project::load()?;
    crate::editing::scan(&mut p);
    let recording = || -> Result<(&Path, usize)> {
        if let Some(name) = value(m, "take") {
            let take = p
                .takes
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("unknown take {name}"))?;
            Ok((&take.source, take.audio_track))
        } else {
            Ok((&p.source, p.audio_track))
        }
    };
    match action {
        "repeats" => {
            return crate::repeats::review(
                &p,
                value(m, "id"),
                value(m, "decision"),
                value(m, "reason"),
                m.get_flag("strict"),
            );
        }
        "directions" => {
            return crate::editing::review(
                p,
                value(m, "id"),
                value(m, "status"),
                value(m, "reason"),
            );
        }
        "script" => return crate::editing::script(p, value(m, "version").unwrap()),
        "take" => {
            return crate::editing::add_take(
                p,
                value(m, "name").unwrap(),
                Path::new(value(m, "file").unwrap()),
                value(m, "audio-track").unwrap().parse()?,
                value(m, "words")
                    .map(|f| transcript(Path::new(f)))
                    .transpose()?
                    .unwrap_or_default(),
                value(m, "from").unwrap(),
                value(m, "replace"),
            );
        }
        "isolate" => crate::isolate::isolate(
            recording()?.0,
            value(m, "start").unwrap().parse()?,
            value(m, "end").unwrap().parse()?,
            value(m, "width").unwrap().parse()?,
            Path::new(value(m, "output").unwrap()),
        )?,
        "check-words" => {
            return crate::dialogue::check(&p, value(m, "model").unwrap(), !m.get_flag("plain"));
        }
        "transcribe" => {
            fs::create_dir_all("media")?;
            let output = value(m, "output").unwrap();
            let input = value(m, "source").map(Path::new);
            let track = value(m, "audio-track")
                .map(str::parse)
                .transpose()?
                .unwrap_or(if input.is_some() { 1 } else { p.audio_track });
            ensure!(!Path::new(output).exists(), "{output} already exists");
            let temp = tempfile::tempdir()?;
            let voice = temp.path().join("voice.wav");
            run(ff()
                .arg("-i")
                .arg(input.unwrap_or(&p.source))
                .args([
                    "-map",
                    &audio_map(track)?,
                    "-ac",
                    "1",
                    "-ar",
                    "16000",
                    "-c:a",
                    "pcm_s16le",
                ])
                .arg(&voice))?;
            let worker = tempfile::Builder::new().suffix(".py").tempfile()?;
            fs::write(worker.path(), include_bytes!("../workers/transcribe.py"))?;
            let status = std::process::Command::new("uv")
                .arg("run")
                .arg(worker.path())
                .arg(voice)
                .args(m.get_flag("verbatim").then_some("--verbatim"))
                .args(["--output", output])
                .args(["--model", value(m, "model").unwrap()])
                .status()?;
            ensure!(status.success(), "transcription failed");
            println!("Saved {output}");
            crate::editing::show_notes(&crate::editing::detect(
                "transcript",
                &transcript(Path::new(output))?,
            ));
        }
        "markers" => {
            let (source, track) = recording()?;
            let markers = crate::qc::markers(source, track)?;
            fs::create_dir_all("out")?;
            save("out/markers.json", &markers)?;
            println!("{}", serde_json::to_string_pretty(&markers)?);
        }
        "rough" => {
            let timings = value(m, "words")
                .map(|path| transcript(Path::new(path)))
                .transpose()?
                .unwrap_or(p.words);
            ensure!(
                p.takes.is_empty() || !m.get_flag("apply"),
                "rough --apply would remove other takes, use take instead"
            );
            let mut edit = rough(&p.source, timings, p.size, p.audio_track)?;
            edit.directions.extend(p.directions);
            if let Some(decisions) = p.extra.remove("repeat_decisions") {
                edit.extra.insert("repeat_decisions".into(), decisions);
            }
            edit.notes
                .extend(p.notes.into_iter().filter(|n| n["repeat_id"].is_string()));
            crate::editing::show(&edit);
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
            crate::editing::show(&p);
            for (version, ids) in &p.versions {
                println!("{version}");
                for id in ids {
                    let s = &p.scenes[id];
                    println!(
                        "{id} {:.3}–{:.3} {} {} [{}]",
                        s.start,
                        s.end,
                        if s.keep { "keep" } else { "skip" },
                        s.intent,
                        s.take.as_deref().unwrap_or("original")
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
            crate::editing::show(&p);
            render::build(&p, None)?;
        }
        _ => unreachable!(),
    }
    Ok(())
}
