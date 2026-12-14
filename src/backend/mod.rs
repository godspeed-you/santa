//! Format backends behind a narrow compiled-in boundary (S-012):
//! parse/verify artifact, validate membership, build metadata.

pub mod apt;
pub mod deb;
pub mod generic;
pub mod rpm;
pub mod rpmmd;

/// A file produced for a publication, relative to the channel root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFile {
    pub path: String,
    pub bytes: Vec<u8>,
    /// Content-addressed / never rewritten under the same path. Immutable
    /// paths are retained across generations for older metadata.
    pub immutable: bool,
}

impl GeneratedFile {
    pub fn immutable(path: impl Into<String>, bytes: Vec<u8>) -> Self {
        GeneratedFile {
            path: path.into(),
            bytes,
            immutable: true,
        }
    }
    pub fn mutable(path: impl Into<String>, bytes: Vec<u8>) -> Self {
        GeneratedFile {
            path: path.into(),
            bytes,
            immutable: false,
        }
    }
}

/// Repository format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Apt,
    Rpm,
    Generic,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Apt => "apt",
            Format::Rpm => "rpm",
            Format::Generic => "generic",
        }
    }
    pub fn parse(s: &str) -> crate::error::Result<Self> {
        match s {
            "apt" | "deb" => Ok(Format::Apt),
            "rpm" => Ok(Format::Rpm),
            "generic" => Ok(Format::Generic),
            _ => Err(crate::error::Error::invalid(
                "invalid_format",
                "format must be apt, rpm or generic",
            )),
        }
    }
    /// Artifact format name used on import.
    pub fn artifact_name(self) -> &'static str {
        match self {
            Format::Apt => "deb",
            Format::Rpm => "rpm",
            Format::Generic => "generic",
        }
    }
}
