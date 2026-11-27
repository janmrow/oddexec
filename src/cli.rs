use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clap::{Args, ColorChoice, Parser, Subcommand, ValueEnum, builder::Styles};

use crate::engine;
use crate::error::{Error, IoContext, Result};
use crate::model::{
    Comparison, Contract, DEFAULT_OUTPUT_LIMIT, DEFAULT_TIMEOUT_MS, Experiment, MAX_ARTIFACTS,
    MAX_OUTPUT_LIMIT, MAX_TIMEOUT_MS, Reason, ReplayOutcome, Report, Status,
};
use crate::replay;
use crate::report::{self, Format};
use crate::scenarios::{Environment, Scenario};
use crate::workspace::{self, Workspace};

#[derive(Parser)]
#[command(
    version,
    about = "Same command. Different conditions.",
    long_about = "Run trusted commands under changed execution conditions and compare their behavior.",
    color = ColorChoice::Never,
    styles = Styles::plain()
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a baseline and environmental experiments.
    Check(Check),
    /// List scenarios and their prerequisites.
    List,
    /// Describe a scenario and its limits.
    Explain { scenario: String },
    /// Rerun a trusted recipe saved by check.
    Replay(Replay),
}

#[derive(Args)]
#[command(
    after_help = "Examples:\n  oddexec check -- mytool --version\n  oddexec check --only path-spaces --fixture fixtures -- mytool convert input.json\n\nThe command runs multiple times with your privileges. Use trusted commands and test data."
)]
struct Check {
    /// Copy the contents of this directory into a fresh working directory for each run.
    #[arg(long, value_name = "DIR")]
    fixture: Option<PathBuf>,

    /// Supply repeatable stdin from a regular file (up to 8 MiB).
    #[arg(long, value_name = "FILE")]
    stdin: Option<PathBuf>,

    /// Run these comma-separated scenarios after the mandatory repeat-baseline.
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    only: Vec<String>,

    /// Require exit=N, stdout=same, stderr=same, or artifacts=same. Repeat as needed.
    #[arg(long, value_name = "RULE", value_delimiter = ',')]
    expect: Vec<String>,

    /// Omit stdout or stderr from comparisons for commands with variable output.
    #[arg(long, value_name = "STREAMS", value_delimiter = ',')]
    ignore: Vec<StreamName>,

    /// Observe a relative output file within the fixture. Repeat as needed.
    #[arg(long, value_name = "PATH")]
    artifact: Vec<PathBuf>,

    /// Maximum runtime per process in milliseconds.
    #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS, value_name = "MS")]
    timeout_ms: u64,

    /// Maximum retained preview bytes per stream per trial before escaping.
    #[arg(long, default_value_t = DEFAULT_OUTPUT_LIMIT, value_name = "BYTES")]
    output_limit: usize,

    /// Save one private local recipe per confirmed violation.
    #[arg(long, value_name = "DIR")]
    save_cases: Option<PathBuf>,

    #[command(flatten)]
    reporting: Reporting,

    /// Executable followed by literal arguments.
    #[arg(last = true, required = true, num_args = 1.., value_name = "COMMAND")]
    target: Vec<OsString>,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum StreamName {
    Stdout,
    Stderr,
}

#[derive(Args)]
struct Reporting {
    /// Choose a human-readable or versioned JSON report.
    #[arg(long, value_enum, default_value = "text")]
    format: Format,

    /// Include escaped stdout and stderr previews, which may contain secrets.
    #[arg(long)]
    show_output: bool,
}

#[derive(Args)]
struct Replay {
    /// Read a trusted recipe. It specifies the executable and its arguments.
    recipe: PathBuf,

