# Contributing

Develop on Linux with Rust 1.85 or later, a C compiler, and the usual GNU/Linux utilities. The integration suite uses `/bin/sh`, core utilities, and util-linux `setsid`.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo package --locked
scripts/package.sh
```

If a new scenario changes several settings to express one condition, document each setting and the scenario's prerequisites. New behaviors involving the target process, a verdict, or a recipe should include a regression test through the relevant entry point. Tests should use temporary data and deliberate control cases. Include any effect on CLI or JSON consumers in the documentation.

When reporting a problem, include the oddexec version, Linux distribution, command shape, selected scenarios, exit code, and a minimal fixture when possible. Review reports for paths and sensitive values before sharing them.
