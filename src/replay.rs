use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::error::{Error, IoContext, Result};
use crate::model::{
    Contract, Experiment, ReplayOutcome, Report, SCHEMA_VERSION, Status, Violation,
};
use crate::scenarios::Scenario;
use crate::workspace::{InputIdentities, open_regular};

const MAX_RECIPE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    schema_version: String,
    scenario: Scenario,
    program: NativeString,
    args: Vec<NativeString>,
    cwd: NativeString,
    fixture: Option<NativeString>,
    stdin: Option<NativeString>,
    artifacts: Vec<String>,
    contract: Contract,
    timeout_ms: u64,
    output_limit: usize,
    inputs: InputIdentities,
    violation: Violation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum NativeString {
    Text(String),
    Bytes { unix_bytes: Vec<u8> },
}

impl NativeString {
    fn new(value: &OsStr) -> Self {
        match value.to_str() {
            Some(text) => Self::Text(text.into()),
            None => Self::Bytes {
                unix_bytes: value.as_bytes().to_vec(),
            },
        }
    }

    fn into_os_string(self) -> OsString {
        match self {
            Self::Text(text) => text.into(),
            Self::Bytes { unix_bytes } => OsString::from_vec(unix_bytes),
        }
    }

    fn into_path(self) -> PathBuf {
        self.into_os_string().into()
    }
}

pub struct Replay {
    pub scenario: Scenario,
    pub spec: Experiment,
    inputs: InputIdentities,
    violation: Violation,
}

impl Replay {
    pub fn verify_inputs(&self, actual: &InputIdentities) -> Result<()> {
        if &self.inputs != actual {
            return Err(Error::Invalid(
                "fixture or stdin input changed since this case was saved".into(),
            ));
        }
        Ok(())
    }

    pub fn record_outcome(&self, report: &mut Report) {
        let trial = if self.scenario == Scenario::Baseline {
            Some(&report.baseline)
        } else {
            report
                .scenarios
                .iter()
                .find(|trial| trial.id == self.scenario)
        };
        report.replay = Some(
            match trial.map(|trial| (trial.status, trial.violation.as_ref())) {
                Some((Status::Fail, Some(violation))) if violation == &self.violation => {
                    ReplayOutcome::Reproduced
                }
                Some((Status::Fail, _)) => ReplayOutcome::DifferentViolation,
                Some((Status::Pass | Status::Diff, _)) if report.exit_code == 0 => {
                    ReplayOutcome::NotReproduced
                }
                _ => ReplayOutcome::Inconclusive,
            },
        );
        report.update_status();
    }
}

pub fn load(path: &Path) -> Result<Replay> {
    let file = open_regular(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_RECIPE_BYTES + 1)
        .read_to_end(&mut bytes)
        .at("read replay recipe", path)?;
    if bytes.len() as u64 > MAX_RECIPE_BYTES {
        return Err(Error::Invalid("replay recipe exceeds 2 MiB".into()));
    }
    #[derive(Deserialize)]
    struct Version {
        schema_version: String,
    }
    let version: Version =
        serde_json::from_slice(&bytes).at("read replay recipe version from", path)?;
    if version.schema_version != SCHEMA_VERSION {
        return Err(Error::Invalid(format!(
            "unsupported replay schema version {:?}",
            version.schema_version
        )));
    }
    let recipe: Recipe = serde_json::from_slice(&bytes).at("parse replay recipe", path)?;
    if recipe.scenario == Scenario::RepeatBaseline || recipe.violation.is_empty() {
        return Err(Error::Invalid(
            "replay recipe must contain a confirmed violation".into(),
        ));
    }
    Ok(Replay {
        scenario: recipe.scenario,
        spec: Experiment {
            program: recipe.program.into_path(),
            args: recipe
                .args
                .into_iter()
                .map(NativeString::into_os_string)
                .collect(),
            cwd: recipe.cwd.into_path(),
            fixture: recipe.fixture.map(NativeString::into_path),
            stdin: recipe.stdin.map(NativeString::into_path),
            artifacts: recipe.artifacts.into_iter().map(PathBuf::from).collect(),
            contract: recipe.contract,
            timeout: Duration::from_millis(recipe.timeout_ms),
            output_limit: recipe.output_limit,
        },
        inputs: recipe.inputs,
        violation: recipe.violation,
    })
}

