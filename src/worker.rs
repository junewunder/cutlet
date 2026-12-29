use lane::{LatestCall, ProviderLink, RateLimits, SessionEntry, WorkerSignIn};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use wf::{Codex, Effort, PermissionMode, Plan, SessionEnv, Transcript, Worker, WorkerChoice};

/// Codex with the one app that can watch and listen to a cut. wfactory starts its
/// sessions with every app off, and an edit cannot be judged without picture and sound.
pub struct Watching(pub Codex);

const VIDEO_ONLY: [&str; 3] = [
    "apps._default.enabled=false",
    "apps.connector_openai_video_tool.enabled=true",
    r#"apps.connector_openai_video_tool.default_tools_approval_mode="approve""#,
];

fn with_video(mut args: Vec<String>) -> Result<Vec<String>, String> {
    let apps = args
        .windows(2)
        .position(|pair| pair == ["--disable", "apps"])
        .ok_or("wfactory no longer starts Codex with apps off, so src/worker.rs needs another look")?;
    args[apps] = "--enable".into();
    let only = VIDEO_ONLY.iter().flat_map(|set| ["-c".to_string(), set.to_string()]);
    args.splice(apps + 2..apps + 2, only);
    Ok(args)
}

impl Worker for Watching {
    fn command(&self, prompt: &str, env: &SessionEnv) -> Result<Vec<String>, String> {
        with_video(self.0.command(prompt, env)?)
    }
    fn command_with_env(
        &self,
        prompt: &str,
        env: &SessionEnv,
        passed: &BTreeMap<String, String>,
    ) -> Result<Vec<String>, String> {
        with_video(self.0.command_with_env(prompt, env, passed)?)
    }

    // Everything else is Codex's own answer. A method left out here would silently
    // fall back to the trait's default.
    fn accepts_legacy_step(&self, command: Option<&[String]>, finished: bool) -> bool {
        self.0.accepts_legacy_step(command, finished)
    }
    fn assigns_native_id(&self) -> bool {
        self.0.assigns_native_id()
    }
    fn validate(&self, env: &SessionEnv) -> Result<(), String> {
        self.0.validate(env)
    }
    fn plan(&self) -> Option<Plan> {
        self.0.plan()
    }
    fn program(&self) -> Option<&str> {
        self.0.program()
    }
    fn sign_in(&self, dir: &Path, env: &BTreeMap<String, String>) -> Option<WorkerSignIn> {
        self.0.sign_in(dir, env)
    }
    fn why_its_program_is_unfit(&self, dir: &Path, env: &BTreeMap<String, String>) -> Option<String> {
        self.0.why_its_program_is_unfit(dir, env)
    }
    fn provider(&self) -> &str {
        self.0.provider()
    }
    fn asked_model<'a>(&'a self, choice: &'a WorkerChoice) -> Option<&'a str> {
        self.0.asked_model(choice)
    }
    fn pinned_model(&self) -> Option<&str> {
        self.0.pinned_model()
    }
    fn asked_effort(&self, choice: &WorkerChoice) -> Option<Effort> {
        self.0.asked_effort(choice)
    }
    fn asked_permission_mode(&self, choice: &WorkerChoice) -> Option<PermissionMode> {
        self.0.asked_permission_mode(choice)
    }
    fn leaves_permission_mode_to_wf(&self) -> bool {
        self.0.leaves_permission_mode_to_wf()
    }
    fn sets_without_showing(&self) -> Vec<&'static str> {
        let mut set = self.0.sets_without_showing();
        set.push("the Video Understanding app");
        set
    }
    fn read(&self, output: &Path) -> Transcript {
        self.0.read(output)
    }
    fn entries_on(&self, line: &str) -> Result<Vec<SessionEntry>, String> {
        self.0.entries_on(line)
    }
    fn hear(&self, line: &str, open: &mut BTreeSet<String>) {
        self.0.hear(line, open)
    }
    fn latest_call(&self, output: &Path) -> Option<LatestCall> {
        self.0.latest_call(output)
    }
    fn provider_link(&self, line: &str) -> Option<ProviderLink> {
        self.0.provider_link(line)
    }
    fn rate_limits(&self, line: &str) -> RateLimits {
        self.0.rate_limits(line)
    }
    fn follows_tool_calls(&self) -> bool {
        self.0.follows_tool_calls()
    }
    fn speaks_mcp(&self) -> bool {
        self.0.speaks_mcp()
    }
    fn can_continue(&self, id: &str, workspace: &Path) -> Result<(), String> {
        self.0.can_continue(id, workspace)
    }
}
