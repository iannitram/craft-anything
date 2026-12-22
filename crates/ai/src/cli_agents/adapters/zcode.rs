//! ZCode, Z.ai's coding agent (`zcode.cjs -p <message> --mode <mode>`).
//!
//! ZCode ships as an Electron desktop app with no command on PATH. Its headless runtime is a
//! script inside the app, `resources/glm/zcode.cjs`, which runs under plain Node or under the
//! app's own executable with `ELECTRON_RUN_AS_NODE=1`, so no separate Node install is needed
//! (checked against ZCode 0.17.1 on Windows, #1781). `-p/--prompt <text>` runs one prompt without
//! opening its terminal interface and exits; `--mode build|edit|plan|yolo|guarded` picks what it may
//! do by itself.
//!
//! What isn't there yet, and so isn't used:
//! - The message only goes in argv (`-p <text>`): there is no stdin or file form we know of, so a
//!   message longer than the command line can hold is refused before anything starts
//!   ([`check_argv`](AgentAdapter::check_argv)), rather than failing with os error 206 (#402).
//! - `--json` exists, but no sample of its events has been read, so its output is taken as text.
//! - `--resume <sessionId>` exists, but the text output names no session, so nothing is resumed.
//! - There is no `--model` flag: the model is the one picked once in ZCode's terminal interface.
//!   A machine that has only used the desktop app fails with "Select a model before sending a
//!   message", which is turned into the fix ([`parse_stderr`](AgentAdapter::parse_stderr)).
//! - Our tool server isn't handed over: ZCode reads servers from `~/.zcode/cli/config.json`
//!   (where Setup can register ours), but nothing names this run's project there and no run has
//!   confirmed a headless turn reads it.
//! - Nothing in `-p` asks us before an edit or a command; the mode decides alone. So a Clean room
//!   run is refused before anything starts ([`validate_access`](AgentAdapter::validate_access)):
//!   nothing could keep ZCode out of the original's files.
//! - `ELECTRON_RUN_AS_NODE=1` is set on ZCode's own process, and ZCode passes its environment on,
//!   so every shell and program it starts in a run sees it too. An Electron app started from there
//!   runs as Node rather than opening a window.
//!
//! What is run: only the app's own executable is run as Node, and only `ZCode.exe` on Windows, the
//! one layout seen on a real install (`%LOCALAPPDATA%\Programs\ZCode\ZCode.exe` with
//! `resources\glm\zcode.cjs` beneath it). A chosen script runs under that executable only when it
//! is exactly that `resources\glm\zcode.cjs` of an app folder holding `ZCode.exe`; any other
//! script runs under Node, and no other executable near a script is ever run. No layout is known on
//! macOS or Linux, so there the desktop app is refused rather than guessed at.
//!
//! Questions about a build aren't sent to it ([`answers_questions`](AgentAdapter::answers_questions)
//! stays false): `--mode plan` has not been seen to keep it to reading.

use super::*;

/// The headless runtime inside the desktop app's folder.
const RUNTIME: [&str; 3] = ["resources", "glm", "zcode.cjs"];

/// Makes Electron's executable run a script as Node does, with no window.
pub const AS_NODE: (&str, &str) = ("ELECTRON_RUN_AS_NODE", "1");

/// The desktop app's own executable, the only program run as Node: known on Windows only (#1781).
#[cfg(windows)]
const APP_EXE: Option<&str> = Some("ZCode.exe");
#[cfg(not(windows))]
const APP_EXE: Option<&str> = None;

/// How much of ZCode's stderr a run keeps (the start, and the last 16 KiB after it): a failed
/// start can print a stack of 150 KB or more, and the end is what says why.
const STDERR_CAP: usize = 64 * 1024;

/// The longest command line we hand ZCode, in the units the system counts: Windows holds 32,767
/// UTF-16 units for the whole line (some go to quoting); Linux holds 131,072 bytes in one argument.
#[cfg(windows)]
const COMMAND_LINE_LIMIT: usize = 32_000;
#[cfg(not(windows))]
const COMMAND_LINE_LIMIT: usize = 131_000;

/// ZCode run as a coding agent: one prompt in, its answer as text out.
pub struct ZCode {
    /// The file name of the desktop app's executable on this system, if one is known.
    app_exe: Option<&'static str>,
}

