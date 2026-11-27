use std::io;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{action}: {source}")]
    Io {
        action: String,
        #[source]
        source: io::Error,
    },
    #[error("interrupted")]
    Interrupted,
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait IoContext<T> {
    fn context(self, action: impl Into<String>) -> Result<T>;
    fn at(self, action: &str, path: &Path) -> Result<T>;
}

impl<T, E: Into<io::Error>> IoContext<T> for std::result::Result<T, E> {
    fn context(self, action: impl Into<String>) -> Result<T> {
        self.map_err(|source| Error::Io {
            action: action.into(),
            source: source.into(),
        })
    }

    fn at(self, action: &str, path: &Path) -> Result<T> {
        self.map_err(|source| Error::Io {
            action: format!("{action} {path:?}"),
            source: source.into(),
        })
    }
}
