use std::fmt;

/// Errors returned by FillJournal importers, declarative mapping validation,
/// and CSV import preview routines.
#[derive(Debug)]
pub enum ImportError {
    Io(std::io::Error),
    FileTooLarge { actual_bytes: u64, max_bytes: u64 },
    EmptyInput,
    InvalidSizeLimit { detail: String },
    InvalidMappingJson { detail: String },
    InvalidMapping { field: &'static str, detail: String },
    MappingNotFound { mapping_id: String },
    CsvHeaderError { detail: String },
    InvalidOption { field: &'static str, detail: String },
    LookupError { detail: String },
}

impl ImportError {
    /// Returns a stable machine-readable error code suitable for versioned IPC.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "IO_ERROR",
            Self::FileTooLarge { .. } => "FILE_TOO_LARGE",
            Self::EmptyInput => "EMPTY_INPUT",
            Self::InvalidSizeLimit { .. } => "INVALID_SIZE_LIMIT",
            Self::InvalidMappingJson { .. } => "INVALID_MAPPING_JSON",
            Self::InvalidMapping { .. } => "INVALID_MAPPING",
            Self::MappingNotFound { .. } => "MAPPING_NOT_FOUND",
            Self::CsvHeaderError { .. } => "CSV_HEADER_ERROR",
            Self::InvalidOption { .. } => "INVALID_PREVIEW_OPTION",
            Self::LookupError { .. } => "LOOKUP_ERROR",
        }
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "import filesystem I/O error: {err}"),
            Self::FileTooLarge {
                actual_bytes,
                max_bytes,
            } => write!(
                f,
                "CSV input size ({actual_bytes} bytes) exceeds the allowed limit of {max_bytes} bytes"
            ),
            Self::EmptyInput => write!(f, "CSV input is empty"),
            Self::InvalidSizeLimit { detail } => {
                write!(f, "invalid CSV file size limit: {detail}")
            }
            Self::InvalidMappingJson { detail } => {
                write!(f, "invalid declarative JSON column mapping: {detail}")
            }
            Self::InvalidMapping { field, detail } => {
                write!(f, "invalid mapping field '{field}': {detail}")
            }
            Self::MappingNotFound { mapping_id } => {
                write!(f, "import mapping '{mapping_id}' was not found")
            }
            Self::CsvHeaderError { detail } => {
                write!(f, "CSV header error: {detail}")
            }
            Self::InvalidOption { field, detail } => {
                write!(f, "invalid preview option '{field}': {detail}")
            }
            Self::LookupError { detail } => {
                write!(f, "read-only journal lookup failed: {detail}")
            }
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ImportError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}
