# Report and replay format

`oddexec check --format json` and `oddexec replay --format json` write one JSON object to stdout once CLI parsing succeeds. Usage errors from argument parsing go to stderr. The command exit code matches `exit_code` if the report is written successfully.

## Report version 1

| Field | Contents |
| --- | --- |
| `schema_version` | String `"1"` |
| `status` | Aggregate verdict |
| `exit_code` | Suggested CI result as an integer |
| `contract` | Required `exit` and comparison modes for `stdout`, `stderr`, and `artifacts` |
| `baseline` | Reference trial record |
| `scenarios` | Trial records in execution order, starting with `repeat-baseline` when reference execution was reached |
| `replay` | Optional replay outcome |
| `cases` | Optional list of successfully written UTF-8 recipe paths |
| `cases_unix_bytes` | Optional list of successfully written non-UTF-8 recipe paths, each as an array of Linux path bytes from 0 through 255 |
| `errors` | Optional errors outside individual trials, such as a recipe write failure |

Comparison modes are `observe`, `same`, and `ignore`. An ignored stream still has observations and can be previewed. It is excluded from both baseline stability and scenario comparisons.

A trial record has an `id`, a `status`, and a boolean `confirmed`. Optional fields are `reason` for a stable machine-readable code, `detail` for human diagnostics, `observation`, `confirmation`, `changed` for observable IDs, and `violation` for the confirmed signature. The repeat trial supplies the second observation when the baseline violates the expected exit. A baseline row describes its first observation. Check the repeat and aggregate verdict before deciding that the reference is usable.

An observation has `termination`, `duration_ms`, `stdout`, `stderr`, and optional `artifacts`. Termination is one of `{"kind":"exit","code":0}`, `{"kind":"signal","signal":15}`, or `{"kind":"timeout"}`. A stream has `bytes`, lowercase hex `blake3`, and `truncated`, which indicates whether its length exceeded the configured retention cap. `preview` appears with `--show-output`. Previews retain up to 65,536 source bytes per stream by default and escape control characters and invalid UTF-8. `--output-limit 0` retains no preview bytes. An artifact has `path` and `file`. The `file` field is `null` for an absent file, or has `bytes` and `blake3` for a present file.

`changed` may include `termination`, `stdout`, `stderr`, and `artifacts`. A `violation` records an unexpected `termination` when applicable and a `changed` array containing the violated equality requirements. Confirmation requires the same unexpected termination and the same set of required comparisons to fail. For stream and file equality, it's the violated requirement that must recur. The differing bytes may vary between the first and confirmation trial.

Trial and report statuses are `pass`, `fail`, `diff`, `unstable`, `skip`, and `error`. For `check`, precedence is error (2), confirmed failure (1), unstable or skipped (3), then diff or pass (0). Check trial records for an independently confirmed violation when a separate harness error takes precedence.

### Machine-readable reasons

| Reason | Description |
| --- | --- |
| `exit_expectation_violated` | A different exit code, signal, or timeout was confirmed. |
| `invariant_violated` | At least one equality requirement was confirmed to fail. |
| `observations_changed` | Advisory observations changed. |
| `baseline_changed` | Reference observations disagreed. |
| `baseline_unavailable` | A prior reference result prevented the trial. |
| `violation_not_confirmed` | The confirmation disagreed with the initial violation. |
| `prerequisite_missing` | The selected scenario lacked a necessary input. |
| `condition_already_present` | The proposed condition was already in effect. |
| `tool_error` | Launch, preparation, capture, configuration, or observation failed. |

Readers should accept additional fields and avoid parsing human diagnostics.

Read both case path fields when automating replay for arbitrary Linux paths. Pass the raw bytes from `cases_unix_bytes` directly as a path argument. Relative paths in either field are relative to the directory that ran `check`.

## Replay version 1

`--save-cases DIR` writes a private JSON recipe for each confirmed violation. Save outside any source fixture. Files use `SCENARIO.json` names. The tool creates the directory when a case is available and refuses to overwrite existing recipes.

A recipe records one scenario, the resolved executable, literal arguments, absolute working paths, configured artifact paths, contract, timeout, output retention limit, input fingerprints, and the confirmed violation signature. It does not store stdout, stderr, fixture contents, or the inherited environment. Non-UTF-8 Linux command arguments and paths serialize as an object containing a `unix_bytes` array. Version 1 recipes are local to the referenced paths.

`oddexec replay RECIPE` stages the current fixture and stdin and refuses to run if their fingerprints changed. The executable contents and ambient environment can change between check and replay. Replay runs a new reference pair and the saved scenario, or just the reference pair for a baseline violation.

| Replay outcome | Exit | Meaning |
| --- | --- | --- |
| `reproduced` | 1 | The saved signature was observed and confirmed again. |
| `not_reproduced` | 0 | The selected experiment ran without violating its contract. |
| `different_violation` | 3 | Another signature was confirmed. |
| `inconclusive` | 2 or 3 | A setup error, unavailable baseline, skipped trial, or unstable observation prevented a verdict. |
