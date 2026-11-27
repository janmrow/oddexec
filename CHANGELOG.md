# Changelog

## Unreleased

- Fall back to `/tmp` for tool-owned workspace files when the caller's temporary directory is unusable.
- Report saved recipe paths with their original bytes when the paths contain non-UTF-8 filenames.
- Include only applicable scenarios in the default plan. Explicit selections report unmet prerequisites.

## 0.1.0

- Add a Linux CLI with `check`, `list`, `explain`, and `replay`.
- Run isolated fixture copies, two reference trials, and independent confirmation of violations.
- Provide eleven built-in scenarios for paths, environment, stdin, and repeatability.
- Compare process termination, stream fingerprints, and nominated file contents.
- Emit human-readable and version 1 JSON reports. Save private case files on request.
- Provide controlled examples, integration tests, and Linux x86-64 binary packaging.
