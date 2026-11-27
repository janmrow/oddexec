use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use rustix::fs::{self as unix_fs, Access, Mode, OFlags};
use rustix::io::Errno;
use tempfile::TempDir;
use walkdir::WalkDir;

use crate::error::{Error, IoContext, Result};
use crate::model::{Artifact, Experiment, Fingerprint};
use crate::scenarios::{Environment, Scenario};

const MAX_STDIN_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;
const READ_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

pub struct Workspace {
    _temporary: TempDir,
    root: PathBuf,
    snapshot: Option<PathBuf>,
    input: Vec<u8>,
    identities: InputIdentities,
}

#[derive(Debug, Default, serde::Deserialize, Eq, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputIdentities {
    pub fixture: Option<String>,
    pub stdin: Option<String>,
}

pub struct Trial {
    pub cwd: PathBuf,
    pub env: Environment,
    pub stdin: Stdio,
    pub artifacts: Option<File>,
}

impl Workspace {
    pub fn new(spec: &Experiment) -> Result<Self> {
        let root = temporary_root()?;
        let root_path = fs::canonicalize(root.path()).at("resolve workspace", root.path())?;
        let mut identities = InputIdentities::default();
        let snapshot = spec.fixture.as_ref().map(|source| {
            let source = fs::canonicalize(source).at("resolve fixture", source)?;
            if root_path.starts_with(&source) {
                return Err(Error::Invalid(
                    "fixture contains the temporary workspace; choose a narrower fixture or set TMPDIR outside it".into(),
                ));
            }
            let snapshot = root_path.join("fixture");
            let mut digest = blake3::Hasher::new();
            copy_tree(&source, &snapshot, Some(&mut digest))?;
            identities.fixture = Some(digest.finalize().to_hex().to_string());
            Ok(snapshot)
        }).transpose()?;
        let input = match &spec.stdin {
            Some(path) => {
                let file = open_regular(path)?;
                let mut bytes = Vec::new();
                file.take(MAX_STDIN_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .at("read stdin input", path)?;
                if bytes.len() as u64 > MAX_STDIN_BYTES {
                    return Err(Error::Invalid("stdin input exceeds 8 MiB".into()));
                }
                identities.stdin = Some(blake3::hash(&bytes).to_hex().to_string());
                bytes
            }
            None => Vec::new(),
        };
        Ok(Self {
            _temporary: root,
            root: root_path,
            snapshot,
            input,
            identities,
        })
    }

    pub fn input(&self) -> &[u8] {
        &self.input
    }

    pub fn identities(&self) -> &InputIdentities {
        &self.identities
    }

    pub fn prepare(
        &self,
        spec: &Experiment,
        env: &Environment,
        scenario: Scenario,
    ) -> Result<Trial> {
        // A consistent absolute path keeps path-sensitive output stable across matching trials.
        let trial_root = self.root.join("trial");
        fs::create_dir(&trial_root).at("create trial directory", &trial_root)?;
        let mut env = env.clone();
        let cwd = match &self.snapshot {
            Some(snapshot) => {
                let work = trial_root.join(scenario.work_name());
                copy_tree(snapshot, &work, None)?;
                if let Some(pwd) = env.get_mut(OsStr::new("PWD")) {
                    *pwd = work.as_os_str().into();
                }
                work
            }
            None => spec.cwd.clone(),
        };
        let artifacts = if spec.artifacts.is_empty() {
            None
        } else {
            Some(
                unix_fs::open(&cwd, READ_FLAGS | OFlags::DIRECTORY, Mode::empty())
                    .at("open artifact root", &cwd)?
                    .into(),
            )
        };
        scenario.apply(&mut env, &trial_root)?;
        let stdin = if self.input.is_empty() || scenario == Scenario::StdinEof {
            Stdio::null()
        } else {
            stdin_file(&trial_root, &self.input)?.into()
        };
        Ok(Trial {
            cwd,
            env,
            stdin,
            artifacts,
        })
    }

    pub fn clean(&self) -> Result<()> {
        let trial_root = self.root.join("trial");
        match fs::remove_dir_all(&trial_root) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).at("remove trial directory", &trial_root),
        }
    }
}

fn temporary_root() -> Result<TempDir> {
    let preferred = std::env::temp_dir();
    let fallback = Path::new("/tmp");
    let mut builder = tempfile::Builder::new();
    builder.prefix("oddexec-");
    match builder.tempdir_in(&preferred) {
        Ok(root) => Ok(root),
        Err(error) if preferred == fallback => {
            Err(error).at("create temporary workspace in", fallback)
        }
        Err(error) => builder.tempdir_in(fallback).context(format!(
            "create temporary workspace in {fallback:?} after {preferred:?} failed ({error})"
        )),
    }
}

pub fn resolve_program(program: &OsStr, cwd: &Path, env: &Environment) -> Result<PathBuf> {
    let path = Path::new(program);
    if program.is_empty() {
        return Err(Error::Invalid("executable name is empty".into()));
    }
    if program.as_encoded_bytes().contains(&b'/') {
        return Ok(cwd.join(path));
    }
    // Keep the chosen name, including symlinks, for multicall binaries and launchers.
    let search = env
        .get(OsStr::new("PATH"))
        .cloned()
        .unwrap_or_else(|| OsString::from("/bin:/usr/bin"));
    let mut denied = None;
    for dir in std::env::split_paths(&search) {
        let candidate = cwd.join(dir).join(path);
        if candidate.is_file() {
            if unix_fs::access(&candidate, Access::EXEC_OK).is_ok() {
                return Ok(candidate);
            }
            denied = Some(candidate);
        }
    }
    denied.ok_or_else(|| Error::Invalid(format!("executable {program:?} not found on PATH")))
}

