# Scenarios

`oddexec list` prints the current catalog. `oddexec explain ID` prints the exact change and prerequisites.

The baseline and `repeat-baseline` always run before environmental changes, including with `--only`. A baseline launch or preparation error can prevent the repeat. The default plan includes scenarios whose prerequisites are met and whose condition changes. For example, it omits `stdin-eof` when no bytes are staged and `no-color` when `NO_COLOR` is already enabled. An explicit `--only` selection or replay reports `SKIP` when the scenario cannot exercise its condition. Selecting `repeat-baseline` alone runs only the reference pair.

| ID | Changed condition | Prerequisite |
| --- | --- | --- |
| `repeat-baseline` | Repeats the reference conditions and compares observations. | Always planned |
| `path-spaces` | Names the fixture working directory `work space`. | `--fixture DIR` |
| `path-unicode` | Names the fixture working directory `work-zażółć-東京`. | `--fixture DIR` |
| `empty-home` | Sets `HOME` to a fresh empty directory. | None |
| `missing-home` | Removes `HOME`. | Caller has a `HOME` variable |
| `clean-tmp` | Points `TMPDIR`, `TMP`, and `TEMP` at one fresh empty directory. | None |
| `stdin-eof` | Replaces stdin input with immediate EOF from `/dev/null`. | Nonempty `--stdin FILE` |
| `locale-c` | Sets `LC_ALL=C`. | Caller does not already set `LC_ALL=C` |
| `timezone` | Sets `TZ=UTC+12`, a portable POSIX offset 12 hours west of UTC. | Caller does not already set `TZ=UTC+12` |
| `no-color` | Sets `NO_COLOR=1`. | Caller has no nonempty `NO_COLOR` |
| `minimal-env` | Keeps `PATH`, `HOME`, `PWD`, `LANG`, `LANGUAGE`, `LC_*`, `TZ`, `TMPDIR`, `TMP`, and `TEMP`. | At least one variable is removed |

## Fixtures and command paths

Use relative target arguments for files in a fixture. The executable path is resolved relative to the original directory or through the caller's `PATH` before the first run. Subsequent executable lookups by the target still depend on its own environment and working directory. Pass an absolute path to a script if an interpreter runs it from inside a relocated fixture.

Path variants change the final directory component while keeping the staging parent fixed. The temporary parent may itself contain spaces or Unicode. When a fixture is active and the caller set `PWD`, the target's `PWD` follows the working directory.

## Input and environment

Use `--stdin FILE` for deterministic input from a regular file of up to 8 MiB. Baseline input is a seekable copy of the bytes. With no bytes configured, stdin reads EOF in all trials, so an explicit `stdin-eof` request is skipped.

`empty-home` and `missing-home` change `HOME`. Programs may still use account lookup or configuration variables such as `XDG_CONFIG_HOME`. `clean-tmp` affects programs that use the declared temporary-directory variables. `minimal-env` tests a group of environment variables in one experiment. Use follow-up tests to identify an individual dependency.

The stdout and stderr of the target are always pipes. Tools may vary behavior based on a terminal, environment conventions, or other settings. `no-color`, `locale-c`, and `timezone` are useful when applications consult those variables.