    #[command(flatten)]
    reporting: Reporting,
}

pub fn main() -> u8 {
    let result = match Cli::parse().command {
        Command::Check(check) => {
            let report = run_check(&check);
            return finish_report(check.reporting.format, &report);
        }
        Command::Replay(replay) => {
            let report = run_replay(&replay);
            return finish_report(replay.reporting.format, &report);
        }
        Command::List => list(io::stdout().lock()),
        Command::Explain { scenario } => explain(io::stdout().lock(), &scenario),
    };
    match result {
        Ok(()) => 0,
        Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(error) => {
            diagnostic(&error.to_string());
            2
        }
    }
}

fn run_check(check: &Check) -> Report {
    let mut contract = Contract::default();
    let result = (|| {
        contract = parse_contract(&check.expect, &check.ignore)?;
        let env = std::env::vars_os().collect::<Environment>();
        let cwd = std::env::current_dir().context("read current directory")?;
        let program = workspace::resolve_program(&check.target[0], &cwd, &env)?;
        let mut spec = Experiment {
            program,
            args: check.target[1..].to_vec(),
            fixture: check.fixture.as_ref().map(|path| cwd.join(path)),
            stdin: check.stdin.as_ref().map(|path| cwd.join(path)),
            cwd,
            artifacts: check.artifact.clone(),
            contract: contract.clone(),
            timeout: Duration::from_millis(check.timeout_ms),
            output_limit: check.output_limit,
        };
        validate(&mut spec)?;
        let mut scenarios = plan(&check.only)?;
        let interrupted = register_interrupt()?;
        let workspace = Workspace::new(&spec)?;
        if check.only.is_empty() {
            scenarios.retain(|scenario| {
                scenario
                    .unavailable(&spec, &env, workspace.input())
                    .is_none()
            });
        }
        let mut report = engine::run(
            &spec,
            &env,
            &workspace,
            &scenarios,
            check.reporting.show_output,
            &interrupted,
        );
        if let Some(directory) = &check.save_cases {
            if let Err(error) =
                replay::save_cases(directory, &spec, workspace.identities(), &mut report)
            {
                report.errors.push(error.to_string());
            }
        }
        report.update_status();
        Ok(report)
    })();
    result.unwrap_or_else(|error| setup_error(contract, error))
}

fn run_replay(arguments: &Replay) -> Report {
    let mut contract = Contract::default();
    let result = (|| {
        let mut replay = replay::load(&arguments.recipe)?;
        contract = replay.spec.contract.clone();
        validate(&mut replay.spec)?;
        let interrupted = register_interrupt()?;
        let workspace = Workspace::new(&replay.spec)?;
        replay.verify_inputs(workspace.identities())?;
        let scenarios: Vec<_> = (replay.scenario != Scenario::Baseline)
            .then_some(replay.scenario)
            .into_iter()
            .collect();
        let mut report = engine::run(
            &replay.spec,
            &std::env::vars_os().collect(),
            &workspace,
            &scenarios,
            arguments.reporting.show_output,
            &interrupted,
        );
        replay.record_outcome(&mut report);
        Ok(report)
    })();
    result.unwrap_or_else(|error| {
        let mut report = setup_error(contract, error);
        report.replay = Some(ReplayOutcome::Inconclusive);
        report
    })
}

fn parse_contract(expected: &[String], ignored: &[StreamName]) -> Result<Contract> {
    let mut contract = Contract::default();
    for stream in ignored {
        let mode = match stream {
            StreamName::Stdout => &mut contract.stdout,
            StreamName::Stderr => &mut contract.stderr,
        };
        if *mode == Comparison::Ignore {
            return Err(Error::Invalid("duplicate stream in --ignore".into()));
        }
        *mode = Comparison::Ignore;
    }
    let mut exit_seen = false;
    for rule in expected {
        if let Some(code) = rule.strip_prefix("exit=") {
            if exit_seen || code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Error::Invalid(
                    "provide one exit=N rule with a code from 0 through 255".into(),
                ));
            }
            contract.exit = code.parse().map_err(|_| {
                Error::Invalid("expected exit code must be from 0 through 255".into())
            })?;
            exit_seen = true;
        } else {
            let mode = match rule.as_str() {
                "stdout=same" => &mut contract.stdout,
                "stderr=same" => &mut contract.stderr,
                "artifacts=same" => &mut contract.artifacts,
                _ => {
                    return Err(Error::Invalid(format!(
                        "invalid expectation {rule:?}; run oddexec check --help"
                    )));
                }
            };
            if *mode != Comparison::Observe {
                return Err(Error::Invalid(format!(
                    "duplicate or conflicting expectation {rule:?}"
                )));
            }
            *mode = Comparison::Same;
        }
    }
    Ok(contract)
}