impl ZCode {
    pub const fn new() -> Self {
        ZCode { app_exe: APP_EXE }
    }
}

impl Default for ZCode {
    fn default() -> Self {
        Self::new()
    }
}

/// How to start ZCode for a chosen program: what to run, the script it runs first (if any), and
/// whether that program is Electron's executable to be run as Node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub script: Option<std::path::PathBuf>,
    pub as_node: bool,
}

/// Whether `path` names a file the system finds by itself (absolute, with no `.` or `..`): a
/// relative one would be read from the folder the run starts in, which is the project.
fn plain_absolute(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|c| matches!(c, std::path::Component::CurDir | std::path::Component::ParentDir))
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// The app executable `exe` whose runtime `script` is: only when `script` is exactly
/// `<root>/resources/glm/zcode.cjs` and `<root>/<exe>` is a file. Nothing else near it is looked at.
fn app_for_runtime(script: &Path, exe: &str) -> Option<std::path::PathBuf> {
    if !plain_absolute(script) || !named(script, RUNTIME[2]) {
        return None;
    }
    let glm = script.parent().filter(|d| named(d, RUNTIME[1]))?;
    let resources = glm.parent().filter(|d| named(d, RUNTIME[0]))?;
    let app = resources.parent()?.join(exe);
    app.is_file().then_some(app)
}

/// The runtime script of `program` when it is the app executable `exe` itself.
fn runtime_of_app(program: &Path, exe: &str) -> Option<std::path::PathBuf> {
    if !plain_absolute(program) || !named(program, exe) {
        return None;
    }
    let root = program.parent()?;
    Some(RUNTIME.iter().fold(root.to_path_buf(), |p, part| p.join(part)))
}

/// How the chosen `program` starts ZCode's headless runtime, where `app_exe` is the desktop app's
/// executable on this system, if known. The app is always run as Node with its runtime script
/// first, even when that script is missing (an older ZCode): Node then fails to find it and nothing
/// opens a window, and the app never reads our `-p` as its own.
fn launch_with(program: &str, app_exe: Option<&str>) -> Launch {
    let path = Path::new(program);
    let script_named = path.extension().is_some_and(|e| ["cjs", "js", "mjs"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    if script_named {
        return match app_exe.and_then(|exe| app_for_runtime(path, exe)) {
            Some(app) => Launch { program: app.display().to_string(), script: Some(path.to_path_buf()), as_node: true },
            None => Launch { program: "node".into(), script: Some(path.to_path_buf()), as_node: false },
        };
    }
    match app_exe.and_then(|exe| runtime_of_app(path, exe)) {
        Some(script) => Launch { program: program.to_string(), script: Some(script), as_node: true },
        None => Launch { program: program.to_string(), script: None, as_node: false },
    }
}

/// Why `program` can't be run, when it is the desktop app in a form we don't run: its executable
/// named without its folder (the runtime would be looked for in the project), or, where no app
/// layout is known, an app bundle or a program with ZCode's runtime beside it.
fn refused_program(program: &str, app_exe: Option<&str>) -> Option<ToolError> {
    let path = Path::new(program);
    let bare_app = app_exe.is_some_and(|exe| named(path, exe)) && !plain_absolute(path);
    let unknown_app = app_exe.is_none()
        && (path.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.to_ascii_lowercase().ends_with(".app")))
            || path.parent().is_some_and(|d| RUNTIME.iter().fold(d.to_path_buf(), |p, part| p.join(part)).is_file()));
    if bare_app {
        return Some(
            ToolError::new(ErrorCode::BadSettings, format!("ZCode's program is set to \"{program}\" without its folder.")).with_remediation(
                "Choose the full path of ZCode.exe in Settings → AI (it is usually in %LOCALAPPDATA%\\Programs\\ZCode), or run Detect again.",
            ),
        );
    }
    if unknown_app {
        return Some(
            ToolError::new(ErrorCode::BadSettings, format!("{program} looks like ZCode's desktop app, which is only run headless on Windows here."))
                .with_remediation("Choose ZCode's resources/glm/zcode.cjs as the program in Settings → AI to run it under Node, or use another coding agent."),
        );
    }
    None
}

