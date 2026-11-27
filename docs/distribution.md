# Binary distribution

The supported distribution target is `x86_64-unknown-linux-gnu`. The CI package job uses Ubuntu 24.04 and its glibc 2.39. Local builds use the build host's system libraries. Build on the oldest distribution you need to support or use a suitable sysroot.

```sh
scripts/package.sh
cd dist
sha256sum --check oddexec-0.1.0-x86_64-unknown-linux-gnu.tar.gz.sha256
tar -xzf oddexec-0.1.0-x86_64-unknown-linux-gnu.tar.gz
./oddexec-0.1.0-x86_64-unknown-linux-gnu/oddexec --version
```

The archive contains the executable, documentation, controlled examples, and licensing information. Install the extracted executable somewhere on `PATH` or invoke it by its full path. The checksum checks archive integrity. Use an archive and checksum from a release or workflow run you trust.

The repository workflow builds and uploads the archive as a CI artifact after checks pass on pushes to `main` and manually dispatched runs. Release publishing is a separate maintainer action. Before publishing, verify the intended commit, the binary and checksum, and availability of the package name if publishing to crates.io. The source package can be built and checked locally with `cargo package --locked`.

- [GitHub-hosted Ubuntu 24.04 runner image](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Readme.md)
