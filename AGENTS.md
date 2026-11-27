# oddexec

oddexec is a local Rust CLI for observing how trusted commands behave under changed execution conditions. Use English for repository content.

## Working in the repository

- Read [the execution model](docs/design.md) before changing the runner, verdicts, or replay format.
- Keep the CLI, experiment engine, and OS process handling separate. Prefer one crate and synchronous execution.
- Build and verify on native Linux. The initial distribution target is x86-64 with glibc.
- Keep the checked-in lockfile current. Use `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked`.
- Add coverage for changes to scenario isolation, verdict semantics, or public CLI and JSON behavior.
- Use small, trusted, deterministic fixtures. Preserve cases that exercise nondeterminism, timeouts, and tool errors.
- Keep local notes, replay recipes, and generated binaries out of commits. Publish artifacts only when requested.

## Contracts

- Run the supplied executable directly and preserve argument boundaries.
- Require opt-in fixture copying and regenerate the working copy for every trial.
- Require a usable, stable baseline before attributing a difference to a scenario.
- Confirm a contract violation in another trial before reporting a failure.
- Keep output capture bounded. Store sensitive evidence only on explicit request.
- Document observable CLI, report, or scenario changes alongside the implementation.
