use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MANIFEST_SCHEMA_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub schema_version: u32,
    pub tool_version: String,
    pub generated_at: String,
    pub root: PathBuf,
    pub summary: Summary,
    pub assets: Vec<AssetRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub assets: usize,
    pub used: usize,
    pub possibly_used: usize,
    pub unused: usize,
    pub used_bytes: u64,
    pub possibly_used_bytes: u64,
    pub unused_bytes: u64,
    pub total_bytes: u64,
    pub source_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetRecord {
    pub path: PathBuf,
    pub extension: String,
    pub mime: Option<String>,
    pub size_bytes: u64,
    pub modified_unix_ms: Option<u128>,
    pub fingerprint: String,
    pub status: AssetStatus,
    pub references: Vec<Reference>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Used,
    PossiblyUsed,
    Unused,
}

impl AssetStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Used => "used",
            Self::PossiblyUsed => "possibly-used",
            Self::Unused => "unused",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reference {
    pub source: PathBuf,
    pub line: usize,
    pub column: usize,
    pub kind: ReferenceKind,
    pub matched_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice_code: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    Exact,
    StaticExpansion,
    DynamicPattern,
    FilenameOnly,
    ResolutionVariant,
}

impl ReferenceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact reference",
            Self::StaticExpansion => "finite static expansion",
            Self::DynamicPattern => "dynamic pattern",
            Self::FilenameOnly => "filename only",
            Self::ResolutionVariant => "resolution variant",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteReport {
    pub schema_version: u32,
    pub dry_run: bool,
    pub root: PathBuf,
    pub selected: Vec<SelectedAsset>,
    pub selected_bytes: u64,
    pub deleted: Vec<PathBuf>,
    pub freed_bytes: u64,
    pub failures: Vec<DeleteFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectedAsset {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub extension: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteFailure {
    pub path: PathBuf,
    pub reason: String,
}
