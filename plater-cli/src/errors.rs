use std::process::ExitCode;

use anyhow::Error;

/// Runtime exit-code category for non-clap CLI failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExitKind {
    /// Packing or model geometry failure.
    Packing,
    /// User input, config, discovery, or option validation failure.
    Usage,
    /// Output collision or replacement refusal.
    Output,
    /// Filesystem or process-environment failure.
    Environment,
}

impl ExitKind {
    /// Process exit code for this category.
    pub fn exit_code(self) -> ExitCode {
        match self {
            Self::Packing => ExitCode::from(1),
            Self::Usage => ExitCode::from(2),
            Self::Output => ExitCode::from(3),
            Self::Environment => ExitCode::from(4),
        }
    }

    /// Stable machine-readable name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Packing => "packing",
            Self::Usage => "usage",
            Self::Output => "output",
            Self::Environment => "environment",
        }
    }
}

/// CLI error carrying an exit-code classification and a full error chain.
#[derive(Debug)]
pub struct CliError {
    kind: ExitKind,
    source: Error,
}

impl CliError {
    /// Creates a classified CLI error.
    pub fn new(kind: ExitKind, source: Error) -> Self {
        Self { kind, source }
    }

    /// Error category.
    pub fn kind(&self) -> ExitKind {
        self.kind
    }

    /// Process exit code.
    pub fn exit_code(&self) -> ExitCode {
        self.kind.exit_code()
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:#}", self.source)
    }
}

impl std::error::Error for CliError {}

pub type CliResult<T> = Result<T, CliError>;

pub fn usage(error: Error) -> CliError {
    CliError::new(ExitKind::Usage, error)
}

pub fn packing(error: Error) -> CliError {
    CliError::new(ExitKind::Packing, error)
}

pub fn output(error: Error) -> CliError {
    CliError::new(ExitKind::Output, error)
}

pub fn environment(error: Error) -> CliError {
    CliError::new(ExitKind::Environment, error)
}
