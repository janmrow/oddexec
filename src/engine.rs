use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Error, Result};
use crate::model::{
    Comparison, Contract, Experiment, Observable, Observation, Reason, Report, Status, Termination,
    TrialResult, Violation,
};
use crate::runner;
use crate::scenarios::{Environment, Scenario};
use crate::workspace::Workspace;

pub fn run(
    spec: &Experiment,
    env: &Environment,
    workspace: &Workspace,
    scenarios: &[Scenario],
    show_output: bool,
    interrupted: &AtomicBool,
) -> Report {
    let mut report = Report::new(spec.contract.clone());
    let execute = |scenario| {
        if interrupted.load(Ordering::Relaxed) {
            return Err(Error::Interrupted);
        }
        let result = (|| {
            let trial = workspace.prepare(spec, env, scenario)?;
            let input = if scenario == Scenario::StdinEof {
                &[]
            } else {
                workspace.input()
            };
            runner::run(spec, &trial, input, show_output, interrupted)
        })();
        let cleanup = workspace.clean();
        match (result, cleanup) {
            (Err(error), Err(cleanup)) => Err(Error::Invalid(format!("{error}; {cleanup}"))),
            (Err(error), _) | (_, Err(error)) => Err(error),
            (Ok(observation), Ok(())) => Ok(observation),
        }
    };

    let (baseline, repeat) = reference(&spec.contract, &execute);
    report.baseline = baseline;
    report.scenarios.push(repeat);
    for &scenario in scenarios {
        let trial = if report.baseline.status != Status::Pass
            || report.scenarios[0].status != Status::Pass
        {
            TrialResult::new(scenario, Status::Skip).with_reason(
                Reason::BaselineUnavailable,
                "requires a usable, stable baseline",
            )
        } else if interrupted.load(Ordering::Relaxed) {
            error_result(scenario, &Error::Interrupted)
        } else if let Some((reason, detail)) = scenario.unavailable(spec, env, workspace.input()) {
            TrialResult::new(scenario, Status::Skip).with_reason(reason, detail)
        } else {
            compare_scenario(
                scenario,
                &spec.contract,
                report
                    .baseline
                    .observation
                    .as_ref()
                    .expect("usable baseline"),
                &execute,
            )
        };
        report.scenarios.push(trial);
    }
    report.update_status();
    report
}

fn reference(
    contract: &Contract,
    execute: &impl Fn(Scenario) -> Result<Observation>,
) -> (TrialResult, TrialResult) {
    let mut baseline = TrialResult::new(Scenario::Baseline, Status::Pass);
    let mut repeat = TrialResult::new(Scenario::RepeatBaseline, Status::Pass);
    let first = match execute(Scenario::Baseline) {
        Ok(observation) => observation,
        Err(error) => {
            return (
                error_result(Scenario::Baseline, &error),
                repeat
                    .with_reason(
                        Reason::BaselineUnavailable,
                        "initial reference could not run",
                    )
                    .with_status(Status::Skip),
            );
        }
    };
    let violation = violations(contract, &first, &[]);
    let second = match execute(Scenario::RepeatBaseline) {
        Ok(observation) => observation,
        Err(error) => {
            baseline.observation = Some(first);
            return (baseline, error_result(Scenario::RepeatBaseline, &error));
        }
    };

    let changed = differences(contract, &first, &second);
    if !changed.is_empty() {
        let detail = format!(
            "reference observations changed: {}",
            observable_names(&changed)
        );
        repeat = repeat
            .with_reason(Reason::BaselineChanged, detail)
            .with_status(Status::Unstable);
        repeat.changed = changed;
    } else if !violation.is_empty() {
        let detail = violation_detail(contract, &violation);
        baseline = baseline
            .with_reason(Reason::ExitExpectationViolated, &detail)
            .with_status(Status::Fail);
        baseline.violation = Some(violation);
        baseline.confirmed = true;
        repeat = repeat
            .with_reason(Reason::ExitExpectationViolated, detail)
            .with_status(Status::Fail);
    }
    baseline.observation = Some(first);
    repeat.observation = Some(second);
    (baseline, repeat)
}

fn compare_scenario(
    id: Scenario,
    contract: &Contract,
    baseline: &Observation,
    execute: &impl Fn(Scenario) -> Result<Observation>,
) -> TrialResult {
    let first = match execute(id) {
        Ok(observation) => observation,
        Err(error) => return error_result(id, &error),
    };
    let mut trial = TrialResult::new(id, Status::Pass);
    trial.changed = differences(contract, baseline, &first);
    let violation = violations(contract, &first, &trial.changed);
    trial.observation = Some(first);

    if violation.is_empty() {
        return if trial.changed.is_empty() {
            trial
        } else {
            let detail = format!("changed: {}", observable_names(&trial.changed));
            trial
                .with_reason(Reason::ObservationsChanged, detail)
                .with_status(Status::Diff)
        };
    }

    let detail = violation_detail(contract, &violation);
    let confirmation = match execute(id) {
        Ok(observation) => observation,
        Err(error) => {
            return trial
                .with_reason(Reason::ToolError, format!("confirm scenario: {error}"))
                .with_status(Status::Error);
        }
    };
    let changed = differences(contract, baseline, &confirmation);
    let confirmed = violation == violations(contract, &confirmation, &changed);
    trial.confirmation = Some(confirmation);
    if confirmed {
        let reason = if violation.termination.is_some() {
            Reason::ExitExpectationViolated
        } else {
            Reason::InvariantViolated
        };
        trial.violation = Some(violation);
        trial.confirmed = true;
        trial.with_reason(reason, detail).with_status(Status::Fail)
    } else {
        trial
            .with_reason(
                Reason::ViolationNotConfirmed,
                format!("{detail}; the confirmation produced a different result"),
            )
            .with_status(Status::Unstable)
    }
}

