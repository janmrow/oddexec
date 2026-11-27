# oddexec

**Same command. Different conditions.**

A CLI can pass its tests and still depend on a particular home directory, locale, or working-directory name. oddexec runs the same trusted command under controlled changes and reports which conditions affect its behavior. It works locally with executables from any language.

## Install

The supported binary target for 0.1 is Linux x86-64 with glibc. From a checkout, use Rust 1.85 or later and a native C toolchain to install it.

```sh
cargo install --locked --path .
oddexec --version
```

Use `scripts/package.sh` to build a binary archive and SHA-256 checksum under `dist/`. The CI workflow also assembles a downloadable archive on Ubuntu 24.04. See [distribution](docs/distribution.md) for verification and installation.

## Run a check

```sh
oddexec check -- mytool --version
oddexec check --fixture fixtures -- mytool convert input.json
oddexec check --stdin input.txt --only stdin-eof -- mytool validate
```

The `--` delimiter marks the executable and its literal arguments. Supply a small fixture for commands that read or write working-directory files. oddexec copies the fixture before each trial. Without a fixture, trials share your current directory.

Require exact stdout or generated files when their contents should stay stable.

```sh
oddexec check --expect stdout=same -- mytool calculate 42
oddexec check --fixture fixtures --artifact output.json --expect artifacts=same \
  -- mytool convert input.json
```

Use trusted commands and test data. oddexec runs the command multiple times with your privileges and inherited environment. It provides [working-copy isolation](docs/limitations.md) for fixture files. Targets can still access external files and networks.

## Try a known defect

From this checkout, run the path example. The script exits with code 7 in a working directory named `work space`, and oddexec confirms the failure on a fresh copy.

```sh
cases=$(mktemp -d)
oddexec check --fixture examples/path-bug/fixture --only path-spaces,path-unicode \
  --save-cases "$cases" -- /bin/sh "$PWD/examples/path-bug/check-input.sh"
oddexec replay "$cases/path-spaces.json"
```

Both commands return 1 for the confirmed violation. See [more runnable examples](examples/README.md).

## Read the results

| Result | Meaning |
| --- | --- |
| PASS | The trial preserved the contract. |
| FAIL | A violation recurred in a separate trial. |
| DIFF | An observation changed outside the required contract. |
| UNSTABLE | The reference changed or a violation failed confirmation. |
| SKIP | The scenario could not exercise its condition. |
| ERROR | oddexec could not complete the experiment or write requested evidence. |

The default contract requires exit code zero. Standard output and error are compared for informational differences. Use `--ignore stdout,stderr` for streams that legitimately vary between reference trials and `--show-output` to include escaped, bounded previews. Use `oddexec list` and `oddexec explain ID` to discover scenarios and prerequisites.

The default plan runs applicable scenarios. An explicitly selected scenario that cannot change the condition yields `SKIP` and an incomplete result.

| Exit code | CI meaning |
| --- | --- |
| `0` | All required observations passed. Informational differences may be present. |
| `1` | A violation was confirmed. |
| `2` | A tool, configuration, or evidence-writing error occurred. |
| `3` | The result was incomplete, unstable, or different from the saved violation during replay. |

For automation, pass `--format json` to `check` or `replay` and consume the [versioned report](docs/reports.md). Recipes are opt-in local files that can contain sensitive command arguments. Replay only recipes you trust.

## Project documentation

- [Execution model](docs/design.md), [scenarios](docs/scenarios.md), and [limits](docs/limitations.md)
- [Reports and replay](docs/reports.md) and [distribution](docs/distribution.md)
- [Contributing](CONTRIBUTING.md), [security](SECURITY.md), [changelog](CHANGELOG.md), and [roadmap](docs/roadmap.md)

Licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