/// The length of the command line that starts `launch` with `args`, as the system counts it, with
/// room for a space and quotes around each part.
fn command_line_len(launch: &Launch, args: &[String]) -> usize {
    #[cfg(windows)]
    let len = |s: &str| s.encode_utf16().count();
    #[cfg(not(windows))]
    let len = |s: &str| s.len();
    let script = launch.script.as_ref().map(|s| s.display().to_string());
    std::iter::once(launch.program.as_str()).chain(script.as_deref()).chain(args.iter().map(String::as_str)).map(|part| len(part) + 3).sum()
}

/// Refuse a command line over `limit`, saying why and what to do instead.
fn fits(launch: &Launch, args: &[String], limit: usize) -> Result<(), ToolError> {
    let needed = command_line_len(launch, args);
    if needed <= limit {
        return Ok(());
    }
    Err(ToolError::new(
        ErrorCode::OverLimit,
        format!(
            "This message is too long for ZCode: ZCode takes its message on the command line, which holds about {limit} characters here, and this one needs {needed}."
        ),
    )
    .with_remediation(
        "Ask in fewer words, or use a coding agent that reads its message on stdin (Claude Code or Codex). A build's brief is usually longer than ZCode can take this way.",
    ))
}

/// What ZCode says when no model has been picked on this computer yet.
const NO_MODEL: &str = "select a model before sending a message";

