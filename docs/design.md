# Execution model

Software should work beyond the environment in which it was written. oddexec changes one condition at a time, compares observed behavior, and requires repeat evidence before it reports a violation.

## Run sequence

1. Resolve the user-supplied executable from the caller's directory and environment. Pass the original argument bytes to the executable.
2. Stage the explicitly supplied fixture and stdin input. Create a fresh working copy at the same path for each reference or confirmation trial. Use a different directory name only for a path scenario.
3. Run a baseline and a repeat. Require stable termination and stable values for the streams and artifacts being compared. A reproducible violation in the baseline is itself a failure. An unstable or failing baseline prevents scenario comparisons.
4. Apply a scenario and compare its observations with the baseline. Treat an output change as informational by default. Confirm a contract violation by running the same scenario in a fresh trial.
5. Render a text or JSON report. Write replay recipes only when requested.

The default invariant requires exit code zero. Users can specify a different exit code and require matching streams or artifacts. A timeout and a signal are observed separately from a normal exit. Spawn, preparation, and capture failures are harness errors.

## Boundaries

The runner launches a Linux process group per trial and bounds capture. The engine owns baseline stability, comparison, confirmation, and the overall exit status. The CLI owns request validation and formatting. Replay binds a single confirmed violation to local input paths, input fingerprints, and the original settings. The replay run makes fresh observations under the current environment.

Use trusted commands and disposable data. The process runs with the caller's privileges. Fixture copies isolate ordinary working-directory changes between trials. Processes can still access networks, write elsewhere, and move outside their initial process group.

## References

- [Rust process builder](https://doc.rust-lang.org/std/process/struct.Command.html)
- [Rust Unix process groups](https://doc.rust-lang.org/std/os/unix/process/trait.CommandExt.html)
- [Temporary file and directory lifecycle](https://docs.rs/tempfile/)
- [Command Line Interface Guidelines](https://clig.dev/)
