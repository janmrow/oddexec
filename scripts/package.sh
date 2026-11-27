#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
target=x86_64-unknown-linux-gnu
build_dir=${CARGO_TARGET_DIR:-target}
cargo build --locked --release --target "$target" --target-dir "$build_dir"
binary="$build_dir/$target/release/oddexec"
read -r program version < <("$binary" --version)
name="$program-$version-$target"

mkdir -p dist
staging=$(mktemp -d -- dist/.oddexec-package.XXXXXXXX)
trap 'rm -rf -- "$staging"' EXIT
mkdir "$staging/$name"
install -m 755 -- "$binary" "$staging/$name/oddexec"
install -m 644 -- README.md CHANGELOG.md CONTRIBUTING.md SECURITY.md \
    LICENSE-MIT LICENSE-APACHE "$staging/$name/"
cp -R -- docs examples "$staging/$name/"
"$staging/$name/oddexec" check --only repeat-baseline -- /usr/bin/true
(
    cd -- "$staging"
    tar -czf "$name.tar.gz" -- "$name"
    sha256sum -- "$name.tar.gz" > "$name.tar.gz.sha256"
    sha256sum --check "$name.tar.gz.sha256"
)
mv -- "$staging/$name.tar.gz" "$staging/$name.tar.gz.sha256" dist/
printf 'Package: dist/%s.tar.gz\n' "$name"
