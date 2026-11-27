# Operational limits

## Trust and side effects

The target runs as the caller. The temporary workspace isolates ordinary fixture changes. Targets can read credentials, contact the network, write outside the fixture, and start processes. Use disposable inputs and trusted executables, including when running recipes. Review the executable and arguments in a recipe before running it. oddexec itself needs no network access at runtime and sends no telemetry.

Without `--fixture`, every trial starts in the caller's directory and shares any mutations there. Baseline repetition may detect a resulting change, but observing two identical runs cannot rule it out. Fixture copies limit interference within the copied directory. Keep the source stable while oddexec stages it.

The fixture accepts regular files and directories. Entries such as symbolic links, FIFOs, devices, and sockets are rejected. The selected fixture root is resolved before staging. File bytes, paths, and ordinary permissions are copied. Owner access is added to directories for staging and cleanup. Timestamps, original ownership, extended attributes, special permission bits, hard-link relationships, and sparse layout are outside the copy contract. Avoid fixtures that contain the tool's temporary directory. The runner uses separate temporary directories per invocation and best-effort cleanup on exit.

## Process lifecycle

oddexec prefers the system temporary directory selected by `TMPDIR` and falls back to `/tmp` when it cannot create a workspace there. Stdin copies use that workspace. The target still inherits the original `TMPDIR` except in a scenario that changes it.

`--timeout-ms` limits each target run, defaults to 10 seconds, and accepts 1 to 86,400,000 ms. Fixture copying, target launch, OS process teardown, and artifact observations are outside a hard wall-clock bound. The Linux runner kills the process group when the leader exits or the timeout fires and reaps the leader. Interruptions request the same cleanup. Descendants that move to another process group or session can survive. If a pipe stays open after group cleanup, the runner reports a capture error after a short drain period. Forced termination of oddexec itself and uninterruptible kernel I/O can prevent cleanup.

The cap on retained output bytes applies to each stream and each run. oddexec fingerprints all captured bytes, so a change beyond the preview remains observable. High stream throughput can still consume CPU until the timeout. The process can also write large amounts of data to disk. oddexec does not impose target memory, file size, or disk quotas.

## Evidence

Two reference runs and one confirmation provide limited evidence. A different repetition or a missing prerequisite yields an incomplete result. Timing is informational. Standard streams are compared byte-for-byte through length and BLAKE3 fingerprints. There is no normalization of paths, timestamps, encodings, or color escape sequences.

Use `--artifact` for up to 32 relative UTF-8 paths in a fixture. An artifact observation records presence and a content fingerprint for a regular file of at most 64 MiB. Symlinks are rejected while observing paths. File modes, timestamps, deletions relative to the input tree, and writes outside the nominated paths are not compared.

Reports can disclose filesystem paths, fingerprints, and operational details. Use `--show-output` only where escaped output is safe to retain. Case files contain command arguments and local paths. Review both reports and recipes before sharing them.