fn error_result(id: Scenario, error: &Error) -> TrialResult {
    TrialResult::new(id, Status::Error).with_reason(Reason::ToolError, error.to_string())
}

fn differences(
    contract: &Contract,
    baseline: &Observation,
    observed: &Observation,
) -> Vec<Observable> {
    let mut changed = Vec::new();
    if baseline.termination != observed.termination {
        changed.push(Observable::Termination);
    }
    if contract.stdout != Comparison::Ignore
        && baseline.stdout.fingerprint != observed.stdout.fingerprint
    {
        changed.push(Observable::Stdout);
    }
    if contract.stderr != Comparison::Ignore
        && baseline.stderr.fingerprint != observed.stderr.fingerprint
    {
        changed.push(Observable::Stderr);
    }
    if contract.artifacts != Comparison::Ignore
        && !baseline
            .artifacts
            .iter()
            .map(|artifact| &artifact.file)
            .eq(observed.artifacts.iter().map(|artifact| &artifact.file))
    {
        changed.push(Observable::Artifacts);
    }
    changed
}

fn violations(contract: &Contract, observed: &Observation, changed: &[Observable]) -> Violation {
    let expected = Termination::Exit {
        code: i32::from(contract.exit),
    };
    let changed = changed
        .iter()
        .copied()
        .filter(|item| match item {
            Observable::Termination => false,
            Observable::Stdout => contract.stdout == Comparison::Same,
            Observable::Stderr => contract.stderr == Comparison::Same,
            Observable::Artifacts => contract.artifacts == Comparison::Same,
        })
        .collect();
    Violation {
        termination: (observed.termination != expected).then_some(observed.termination),
        changed,
    }
}

fn violation_detail(contract: &Contract, violation: &Violation) -> String {
    let mut parts = Vec::new();
    if let Some(termination) = violation.termination {
        parts.push(format!(
            "{termination}; expected exit code {}",
            contract.exit
        ));
    }
    if !violation.changed.is_empty() {
        parts.push(format!(
            "expected matching {}",
            observable_names(&violation.changed)
        ));
    }
    parts.join(". ")
}

fn observable_names(items: &[Observable]) -> String {
    items
        .iter()
        .map(|item| match item {
            Observable::Termination => "termination",
            Observable::Stdout => "stdout",
            Observable::Stderr => "stderr",
            Observable::Artifacts => "artifacts",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(termination: Termination, stdout: &str, stderr: &str) -> Observation {
        use crate::model::{Fingerprint, Stream};

        let stream = |value: &str| Stream {
            fingerprint: Fingerprint {
                bytes: value.len() as u64,
                blake3: blake3::hash(value.as_bytes()).to_hex().to_string(),
            },
            truncated: false,
            preview: None,
        };
        Observation {
            termination,
            duration_ms: 0,
            stdout: stream(stdout),
            stderr: stream(stderr),
            artifacts: vec![],
        }
    }

    #[test]
    fn confirms_same_required_violation_even_when_advisory_output_varies() {
        use std::cell::RefCell;

        let exit = Termination::Exit { code: 0 };
        let contract = Contract {
            stdout: Comparison::Same,
            ..Contract::default()
        };
        let base = observation(exit, "reference", "info");
        let observations = RefCell::new(
            [
                observation(exit, "first", "log a"),
                observation(exit, "confirmed", "log b"),
            ]
            .into_iter(),
        );
        let trial = compare_scenario(Scenario::EmptyHome, &contract, &base, &|_| {
            Ok(observations.borrow_mut().next().unwrap())
        });
        assert_eq!(trial.status, Status::Fail);
        assert_eq!(trial.changed, [Observable::Stdout, Observable::Stderr]);
        assert_eq!(trial.violation.unwrap().changed, [Observable::Stdout]);
    }

    #[test]
    fn rejects_confirmation_when_termination_differs() {
        use std::cell::RefCell;

        let contract = Contract::default();
        let base = observation(Termination::Exit { code: 0 }, "", "");
        let observations = RefCell::new(
            [
                observation(Termination::Exit { code: 1 }, "", ""),
                observation(Termination::Signal { signal: 15 }, "", ""),
            ]
            .into_iter(),
        );
        let trial = compare_scenario(Scenario::MissingHome, &contract, &base, &|_| {
            Ok(observations.borrow_mut().next().unwrap())
        });
        assert_eq!(trial.status, Status::Unstable);
        assert!(!trial.confirmed);
    }

    #[test]
    fn duration_alone_does_not_affect_stability() {
        let exit = Termination::Exit { code: 0 };
        let base = observation(exit, "output", "");
        let mut next = observation(exit, "output", "");
        next.duration_ms = 123_456;
        assert!(differences(&Contract::default(), &base, &next).is_empty());
    }
}
