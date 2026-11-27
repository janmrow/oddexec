use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;

use clap::ValueEnum;

use crate::model::{Observation, ReplayOutcome, Report, Status, TrialResult};
use crate::runner::escaped_bytes;

#[derive(Clone, Copy, Default, ValueEnum)]
pub enum Format {
    #[default]
    Text,
    Json,
}

pub fn write(mut output: impl Write, format: Format, report: &Report) -> io::Result<()> {
    match format {
        Format::Text => text(&mut output, report)?,
        Format::Json => {
            serde_json::to_writer_pretty(&mut output, report)?;
            writeln!(output)?;
        }
    }
    output.flush()
}

fn text(out: &mut impl Write, report: &Report) -> io::Result<()> {
    let trials = std::iter::once(&report.baseline).chain(&report.scenarios);
    let mut counts = [0; 6];
    for trial in trials {
        let index = match trial.status {
            Status::Pass => 0,
            Status::Fail => 1,
            Status::Diff => 2,
            Status::Unstable => 3,
            Status::Skip => 4,
            Status::Error => 5,
        };
        counts[index] += 1;
        row(out, trial)?;
    }
    for error in &report.errors {
        writeln!(out, "ERROR  {}", escaped_bytes(error.as_bytes()))?;
    }
    let breakdown = counts
        .into_iter()
        .zip([
            "passed", "failed", "changed", "unstable", "skipped", "errors",
        ])
        .filter(|(count, _)| *count > 0)
        .map(|(count, name)| format!("{count} {name}"))
        .collect::<Vec<_>>();
    writeln!(out, "\n{}  {}", report.status.label(), breakdown.join(", "))?;
    if let Some(outcome) = report.replay {
        let message = match outcome {
            ReplayOutcome::Reproduced => "Saved violation reproduced and confirmed.",
            ReplayOutcome::NotReproduced => "Saved violation did not recur.",
            ReplayOutcome::DifferentViolation => "A different violation was confirmed.",
            ReplayOutcome::Inconclusive => "Replay was inconclusive.",
        };
        writeln!(out, "{message}")?;
    }
    let text_paths = report.cases.iter().map(OsStr::new);
    let native_paths = report
        .cases_unix_bytes
        .iter()
        .map(|path| OsStr::from_bytes(path));
    for path in text_paths.chain(native_paths) {
        writeln!(
            out,
            "Saved replay recipe {path:?}. Run oddexec replay RECIPE with this path."
        )?;
    }
    Ok(())
}

fn row(out: &mut impl Write, trial: &TrialResult) -> io::Result<()> {
    write!(out, "{:<16}  {:<8}", trial.id.id(), trial.status.label())?;
    if let Some(detail) = &trial.detail {
        write!(out, "  {}", escaped_bytes(detail.as_bytes()))?;
    } else if let Some(observation) = &trial.observation {
        write!(out, "  {}", observation.termination)?;
    }
    if let Some(observation) = &trial.observation {
        write!(out, " ({} ms)", observation.duration_ms)?;
    }
    if trial.confirmed {
        write!(out, "  [confirmed]")?;
    }
    writeln!(out)?;
    if let Some(observation) = &trial.observation {
        previews(out, observation, "")?;
    }
    if let Some(observation) = &trial.confirmation {
        previews(out, observation, "confirmation ")?;
    }
    Ok(())
}

fn previews(out: &mut impl Write, observation: &Observation, prefix: &str) -> io::Result<()> {
    for (name, stream) in [
        ("stdout", &observation.stdout),
        ("stderr", &observation.stderr),
    ] {
        if let Some(preview) = stream.preview.as_deref().filter(|text| !text.is_empty()) {
            let suffix = if stream.truncated { " [truncated]" } else { "" };
            writeln!(
                out,
                "  {prefix}{name} ({} bytes){suffix} {preview}",
                stream.fingerprint.bytes
            )?;
        }
    }
    Ok(())
}
