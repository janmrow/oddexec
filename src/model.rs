use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::scenarios::Scenario;

pub const SCHEMA_VERSION: &str = "1";
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;
pub const MAX_TIMEOUT_MS: u64 = 86_400_000;
pub const DEFAULT_OUTPUT_LIMIT: usize = 65_536;
pub const MAX_OUTPUT_LIMIT: usize = 1_048_576;
pub const MAX_ARTIFACTS: usize = 32;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    Ignore,
    #[default]
    Observe,
    Same,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub exit: u8,
    pub stdout: Comparison,
    pub stderr: Comparison,
    pub artifacts: Comparison,
}

#[derive(Debug)]
pub struct Experiment {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub fixture: Option<PathBuf>,
    pub stdin: Option<PathBuf>,
    pub artifacts: Vec<PathBuf>,
    pub contract: Contract,
    pub timeout: Duration,
    pub output_limit: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    Diff,
    Unstable,
    Skip,
    Error,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Diff => "DIFF",
            Self::Unstable => "UNSTABLE",
            Self::Skip => "SKIP",
            Self::Error => "ERROR",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Self::Pass | Self::Diff => 0,
            Self::Fail => 1,
            Self::Error => 2,
            Self::Unstable | Self::Skip => 3,
        }
    }

    // An independently confirmed failure remains actionable when another trial is incomplete.
    fn priority(self) -> u8 {
        match self {
            Self::Pass => 0,
            Self::Diff => 1,
            Self::Skip => 2,
            Self::Unstable => 3,
            Self::Fail => 4,
            Self::Error => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Termination {
    Exit { code: i32 },
    Signal { signal: i32 },
    Timeout,
}

impl std::fmt::Display for Termination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exit { code } => write!(f, "exit code {code}"),
            Self::Signal { signal } => write!(f, "signal {signal}"),
            Self::Timeout => f.write_str("timeout"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Fingerprint {
    pub bytes: u64,
    pub blake3: String,
}

#[derive(Debug, Serialize)]
pub struct Stream {
    #[serde(flatten)]
    pub fingerprint: Fingerprint,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Artifact {
    pub path: String,
    pub file: Option<Fingerprint>,
}

#[derive(Debug, Serialize)]
pub struct Observation {
    pub termination: Termination,
    pub duration_ms: u128,
    pub stdout: Stream,
    pub stderr: Stream,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Observable {
    Termination,
    Stdout,
    Stderr,
    Artifacts,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Violation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub termination: Option<Termination>,
    pub changed: Vec<Observable>,
}

impl Violation {
    pub fn is_empty(&self) -> bool {
        self.termination.is_none() && self.changed.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ExitExpectationViolated,
    InvariantViolated,
    ObservationsChanged,
    BaselineChanged,
    BaselineUnavailable,
    ViolationNotConfirmed,
    PrerequisiteMissing,
    ConditionAlreadyPresent,
    ToolError,
}

#[derive(Debug, Serialize)]
pub struct TrialResult {
    pub id: Scenario,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<Observation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<Observable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub violation: Option<Violation>,
    pub confirmed: bool,
}

impl TrialResult {
    pub fn new(id: Scenario, status: Status) -> Self {
        Self {
            id,
            status,
            reason: None,
            detail: None,
            observation: None,
            confirmation: None,
            changed: Vec::new(),
            violation: None,
            confirmed: false,
        }
    }

    pub fn with_status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    pub fn with_reason(mut self, reason: Reason, detail: impl Into<String>) -> Self {
        self.reason = Some(reason);
        self.detail = Some(detail.into());
        self
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayOutcome {
    Reproduced,
    NotReproduced,
    DifferentViolation,
    Inconclusive,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: &'static str,
    pub status: Status,
    pub exit_code: u8,
    pub contract: Contract,
    pub baseline: TrialResult,
    pub scenarios: Vec<TrialResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay: Option<ReplayOutcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cases_unix_bytes: Vec<Vec<u8>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

impl Report {
    pub fn new(contract: Contract) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            status: Status::Pass,
            exit_code: 0,
            contract,
            baseline: TrialResult::new(Scenario::Baseline, Status::Pass),
            scenarios: Vec::new(),
            replay: None,
            cases: Vec::new(),
            cases_unix_bytes: Vec::new(),
            errors: Vec::new(),
        }
    }

    pub fn update_status(&mut self) {
        let outcomes = std::iter::once(&self.baseline).chain(&self.scenarios);
        self.status = outcomes
            .map(|trial| trial.status)
            .max_by_key(|status| status.priority())
            .unwrap_or(Status::Pass);
        if matches!(self.replay, Some(ReplayOutcome::DifferentViolation))
            || (matches!(self.replay, Some(ReplayOutcome::Inconclusive))
                && self.status == Status::Fail)
        {
            self.status = Status::Unstable;
        }
        if !self.errors.is_empty() {
            self.status = Status::Error;
        }
        self.exit_code = self.status.exit_code();
    }
}