impl AgentAdapter for ZCode {
    fn ids(&self) -> &'static [&'static str] {
        &["zcode"]
    }

    /// Nothing in a `-p` run asks before ZCode reads a file, edits one or runs a command, and
    /// `--mode build` does all three, so a Clean room run can't keep it out of the original.
    fn validate_access(&self, access: Access) -> Result<(), ToolError> {
        match access {
            Access::CleanRoomAnalyse | Access::CleanRoomBuild | Access::CleanRoomQuestion => {
                Err(ToolError::invalid("ZCode reads, edits and runs commands without asking, so a Clean room run can't hold it back.")
                    .with_remediation("Use a deep build for ZCode. Its reads and commands aren't checked, so it can't be kept out of the original's files."))
            }
            Access::Build | Access::Analyse | Access::Question => Ok(()),
        }
    }

    fn check_native_options(&self, options: &BackendOptions, _cwd: Option<&Path>) -> Result<(), ToolError> {
        match options.command.as_deref().and_then(|program| refused_program(program, self.app_exe)) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn args(&self, cx: &ArgsCx) -> Vec<String> {
        let mut v = cx.options.args.clone();
        // A mode the person chose in the backend's arguments is theirs; otherwise a builder builds
        // and anything else only plans.
        if !v.iter().any(|a| a == "--mode" || a.starts_with("--mode=")) {
            v.extend(["--mode".into(), if cx.builder { "build" } else { "plan" }.into()]);
        }
        v.extend(["-p".into(), format!("{}{}", cx.preamble, cx.prompt)]);
        v
    }

    fn streams_json(&self) -> bool {
        false
    }

    /// `zcode.cjs --help` lists `-p, --prompt <text>` (ZCode 0.17.1).
    fn required_flags(&self) -> (&'static [&'static str], &'static [&'static str]) {
        (&["--help"], &["--prompt"])
    }

    /// The plain adapter would start the desktop app with the message as its argument.
    fn plain_fallback(&self) -> bool {
        false
    }

    fn missing_flags_error(&self) -> Option<(&'static str, &'static str)> {
        Some((
            "This ZCode has no headless mode: its help doesn't list --prompt.",
            "Update ZCode (0.17.1 has it), or choose its resources/glm/zcode.cjs as the program in Settings → AI.",
        ))
    }

    /// Its connection test reads the help, which ZCode is known to answer; `--version` isn't.
    fn version_args(&self) -> &'static [&'static str] {
        &["--help"]
    }

    /// The desktop app runs as Node with its runtime script first; a script chosen by itself runs
    /// under the app beside it, else under Node.
    fn process(&self, program: &str) -> Process {
        let l = launch_with(program, self.app_exe);
        let mut p = Process::new(&l.program).stderr_cap(STDERR_CAP);
        if l.as_node {
            p = p.env(AS_NODE.0, AS_NODE.1);
        }
        match l.script {
            Some(script) => p.arg(script),
            None => p,
        }
    }

    fn check_argv(&self, program: &str, args: &[String]) -> Result<(), ToolError> {
        fits(&launch_with(program, self.app_exe), args, COMMAND_LINE_LIMIT)
    }

    /// Its runtime lives inside the desktop app on this computer; a run over SSH would start that
    /// app's executable without it.
    fn check_remote_options(&self, _options: &BackendOptions, host: &str, _stop: &Stop) -> Result<(), ToolError> {
        Err(ToolError::new(ErrorCode::BadSettings, format!("ZCode can't be run on {host} over SSH here.")).with_remediation(
            "Remove the SSH host from this AI in Settings → AI and run ZCode on this computer, or use another coding agent on that computer.",
        ))
    }

    fn parse_stderr(&self, _p: &mut StreamParser, line: &str) -> Vec<AgentEvent> {
        if !line.to_ascii_lowercase().contains(NO_MODEL) {
            return Vec::new();
        }
        vec![AgentEvent::Error {
            message: "ZCode hasn't been given a model on this computer yet.".into(),
            remediation: Some(
                "Start ZCode's terminal interface once (its resources/glm/zcode.cjs, without -p) and pick a model, then try again. ZCode has no --model flag for runs like this one yet."
                    .into(),
            ),
            log: None,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The app executable of the Windows layout, used by the launch tests on every system.
    const EXE: Option<&str> = Some("ZCode.exe");

    fn mcp() -> McpCommand {
        McpCommand { command: "craft-anything-cli".into(), args: vec!["mcp".into()], notes: None }
    }

    fn args_of(options: &BackendOptions, access: Access, prompt: &str) -> Vec<String> {
        build_args(&ZCode::new(), options, prompt, "PRE ", &mcp(), None, access)
    }

    fn launch_of(program: &Path) -> Launch {
        launch_with(&program.display().to_string(), EXE)
    }

    /// A desktop app layout in a temp folder: the executable, and its runtime unless `runtime` is false.
    fn app(dir: &Path, exe: &str, runtime: bool) -> (PathBuf, PathBuf) {
        let exe = dir.join(exe);
        std::fs::write(&exe, b"").unwrap();
        let script = dir.join("resources").join("glm").join("zcode.cjs");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        if runtime {
            std::fs::write(&script, b"").unwrap();
        }
        (exe, script)
    }

    #[test]
    fn registered_and_never_run_plain() {
        let adapter = AgentAdapters::built_in().for_agent("zcode");
        assert_eq!(adapter.ids(), ["zcode"], "registered, not the plain adapter");
        assert_eq!(adapter.required_flags(), (&["--help"][..], &["--prompt"][..]));
        assert!(!adapter.plain_fallback() && !adapter.streams_json() && !adapter.resumes() && !adapter.answers_questions());
        assert!(!adapter.prompt_on_stdin() && !adapter.reads_message_file(), "only -p <text> is known");
        assert!(adapter.missing_flags_error().is_some());
        assert_eq!(program_for("zcode"), "zcode");
        assert_eq!(display_for("zcode"), "ZCode");
    }

    /// `--mode build` edits and runs commands with no approvals or read limits, so no Clean room
    /// mode is accepted; the deep ones are.
    #[test]
    fn a_clean_room_run_is_refused_and_deep_runs_are_not() {
        for access in [Access::CleanRoomAnalyse, Access::CleanRoomBuild, Access::CleanRoomQuestion] {
            let err = ZCode::new().validate_access(access).expect_err("a clean room can't hold ZCode back");
            assert!(err.message.contains("Clean room"), "{}", err.message);
            assert!(err.remediation.unwrap_or_default().contains("deep build"));
        }
        for access in [Access::Build, Access::Analyse, Access::Question] {
            assert!(ZCode::new().validate_access(access).is_ok(), "{access:?}");
        }
    }

    #[test]
    fn a_builder_builds_and_anything_else_plans() {
        let o = BackendOptions::default();
        assert_eq!(args_of(&o, Access::Build, "make a game"), ["--mode", "build", "-p", "PRE make a game"]);
        assert_eq!(args_of(&o, Access::Analyse, "what is it?"), ["--mode", "plan", "-p", "PRE what is it?"]);
        // A leading dash isn't read as a flag.
        assert_eq!(args_of(&o, Access::Analyse, "-x"), ["--mode", "plan", "-p", "PRE  -x"]);
    }

    #[test]
    fn a_mode_in_the_backends_arguments_is_kept() {
        for chosen in [vec!["--mode".to_string(), "guarded".to_string()], vec!["--mode=guarded".to_string()]] {
            let o = BackendOptions { args: chosen.clone(), ..Default::default() };
            let a = args_of(&o, Access::Build, "go");
            assert_eq!(a[..chosen.len()], chosen[..], "{a:?}");
            assert_eq!(a.iter().filter(|x| x.starts_with("--mode")).count(), 1, "{a:?}");
            assert_eq!(a[a.len() - 2..], ["-p", "PRE go"], "{a:?}");
        }
    }

    /// The real layout teenel confirmed on Windows: `ZCode.exe` with `resources\glm\zcode.cjs`
    /// beneath it. Choosing either file runs the runtime under the app as Node.
    #[test]
    fn the_real_layout_runs_its_runtime_under_the_app_as_node() {
        let d = tempfile::tempdir().unwrap();
        let (exe, script) = app(d.path(), "ZCode.exe", true);
        let want = Launch { program: exe.display().to_string(), script: Some(script.clone()), as_node: true };
        assert_eq!(launch_of(&exe), want);
        assert_eq!(launch_of(&script), want);
        // Windows compares names without case.
        let upper = d.path().join("Resources").join("GLM").join("ZCODE.CJS");
        assert_eq!(app_for_runtime(&upper, "ZCode.exe"), Some(exe), "the same names, other case");
    }

    /// An app without its runtime still runs as Node with the missing script first: Node fails to
    /// find it rather than the window opening, or Node reading `-p` as code to print.
    #[test]
    fn an_app_without_its_runtime_still_runs_as_node() {
        let d = tempfile::tempdir().unwrap();
        let (exe, script) = app(d.path(), "ZCode.exe", false);
        let l = launch_of(&exe);
        assert!(l.as_node && l.script.as_deref() == Some(script.as_path()) && !script.exists(), "{l:?}");
    }

    /// A script anywhere else never runs under an executable found near it: an executable planted
    /// three folders up (named as the app, or as the old lookup's other names) is not run.
    #[test]
    fn a_planted_executable_near_another_script_is_not_run() {
        let d = tempfile::tempdir().unwrap();
        for planted in ["ZCode.exe", "ZCode", "zcode"] {
            std::fs::write(d.path().join(planted), b"").unwrap();
        }
        // The old lookup climbed three folders from any .cjs/.js/.mjs and ran what it found there.
        for script in [["project", "src", "build.cjs"], ["a", "b", "index.js"], ["a", "b", "zcode.mjs"]] {
            let script = script.iter().fold(d.path().to_path_buf(), |p, part| p.join(part));
            std::fs::create_dir_all(script.parent().unwrap()).unwrap();
            std::fs::write(&script, b"").unwrap();
            assert_eq!(launch_of(&script), Launch { program: "node".into(), script: Some(script.clone()), as_node: false });
        }
    }

    /// The runtime's own name in the wrong place is not the app's runtime.
    #[test]
    fn a_runtime_at_the_wrong_path_is_not_run_under_the_app() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("ZCode.exe"), b"").unwrap();
        for wrong in [["resources", "other", "zcode.cjs"], ["other", "glm", "zcode.cjs"], ["resources", "glm", "zcode.js"]] {
            let script = wrong.iter().fold(d.path().to_path_buf(), |p, part| p.join(part));
            std::fs::create_dir_all(script.parent().unwrap()).unwrap();
            std::fs::write(&script, b"").unwrap();
            assert!(!launch_of(&script).as_node, "{script:?}");
        }
        // Deeper or shallower than the app root.
        let deep = d.path().join("x").join("resources").join("glm").join("zcode.cjs");
        std::fs::create_dir_all(deep.parent().unwrap()).unwrap();
        std::fs::write(&deep, b"").unwrap();
        assert!(!launch_of(&deep).as_node, "ZCode.exe is two folders above resources, not beside it");
        // A relative path, or one through `..`, is never resolved to an app.
        assert!(!launch_with("resources/glm/zcode.cjs", EXE).as_node);
        let dotted = d.path().join("x").join("..").join("resources").join("glm").join("zcode.cjs");
        assert!(!launch_of(&dotted).as_node);
    }

    /// Only the app's own executable runs as Node; elsewhere, where no layout is known, nothing does.
    #[test]
    fn only_the_apps_own_executable_runs_as_node() {
        let d = tempfile::tempdir().unwrap();
        let (_, script) = app(d.path(), "ZCode.exe", true);
        for other in ["zcode", "ZCode", "zcode.cmd", "other.exe"] {
            let p = d.path().join(other);
            std::fs::write(&p, b"").unwrap();
            assert_eq!(launch_of(&p), Launch { program: p.display().to_string(), script: None, as_node: false }, "{other}");
        }
        assert_eq!(launch_with("zcode", APP_EXE), Launch { program: "zcode".into(), script: None, as_node: false });
        assert!(!launch_with(&d.path().join("ZCode.exe").display().to_string(), None).as_node, "no app is known");
        assert!(!launch_with(&script.display().to_string(), None).as_node);
    }

    /// The app named without its folder would look for its runtime in the project; an app where
    /// no layout is known is refused rather than started with a window and our `-p`.
    #[test]
    fn an_app_we_dont_run_is_refused_before_it_starts() {
        let e = refused_program("ZCode.exe", EXE).expect("bare executable");
        assert!(e.remediation.as_deref().is_some_and(|r| r.contains("full path")), "{e:?}");
        assert!(refused_program("resources/../ZCode.exe", EXE).is_some());
        let d = tempfile::tempdir().unwrap();
        let (exe, script) = app(d.path(), "ZCode.exe", true);
        assert!(refused_program(&exe.display().to_string(), EXE).is_none());
        assert!(refused_program(&script.display().to_string(), EXE).is_none());
        assert!(refused_program("zcode", EXE).is_none(), "a zcode command runs as it is");
        // No app layout known (macOS, Linux).
        let bundle = d.path().join("ZCode.app").join("Contents").join("MacOS").join("ZCode");
        assert!(refused_program(&bundle.display().to_string(), None).is_some_and(|e| e.message.contains("only run headless on Windows")));
        let beside = d.path().join("zcode");
        assert!(refused_program(&beside.display().to_string(), None).is_some(), "ZCode's runtime is beside it");
        assert!(refused_program("zcode", None).is_none());
        assert!(refused_program(&script.display().to_string(), None).is_none(), "the runtime itself runs under Node");
        let options = BackendOptions { command: Some(bundle.display().to_string()), ..Default::default() };
        assert!(ZCode { app_exe: None }.check_native_options(&options, None).is_err());
        assert!(ZCode { app_exe: None }.check_native_options(&BackendOptions::default(), None).is_ok());
    }

    #[test]
    fn a_message_too_long_for_the_command_line_is_refused() {
        let l = Launch { program: "ZCode.exe".into(), script: Some(PathBuf::from("zcode.cjs")), as_node: true };
        let short = args_of(&BackendOptions::default(), Access::Build, "make a game");
        assert!(fits(&l, &short, 1_000).is_ok());
        let long = args_of(&BackendOptions::default(), Access::Build, &"x".repeat(2_000));
        let e = fits(&l, &long, 1_000).unwrap_err();
        assert_eq!(e.code, ErrorCode::OverLimit);
        assert!(e.message.contains("too long for ZCode") && e.message.contains("1000"), "{}", e.message);
        assert!(e.remediation.as_deref().is_some_and(|r| r.contains("stdin")), "{e:?}");
        // The real limit: a 40,000-character brief is refused on Windows, where #402 happened.
        let brief = args_of(&BackendOptions::default(), Access::Build, &"x".repeat(40_000));
        assert_eq!(ZCode::new().check_argv("ZCode.exe", &brief).is_err(), cfg!(windows));
        assert!(ZCode::new().check_argv("ZCode.exe", &short).is_ok());
    }

    #[test]
    fn no_model_yet_says_how_to_pick_one() {
        let mut p = StreamParser::new(Arc::new(ZCode::new()));
        let events = ZCode::new().parse_stderr(&mut p, "Error: Select a model before sending a message");
        assert!(
            matches!(events.as_slice(), [AgentEvent::Error { message, remediation: Some(fix), .. }] if message.contains("model") && fix.contains("pick a model")),
            "{events:?}"
        );
        assert!(ZCode::new().parse_stderr(&mut p, "warning: something else").is_empty());
    }

    #[test]
    fn ssh_is_refused() {
        let e = ZCode::new().check_remote_options(&BackendOptions::default(), "box", &Stop::default()).unwrap_err();
        assert!(e.message.contains("box"), "{}", e.message);
    }

    fn config() -> BackendConfig {
        BackendConfig { name: "ZCode".into(), kind: crate::BackendKind::AgentCli, model: "zcode".into(), base_url: None, ssh_host: None, enabled: true }
    }

    /// A missing program is an error with a fix, not a hang or a crash.
    #[test]
    fn a_missing_program_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let missing = d.path().join("ZCode.exe");
        let options = BackendOptions { command: Some(missing.display().to_string()), ..Default::default() };
        let mut spec = CliSpec::new(config(), options, false, None);
        spec.deep = true;
        let mut c = CliConversation::new(spec);
        let all = turn(&mut c, "hello");
        assert!(all.iter().any(|e| matches!(e, AgentEvent::Error { .. })), "{all:?}");
        assert!(all.iter().any(|e| matches!(e, AgentEvent::TurnDone { .. })), "{all:?}");
    }

    fn turn(c: &mut CliConversation, text: &str) -> Vec<AgentEvent> {
        c.send(text);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut all = Vec::new();
        while std::time::Instant::now() < deadline && !all.iter().any(|e| matches!(e, AgentEvent::TurnDone { .. })) {
            all.extend(c.poll());
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    #[cfg(unix)]
    fn errors(all: &[AgentEvent]) -> Vec<(&str, Option<&str>)> {
        all.iter()
            .filter_map(|e| match e {
                AgentEvent::Error { message, remediation, .. } => Some((message.as_str(), remediation.as_deref())),
                _ => None,
            })
            .collect()
    }

    /// A stand-in desktop app: its executable is a script named `ZCode` with the runtime beside it.
    /// It answers `--help` like ZCode 0.17.1, and otherwise records how it was started.
    #[cfg(unix)]
    fn stand_in(dir: &Path, run: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let (exe, _) = app(dir, "ZCode", true);
        let script = format!(
            "#!/bin/sh\nd=$(dirname \"$0\")\nif [ \"$2\" = --help ]; then echo '  -p, --prompt <text>  Run a single prompt without opening the TUI'; exit 0; fi\n\
             printf '%s\\n' \"ELECTRON_RUN_AS_NODE=$ELECTRON_RUN_AS_NODE\" \"$@\" > \"$d/argv\"\n{run}\n"
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    /// A conversation with the stand-in, whose executable is named `ZCode` (the Windows layout's
    /// `ZCode.exe` can't be run here), in Deep mode unless `deep` is false.
    #[cfg(unix)]
    fn conversation(exe: &Path, deep: bool) -> CliConversation {
        let options = BackendOptions { command: Some(exe.display().to_string()), ..Default::default() };
        let mut spec = CliSpec::new(config(), options, false, None);
        spec.adapters.register(Arc::new(ZCode { app_exe: Some("ZCode") }));
        spec.deep = deep;
        CliConversation::new(spec)
    }

    /// One turn through the real runner: the app starts as Node with its runtime first, the help
    /// probe goes the same way, and its printed answer is the reply.
    #[cfg(unix)]
    #[test]
    fn a_turn_runs_the_runtime_as_node_and_reads_its_answer() {
        let d = tempfile::tempdir().unwrap();
        let exe = stand_in(d.path(), "echo 'It is a game.'");
        let mut c = conversation(&exe, true);
        let all = turn(&mut c, "What does this program do?");
        let text: String = all.iter().filter_map(|e| if let AgentEvent::TextDelta { text } = e { Some(text.clone()) } else { None }).collect();
        assert_eq!(text, "It is a game.\n", "{all:?}");
        assert!(errors(&all).is_empty(), "{all:?}");
        let argv = std::fs::read_to_string(d.path().join("argv")).unwrap();
        let lines: Vec<&str> = argv.lines().collect();
        assert_eq!(lines[0], "ELECTRON_RUN_AS_NODE=1", "{argv}");
        assert!(lines[1].ends_with("zcode.cjs"), "the runtime comes first: {argv}");
        assert_eq!(lines[2..5], ["--mode", "plan", "-p"], "{argv}");
        assert!(argv.contains("What does this program do?"), "{argv}");
    }

    /// In Clean room the run is refused before ZCode starts at all, help probe included.
    #[cfg(unix)]
    #[test]
    fn a_clean_room_turn_never_starts_zcode() {
        let d = tempfile::tempdir().unwrap();
        let exe = stand_in(d.path(), "true");
        std::fs::write(&exe, "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n").unwrap();
        let mut c = conversation(&exe, false);
        let all = turn(&mut c, "hello");
        assert!(errors(&all).iter().any(|(m, _)| m.contains("Clean room")), "{all:?}");
        assert!(all.iter().any(|e| matches!(e, AgentEvent::TurnDone { .. })), "{all:?}");
        assert!(!d.path().join("ran").exists(), "ZCode was started: {all:?}");
    }

    /// A turn that fails because no model was picked says how to pick one, and that is the turn's
    /// last error: a run keeps the last one, so a generic exit error after it would hide the fix.
    #[cfg(unix)]
    #[test]
    fn a_failed_turn_ends_on_the_no_model_fix() {
        let d = tempfile::tempdir().unwrap();
        let exe = stand_in(d.path(), "echo 'Error: Select a model before sending a message' >&2\nexit 1");
        let mut c = conversation(&exe, true);
        let all = turn(&mut c, "hello");
        let errs = errors(&all);
        assert!(errs.last().is_some_and(|(_, fix)| fix.is_some_and(|f| f.contains("pick a model"))), "{all:?}");
        assert_eq!(errs.len(), 1, "{all:?}");
        assert!(all.iter().any(|e| matches!(e, AgentEvent::TurnDone { .. })), "{all:?}");
    }

    /// A failure that says nothing of its own still gets the exit code and the end of its output.
    #[cfg(unix)]
    #[test]
    fn a_failure_without_its_own_error_still_says_how_it_ended() {
        let d = tempfile::tempdir().unwrap();
        let exe = stand_in(d.path(), "echo 'TypeError: boom' >&2\nexit 3");
        let mut c = conversation(&exe, true);
        let all = turn(&mut c, "hello");
        let errs = errors(&all);
        assert_eq!(errs.len(), 1, "{all:?}");
        assert!(format!("{errs:?}").contains("boom"), "{errs:?}");
    }

    /// A start that prints a stack of hundreds of KB keeps only a bounded part of it, and still
    /// the end, which says why.
    #[cfg(unix)]
    #[test]
    fn a_long_stack_on_stderr_is_capped() {
        let d = tempfile::tempdir().unwrap();
        let stack = "i=0; while [ $i -lt 4000 ]; do echo \"    at frame$i (file:///resources/glm/zcode.cjs:1:1)\" >&2; i=$((i+1)); done\necho 'Error: THE END' >&2\nexit 1";
        let exe = stand_in(d.path(), stack);
        let out = ZCode { app_exe: Some("ZCode") }.process(&exe.display().to_string()).arg("go").timeout(Duration::from_secs(30)).run().unwrap();
        assert!(!out.success);
        assert!(out.stderr_truncated, "about 200 KB were printed");
        assert!(out.stderr.len() <= STDERR_CAP, "{}", out.stderr.len());
        assert!(out.stderr.len() + out.stderr_tail.len() <= STDERR_CAP + 16 * 1024);
        assert!(out.end_text().trim_end().ends_with("Error: THE END"), "the end is kept");
        // Through the runner the turn still ends with one error that names how it ended.
        let mut c = conversation(&exe, true);
        let all = turn(&mut c, "hello");
        assert_eq!(errors(&all).len(), 1, "{:?}", errors(&all));
        assert!(format!("{:?}", errors(&all)).contains("THE END"), "{:?}", errors(&all));
    }
}