pub fn open_regular(path: &Path) -> Result<File> {
    let file = unix_fs::open(path, READ_FLAGS, Mode::empty()).at("open input file", path)?;
    let file = File::from(file);
    if !file
        .metadata()
        .at("read input metadata for", path)?
        .is_file()
    {
        return Err(Error::Invalid(format!(
            "expected a regular input file at {path:?}"
        )));
    }
    Ok(file)
}

fn copy_tree(
    source: &Path,
    destination: &Path,
    mut digest: Option<&mut blake3::Hasher>,
) -> Result<()> {
    if !source.is_dir() {
        return Err(Error::Invalid(format!(
            "fixture {source:?} is not a directory"
        )));
    }
    let entries = WalkDir::new(source).sort_by_file_name().max_open(32);
    for entry in entries {
        let entry =
            entry.map_err(|error| Error::Invalid(format!("read fixture {source:?}: {error}")))?;
        let relative = entry
            .path()
            .strip_prefix(source)
            .expect("fixture walker stays under its root");
        let target = destination.join(relative);
        let mode = entry
            .metadata()
            .map_err(|error| {
                Error::Invalid(format!("read fixture mode for {:?}: {error}", entry.path()))
            })?
            .permissions()
            .mode()
            & 0o777;
        let kind = entry.file_type();
        let mode = if kind.is_dir() { mode | 0o700 } else { mode };
        if let Some(digest) = digest.as_deref_mut() {
            let name = relative.as_os_str().as_encoded_bytes();
            digest.update(&[u8::from(kind.is_dir())]);
            digest.update(&(name.len() as u64).to_le_bytes());
            digest.update(name);
            digest.update(&mode.to_le_bytes());
        }
        if kind.is_dir() {
            fs::create_dir(&target).at("create fixture directory", &target)?;
        } else if kind.is_file() {
            let mut input = open_regular(entry.path())?;
            let mut output = File::create_new(&target).at("create fixture file", &target)?;
            io::copy(&mut input, &mut output).at("copy fixture file to", &target)?;
            drop(output);
            if let Some(digest) = digest.as_deref_mut() {
                let mut copy = File::open(&target).at("read staged fixture file", &target)?;
                let mut contents = blake3::Hasher::new();
                let size =
                    io::copy(&mut copy, &mut contents).at("fingerprint fixture file", &target)?;
                digest.update(&size.to_le_bytes());
                digest.update(contents.finalize().as_bytes());
            }
        } else {
            return Err(Error::Invalid(format!(
                "fixture entry {:?} must be a regular file or directory",
                entry.path()
            )));
        }
        fs::set_permissions(&target, Permissions::from_mode(mode))
            .at("set fixture permissions on", &target)?;
    }
    Ok(())
}

pub fn artifact_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut clean = Vec::new();
    for path in paths {
        let components: Vec<_> = path.components().collect();
        if components.is_empty()
            || components
                .iter()
                .any(|part| !matches!(part, Component::Normal(_)))
            || path.to_str().is_none()
            || path.as_os_str().as_encoded_bytes().contains(&0)
        {
            return Err(Error::Invalid(format!(
                "artifact path {path:?} must be a relative UTF-8 file path within the fixture"
            )));
        }
        let path: PathBuf = components.iter().collect();
        if clean.contains(&path) {
            return Err(Error::Invalid(format!("duplicate artifact path {path:?}")));
        }
        clean.push(path);
    }
    Ok(clean)
}

pub fn observe_artifacts(root: Option<&File>, paths: &[PathBuf]) -> Result<Vec<Artifact>> {
    let Some(root) = root else {
        return Ok(Vec::new());
    };
    paths
        .iter()
        .map(|path| {
            Ok(Artifact {
                path: path.to_str().expect("validated artifact path").into(),
                file: fingerprint_artifact(root, path)?,
            })
        })
        .collect()
}

fn fingerprint_artifact(root: &File, path: &Path) -> Result<Option<Fingerprint>> {
    let mut fd = rustix::io::dup(root).context("duplicate artifact root")?;
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        let flags = if parts.peek().is_some() {
            READ_FLAGS | OFlags::DIRECTORY
        } else {
            READ_FLAGS
        };
        match unix_fs::openat(&fd, part.as_os_str(), flags, Mode::empty()) {
            Ok(next) => fd = next,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error).at("open artifact", path),
        }
    }
    let file = File::from(fd);
    let metadata = file.metadata().at("read artifact metadata for", path)?;
    if !metadata.is_file() || metadata.len() > MAX_ARTIFACT_BYTES {
        return Err(Error::Invalid(format!(
            "artifact {path:?} must be a regular file of at most 64 MiB"
        )));
    }
    let mut digest = blake3::Hasher::new();
    let bytes = io::copy(&mut file.take(MAX_ARTIFACT_BYTES + 1), &mut digest)
        .at("fingerprint artifact", path)?;
    if bytes > MAX_ARTIFACT_BYTES {
        return Err(Error::Invalid(format!("artifact {path:?} exceeds 64 MiB")));
    }
    Ok(Some(Fingerprint {
        bytes,
        blake3: digest.finalize().to_hex().to_string(),
    }))
}

fn stdin_file(directory: &Path, input: &[u8]) -> Result<File> {
    use std::io::Seek;

    let mut file = tempfile::tempfile_in(directory).at("create temporary stdin in", directory)?;
    file.write_all(input).context("write temporary stdin")?;
    file.rewind().context("rewind temporary stdin")?;
    Ok(file)
}
