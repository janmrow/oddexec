# Controlled examples

Run these examples from the repository root after installing oddexec. Each example demonstrates a distinct report outcome.

## Working-directory assumption

```sh
oddexec check --fixture examples/path-bug/fixture --only path-spaces,path-unicode \
  -- /bin/sh "$PWD/examples/path-bug/check-input.sh"
```

Expect a confirmed `FAIL` for `path-spaces` and exit 1.

## Home-directory dependency

```sh
example_home=$(mktemp -d)
printf '%s\n' 'example setting' > "$example_home/oddexec-example.conf"
HOME="$example_home" oddexec check --only empty-home,missing-home \
  -- /bin/sh "$PWD/examples/home-bug/read-setting.sh"
rm -r -- "$example_home"
```

Expect a confirmed `FAIL` for both variants and exit 1 from oddexec.

## Changing reference output

```sh
oddexec check --only empty-home -- /bin/sh "$PWD/examples/unstable-output/print-process.sh"
oddexec check --only empty-home --ignore stdout -- /bin/sh "$PWD/examples/unstable-output/print-process.sh"
```

The reference shows a different process ID on each run. Expect exit 3 with stdout comparison enabled and 0 after removing it from comparisons.