pub fn save_cases(
    directory: &Path,
    spec: &Experiment,
    inputs: &InputIdentities,
    report: &mut Report,
) -> Result<()> {
    let confirmed = std::iter::once(&report.baseline)
        .chain(&report.scenarios)
        .filter_map(|trial| {
            trial
                .violation
                .as_ref()
                .filter(|_| trial.confirmed)
                .map(|violation| (trial.id, violation))
        });
    let mut confirmed = confirmed.peekable();
    if confirmed.peek().is_none() {
        return Ok(());
    }
    let fixture = spec
        .fixture
        .as_ref()
        .map(|path| fs::canonicalize(path).at("resolve fixture", path))
        .transpose()?;
    let absolute_directory = prospective_path(directory)?;
    if fixture.is_some_and(|path| absolute_directory.starts_with(path)) {
        return Err(Error::Invalid(
            "save replay recipes outside the fixture directory".into(),
        ));
    }
    fs::create_dir_all(directory).at("create replay directory", directory)?;
    for (scenario, violation) in confirmed {
        let recipe = Recipe {
            schema_version: SCHEMA_VERSION.into(),
            scenario,
            program: NativeString::new(spec.program.as_os_str()),
            args: spec.args.iter().map(|arg| NativeString::new(arg)).collect(),
            cwd: NativeString::new(spec.cwd.as_os_str()),
            fixture: spec
                .fixture
                .as_ref()
                .map(|path| NativeString::new(path.as_os_str())),
            stdin: spec
                .stdin
                .as_ref()
                .map(|path| NativeString::new(path.as_os_str())),
            artifacts: spec
                .artifacts
                .iter()
                .map(|path| path.to_str().expect("validated artifact path").into())
                .collect(),
            contract: spec.contract.clone(),
            timeout_ms: spec
                .timeout
                .as_millis()
                .try_into()
                .expect("validated timeout"),
            output_limit: spec.output_limit,
            inputs: InputIdentities {
                fixture: inputs.fixture.clone(),
                stdin: inputs.stdin.clone(),
            },
            violation: violation.clone(),
        };
        let path = directory.join(format!("{}.json", scenario.id()));
        match write(&path, &recipe) {
            Ok(()) => match path.to_str() {
                Some(path) => report.cases.push(path.into()),
                None => report
                    .cases_unix_bytes
                    .push(path.as_os_str().as_bytes().to_vec()),
            },
            Err(error) => report.errors.push(error.to_string()),
        }
    }
    Ok(())
}

fn prospective_path(path: &Path) -> Result<PathBuf> {
    // Canonicalize existing ancestors before creating directories, including symlinks.
    match fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let Some((parent, name)) = path.parent().zip(path.file_name()) else {
                return Err(error).at("resolve replay directory", path);
            };
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            Ok(prospective_path(parent)?.join(name))
        }
        Err(error) => Err(error).at("resolve replay directory", path),
    }
}

fn write(path: &Path, recipe: &Recipe) -> Result<()> {
    use std::io::Write;

    let bytes = serde_json::to_vec(recipe).at("encode replay recipe for", path)?;
    if bytes.len() as u64 + 1 > MAX_RECIPE_BYTES {
        return Err(Error::Invalid("replay recipe exceeds 2 MiB".into()));
    }
    let mut file =
        NamedTempFile::new_in(path.parent().expect("case is within the output directory"))
            .at("create replay recipe in directory for", path)?;
    file.write_all(&bytes).at("write replay recipe", path)?;
    file.write_all(b"\n").at("terminate replay recipe", path)?;
    file.as_file().sync_all().at("sync replay recipe", path)?;
    file.persist_noclobber(path)
        .map_err(|error| error.error)
        .at("save replay recipe", path)?;
    Ok(())
}
