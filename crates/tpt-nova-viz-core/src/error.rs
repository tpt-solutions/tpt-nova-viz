// SPDX-License-Identifier: MIT OR Apache-2.0
use std::fmt;

/// Error type shared by the tpt-nova-viz crates.
#[derive(Debug)]
pub enum VizError {
    /// Underlying I/O failure.
    Io(std::io::Error),
    /// The input data is malformed.
    Format(String),
    /// The input is well formed but uses a feature this build does not implement.
    Unsupported(String),
    /// A caller passed an invalid argument.
    InvalidArgument(String),
    /// A long-running job was cancelled by the caller.
    Cancelled,
    /// An external tool needed for the operation is not available.
    MissingTool(String),
}

pub type VizResult<T> = Result<T, VizError>;

impl fmt::Display for VizError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VizError::Io(e) => write!(f, "I/O error: {e}"),
            VizError::Format(m) => write!(f, "malformed input: {m}"),
            VizError::Unsupported(m) => write!(f, "unsupported: {m}"),
            VizError::InvalidArgument(m) => write!(f, "invalid argument: {m}"),
            VizError::Cancelled => write!(f, "operation cancelled"),
            VizError::MissingTool(m) => write!(f, "required tool not found: {m}"),
        }
    }
}

impl std::error::Error for VizError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            VizError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for VizError {
    fn from(e: std::io::Error) -> Self {
        VizError::Io(e)
    }
}