fn validate(spec: &mut Experiment) -> Result<()> {
    if spec.timeout.is_zero() || spec.timeout.as_millis() > u128::from(MAX_TIMEOUT_MS) {
        return Err(Error::Invalid(format!(
            "timeout must be from 1 through {MAX_TIMEOUT_MS} ms"
        )));
    }
    if spec.output_limit > MAX_OUTPUT_LIMIT {
        return Err(Error::Invalid(format!(
            "output limit must be from 0 through {MAX_OUTPUT_LIMIT} bytes"
        )));
    }
    if spec.artifacts.len() > MAX_ARTIFACTS {
        return Err(Error::Invalid(format!(
            "observe at most {MAX_ARTIFACTS} artifact paths"
        )));
    }
    if spec.contract.artifacts == Comparison::Same && spec.artifacts.is_empty() {
        return Err(Error::Invalid(
            "artifacts=same requires at least one --artifact PATH".into(),
        ));
    }
    if !spec.artifacts.is_empty() && spec.fixture.is_none() {
        return Err(Error::Invalid("--artifact requires --fixture DIR".into()));
    }
    if [&spec.program, &spec.cwd]
        .into_iter()
        .chain(&spec.fixture)
        .chain(&spec.stdin)
        .any(|path| !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0))
        || spec
            .args
            .iter()
            .any(|arg| arg.as_encoded_bytes().contains(&0))
    {
        return Err(Error::Invalid(
            "execution paths must be absolute and paths and arguments cannot contain NUL bytes"
                .into(),
        ));
    }
    spec.artifacts = workspace::artifact_paths(std::mem::take(&mut spec.artifacts))?;
    Ok(())
}

fn plan(selected: &[String]) -> Result<Vec<Scenario>> {
    if selected.is_empty() {
        return Ok(Scenario::ALL
            .into_iter()
            .filter(|scenario| *scenario != Scenario::RepeatBaseline)
            .collect());
    }
    let mut scenarios = Vec::new();
    for raw in selected {
        let scenario = Scenario::parse(raw)?;
        if scenarios.contains(&scenario) {
            return Err(Error::Invalid(format!("duplicate scenario {raw:?}")));
        }
        scenarios.push(scenario);
    }
    scenarios.retain(|scenario| *scenario != Scenario::RepeatBaseline);
    Ok(scenarios)
}

fn register_interrupt() -> Result<Arc<AtomicBool>> {
    let interrupted = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&interrupted))
            .context("register interruption handler")?;
    }
    Ok(interrupted)
}

fn setup_error(contract: Contract, error: Error) -> Report {
    let mut report = Report::new(contract);
    report.baseline = report
        .baseline
        .with_reason(Reason::ToolError, error.to_string())
        .with_status(Status::Error);
    report.update_status();
    report
}

fn finish_report(format: Format, report: &Report) -> u8 {
    match report::write(io::stdout().lock(), format, report) {
        Ok(()) => report.exit_code,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => report.exit_code,
        Err(error) => {
            diagnostic(&format!("write report: {error}"));
            2
        }
    }
}

fn diagnostic(message: &str) {
    let _ = writeln!(io::stderr().lock(), "oddexec: {message}");
}

fn list(mut out: impl Write) -> Result<()> {
    for scenario in Scenario::ALL {
        let desc = scenario.description();
        writeln!(
            out,
            "{:<16}  {}  [{}]",
            desc.id, desc.purpose, desc.requirement
        )
        .context("write scenario list")?;
    }
    out.flush().context("flush scenario list")
}

fn explain(mut out: impl Write, id: &str) -> Result<()> {
    let desc = Scenario::parse(id)?.description();
    writeln!(
        out,
        "{}\n\n{}\n\nChange       {}\nRequires     {}\nInvariant    Preserve the expected exit status.\nLimits       {}",
        desc.id, desc.purpose, desc.change, desc.requirement, desc.limitation
    ).context("write scenario explanation")?;
    out.flush().context("flush scenario explanation")
}
