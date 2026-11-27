use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::{Experiment, Reason};

pub type Environment = BTreeMap<OsString, OsString>;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    Baseline,
    RepeatBaseline,
    PathSpaces,
    PathUnicode,
    EmptyHome,
    MissingHome,
    CleanTmp,
    StdinEof,
    LocaleC,
    Timezone,
    NoColor,
    MinimalEnv,
}

pub struct Description {
    pub id: &'static str,
    pub purpose: &'static str,
    pub change: &'static str,
    pub requirement: &'static str,
    pub limitation: &'static str,
}

impl Scenario {
    pub const ALL: [Self; 11] = [
        Self::RepeatBaseline,
        Self::PathSpaces,
        Self::PathUnicode,
        Self::EmptyHome,
        Self::MissingHome,
        Self::CleanTmp,
        Self::StdinEof,
        Self::LocaleC,
        Self::Timezone,
        Self::NoColor,
        Self::MinimalEnv,
    ];

    pub fn parse(id: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|scenario| scenario.id() == id)
            .ok_or_else(|| Error::Invalid(format!("unknown scenario {id:?}; run oddexec list")))
    }

    pub fn id(self) -> &'static str {
        self.description().id
    }

    pub fn description(self) -> Description {
        let (id, purpose, change, requirement, limitation) = match self {
            Self::Baseline => (
                "baseline",
                "Establish a reference observation.",
                "Run under reference conditions.",
                "None.",
                "Applies to the supplied command and inputs.",
            ),
            Self::RepeatBaseline => (
                "repeat-baseline",
                "Check whether the reference is repeatable.",
                "Run once more under reference conditions.",
                "Always runs.",
                "Two matching samples provide limited evidence of repeatability.",
            ),
            Self::PathSpaces => (
                "path-spaces",
                "Detect assumptions about whitespace in working-directory paths.",
                "Place the fixture in a directory named 'work space'.",
                "--fixture DIR",
                "The executable and argument bytes stay at their original locations and values.",
            ),
            Self::PathUnicode => (
                "path-unicode",
                "Detect assumptions about ASCII-only working-directory paths.",
                "Place the fixture in a directory named 'work-zażółć-東京'.",
                "--fixture DIR",
                "Uses Unicode names on the host filesystem.",
            ),
            Self::EmptyHome => (
                "empty-home",
                "Detect dependencies on home-directory contents.",
                "Point HOME at a fresh empty directory.",
                "None.",
                "Account lookup and explicit configuration paths can still locate user data.",
            ),
            Self::MissingHome => (
                "missing-home",
                "Detect dependencies on HOME being set.",
                "Remove HOME from the child environment.",
                "HOME set in the caller.",
                "Programs can still resolve a home directory through account lookup.",
            ),
            Self::CleanTmp => (
                "clean-tmp",
                "Detect dependencies on existing temporary files and paths.",
                "Point TMPDIR, TMP, and TEMP at one fresh empty directory.",
                "None.",
                "Programs that hard-code temporary paths can bypass these variables.",
            ),
            Self::StdinEof => (
                "stdin-eof",
                "Check whether a command handles EOF before receiving input.",
                "Replace the supplied stdin input with /dev/null.",
                "--stdin FILE with at least one byte",
                "Tests immediate EOF. Interactive input and partial reads require other tests.",
            ),
            Self::LocaleC => (
                "locale-c",
                "Detect dependencies on the caller's locale.",
                "Set LC_ALL=C.",
                "LC_ALL differs from C.",
                "Applies to programs that honor the locale environment.",
            ),
            Self::Timezone => (
                "timezone",
                "Detect dependencies on local-time formatting and conversion.",
                "Set TZ=UTC+12, a POSIX offset 12 hours west of UTC.",
                "TZ differs from UTC+12.",
                "Applies to programs that honor TZ. The system clock remains in use.",
            ),
            Self::NoColor => (
                "no-color",
                "Observe behavior when color is disabled by convention.",
                "Set NO_COLOR=1.",
                "NO_COLOR is unset or empty.",
                "Captured streams are pipes. Some programs already omit color on pipes.",
            ),
            Self::MinimalEnv => (
                "minimal-env",
                "Detect dependencies on ambient environment variables.",
                "Keep PATH, HOME, PWD, LANG, LANGUAGE, LC_*, TZ, TMPDIR, TMP, and TEMP.",
                "At least one inherited variable outside the allowlist.",
                "Removes variables as a group. Identifying the individual dependency takes another experiment.",
            ),
        };
        Description {
            id,
            purpose,
            change,
            requirement,
            limitation,
        }
    }

    pub fn requires_opt_in(self, spec: &Experiment) -> bool {
        match self {
            Self::PathSpaces | Self::PathUnicode => spec.fixture.is_none(),
            Self::StdinEof => spec.stdin.is_none(),
            _ => false,
        }
    }

    pub fn unavailable(
        self,
        spec: &Experiment,
        env: &Environment,
        input: &[u8],
    ) -> Option<(Reason, &'static str)> {
        use Reason::{ConditionAlreadyPresent, PrerequisiteMissing};
        match self {
            Self::PathSpaces | Self::PathUnicode if spec.fixture.is_none() => {
                Some((PrerequisiteMissing, "requires --fixture DIR"))
            }
            Self::StdinEof if input.is_empty() => {
                Some((PrerequisiteMissing, "requires a nonempty --stdin FILE"))
            }
            Self::MissingHome if !env.contains_key(OsStr::new("HOME")) => {
                Some((ConditionAlreadyPresent, "HOME is already absent"))
            }
            Self::LocaleC if already(env, "LC_ALL", "C") => {
                Some((ConditionAlreadyPresent, "LC_ALL is already C"))
            }
            Self::Timezone if already(env, "TZ", "UTC+12") => {
                Some((ConditionAlreadyPresent, "TZ is already UTC+12"))
            }
            Self::NoColor
                if env
                    .get(OsStr::new("NO_COLOR"))
                    .is_some_and(|value| !value.is_empty()) =>
            {
                Some((ConditionAlreadyPresent, "NO_COLOR is already enabled"))
            }
            Self::MinimalEnv if env.keys().all(|key| minimal_key(key)) => Some((
                ConditionAlreadyPresent,
                "the environment already fits the allowlist",
            )),
            _ => None,
        }
    }

    pub fn work_name(self) -> &'static str {
        match self {
            Self::PathSpaces => "work space",
            Self::PathUnicode => "work-zażółć-東京",
            _ => "work",
        }
    }

    pub fn apply(self, env: &mut Environment, trial_root: &Path) -> Result<()> {
        match self {
            Self::EmptyHome => {
                let home = trial_root.join("home");
                std::fs::create_dir(&home).at("create empty home", &home)?;
                env.insert("HOME".into(), home.into_os_string());
            }
            Self::MissingHome => {
                env.remove(OsStr::new("HOME"));
            }
            Self::CleanTmp => {
                let tmp = trial_root.join("tmp");
                std::fs::create_dir(&tmp).at("create clean temporary directory", &tmp)?;
                for key in ["TMPDIR", "TMP", "TEMP"] {
                    env.insert(key.into(), tmp.as_os_str().into());
                }
            }
            Self::LocaleC => {
                env.insert("LC_ALL".into(), "C".into());
            }
            Self::Timezone => {
                env.insert("TZ".into(), "UTC+12".into());
            }
            Self::NoColor => {
                env.insert("NO_COLOR".into(), "1".into());
            }
            Self::MinimalEnv => env.retain(|key, _| minimal_key(key)),
            _ => (),
        }
        Ok(())
    }
}

use crate::error::IoContext;

fn already(env: &Environment, key: &str, value: &str) -> bool {
    env.get(OsStr::new(key))
        .is_some_and(|actual| actual == value)
}

fn minimal_key(key: &OsStr) -> bool {
    matches!(
        key.to_str(),
        Some("PATH" | "HOME" | "PWD" | "LANG" | "LANGUAGE" | "TZ" | "TMPDIR" | "TMP" | "TEMP")
    ) || key.as_encoded_bytes().starts_with(b"LC_")
}
