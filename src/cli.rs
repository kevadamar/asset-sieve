use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "asset-sieve",
    version,
    about = "Screen and safely remove unused image assets",
    long_about = "A fast, static image-asset scanner for Go, PHP, Angular, React, Svelte, HTML, TypeScript, and JavaScript codebases.\n\nIt inventories images, records every detected usage location, labels dynamic references conservatively, and can safely remove only assets proven unused.",
    after_help = "QUICK START:\n  asset-sieve scan .\n  asset-sieve scan . --no-manifest --format manifest --progress never\n  asset-sieve delete --ext png,webp --min-size 100KB --format json\n\nSAFE CLEANUP WORKFLOW:\n  1. Scan the codebase; a .asset-sieve.json manifest is created (or use --no-manifest).\n  2. Review the dry-run deletion plan.\n  3. Delete only after explicit confirmation: --apply --yes.\n\nFEATURES:\n  • Cross-language static and bounded dynamic-reference screening\n  • Concatenation, finite ternary, and template interpolation detection\n  • File size, extension, MIME, hash, and source locations\n  • used / possibly-used / unused safety status with review advice\n  • Parallel progress bars with elapsed time and ETA\n\nMORE HELP:\n  asset-sieve scan --help\n  asset-sieve delete --help\n  asset-sieve uninstall --help\n"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scan assets, list usage information, and create a JSON manifest
    #[command(
        after_help = "EXAMPLES:\n  asset-sieve scan .\n  asset-sieve scan ./my-app --status unused\n  asset-sieve scan . --asset-dir public --asset-dir src/assets\n  asset-sieve scan . --markdown-report asset-review.md\n  asset-sieve scan . --no-manifest --format manifest --progress never\n  asset-sieve scan . --format json --progress never > assets.json\n\nRESULTS:\n  The table/JSON/manifest listing is written to stdout. The complete manifest is\n  written to .asset-sieve.json by default (unless --no-manifest is set) and is\n  required by `asset-sieve delete`.\n  --markdown-report creates a reviewer-friendly report from the same scan.\n\nSTATUS:\n  used           An exact static reference was found.\n  possibly-used  A dynamic path, glob, or bare filename may reference it; never deletable.\n  unused         No reference of any kind was detected.\n"
    )]
    Scan(ScanArgs),
    /// Preview and permanently remove only assets marked unused
    #[command(
        after_help = "EXAMPLES:\n  asset-sieve delete\n  asset-sieve delete --format json --progress never\n  asset-sieve delete --ext png,webp --min-size 100KB --max-size 5MiB\n  asset-sieve delete --apply --yes --format json --progress never\n\nSAFETY:\n  Delete is a dry-run by default. `--apply --yes` is required for permanent\n  removal. Every selected file is rechecked for path containment, regular-file\n  type, size, and BLAKE3 hash before removal.\n"
    )]
    Delete(DeleteArgs),
    /// Preview or remove this Cargo-installed CLI from the system
    #[command(
        after_help = "EXAMPLES:\n  asset-sieve uninstall\n  asset-sieve uninstall --apply --yes\n\nThis delegates to Cargo and only removes the globally installed `asset-sieve`\nbinary. It never removes the source project or scan manifests.\n"
    )]
    Uninstall(UninstallArgs),
}

#[derive(Debug, Clone, Args)]
pub struct ScanArgs {
    /// Codebase root to inspect
    #[arg(default_value = ".")]
    pub root: PathBuf,

    /// Restrict asset discovery to these paths, relative to ROOT (repeatable)
    #[arg(long = "asset-dir", value_name = "PATH")]
    pub asset_dirs: Vec<PathBuf>,

    /// Treat an arbitrary extension as an image extension (repeatable or comma-separated)
    #[arg(long = "asset-ext", value_delimiter = ',', value_name = "EXT")]
    pub asset_extensions: Vec<String>,

    /// Also search files with this extension for references (repeatable or comma-separated)
    #[arg(long = "source-ext", value_delimiter = ',', value_name = "EXT")]
    pub source_extensions: Vec<String>,

    /// Exclude paths/globs relative to ROOT (repeatable; comma or pipe separated)
    #[arg(long = "exclude", value_name = "GLOB[,GLOB|GLOB]")]
    pub excludes: Vec<String>,

    /// Continue when ROOT has no .gitignore; useful for CI/non-interactive shells
    #[arg(long)]
    pub continue_without_gitignore: bool,

    /// Include hidden files and directories
    #[arg(long)]
    pub hidden: bool,

    /// Follow symbolic links (disabled by default for containment safety)
    #[arg(long)]
    pub follow_links: bool,

    /// Machine-readable manifest path used by the delete command
    #[arg(long, default_value = ".asset-sieve.json", value_name = "FILE")]
    pub manifest: PathBuf,

    /// Do not write a manifest file to disk (conflicts with --manifest)
    #[arg(long, conflicts_with = "manifest")]
    pub no_manifest: bool,

    /// Write a reviewer-friendly Markdown report from this scan
    #[arg(long, value_name = "FILE")]
    pub markdown_report: Option<PathBuf>,

    /// Listing format written to stdout
    #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
    pub format: OutputFormat,

    /// Limit listing output; the manifest always contains all assets
    #[arg(long, value_enum, default_value_t = StatusFilter::All)]
    pub status: StatusFilter,

    /// Progress rendering behavior (progress is always sent to stderr)
    #[arg(long, value_enum, default_value_t = ProgressMode::Auto)]
    pub progress: ProgressMode,
}

#[derive(Debug, Clone, Args)]
pub struct DeleteArgs {
    /// Manifest created by `asset-sieve scan`
    #[arg(long, default_value = ".asset-sieve.json", value_name = "FILE")]
    pub manifest: PathBuf,

    /// Select only assets at least this size (examples: 10KB, 2MiB, 100000)
    #[arg(long, value_parser = parse_size, value_name = "SIZE")]
    pub min_size: Option<u64>,

    /// Select only assets at most this size
    #[arg(long, value_parser = parse_size, value_name = "SIZE")]
    pub max_size: Option<u64>,

    /// Select extensions (repeatable or comma-separated, case-insensitive)
    #[arg(long = "ext", value_delimiter = ',', value_name = "EXT")]
    pub extensions: Vec<String>,

    /// Actually remove selected files; without this flag the command is a dry-run
    #[arg(long)]
    pub apply: bool,

    /// Confirm non-interactive permanent deletion (required with --apply)
    #[arg(long, requires = "apply")]
    pub yes: bool,

    /// Output format written to stdout
    #[arg(long, value_enum, default_value_t = DeleteOutputFormat::Table)]
    pub format: DeleteOutputFormat,

    /// Progress rendering behavior
    #[arg(long, value_enum, default_value_t = ProgressMode::Auto)]
    pub progress: ProgressMode,
}

#[derive(Debug, Clone, Args)]
pub struct UninstallArgs {
    /// Cargo executable to use (useful for a custom Rust toolchain)
    #[arg(long, default_value = "cargo", value_name = "COMMAND")]
    pub cargo: String,

    /// Cargo installation root used when this CLI was installed with `cargo install --root`
    #[arg(long, value_name = "PATH")]
    pub root: Option<PathBuf>,

    /// Execute Cargo uninstall; without this flag the command is a dry-run
    #[arg(long)]
    pub apply: bool,

    /// Confirm non-interactive global uninstall (required with --apply)
    #[arg(long, requires = "apply")]
    pub yes: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum OutputFormat {
    Table,
    Json,
    Manifest,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum DeleteOutputFormat {
    Table,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum StatusFilter {
    All,
    Used,
    PossiblyUsed,
    Unused,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ProgressMode {
    Auto,
    Always,
    Never,
}

pub fn parse_size(raw: &str) -> Result<u64, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("size cannot be empty".into());
    }
    let split = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    let number: f64 = value[..split]
        .parse()
        .map_err(|_| format!("invalid size: {raw}"))?;
    if !number.is_finite() || number < 0.0 {
        return Err(format!("invalid size: {raw}"));
    }
    let suffix = value[split..].trim().to_ascii_lowercase();
    let multiplier = match suffix.as_str() {
        "" | "b" => 1.0,
        "kb" => 1_000.0,
        "mb" => 1_000_000.0,
        "gb" => 1_000_000_000.0,
        "kib" => 1_024.0,
        "mib" => 1_048_576.0,
        "gib" => 1_073_741_824.0,
        _ => {
            return Err(format!(
                "unsupported size suffix `{suffix}`; use B, KB, MB, GB, KiB, MiB, or GiB"
            ))
        }
    };
    let bytes = number * multiplier;
    if bytes > u64::MAX as f64 {
        return Err("size is too large".into());
    }
    Ok(bytes.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn root_help_explains_the_workflow() {
        let mut command = Cli::command();
        let help = command.render_long_help().to_string();
        assert!(help.contains("SAFE CLEANUP WORKFLOW"));
        assert!(help.contains("asset-sieve scan --help"));
        assert!(help.contains("possibly-used"));
        assert!(help.contains("--no-manifest"));
        assert!(help.contains("--format manifest"));
    }

    #[test]
    fn subcommand_help_includes_agent_flags() {
        let mut command = Cli::command();
        let scan_help = command
            .find_subcommand_mut("scan")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(scan_help.contains("--no-manifest"));
        assert!(scan_help.contains("--format manifest"));
        let delete_help = command
            .find_subcommand_mut("delete")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(delete_help.contains("--format json"));
    }

    #[test]
    fn parses_human_sizes() {
        assert_eq!(parse_size("1.5MiB").unwrap(), 1_572_864);
        assert_eq!(parse_size("10KB").unwrap(), 10_000);
        assert!(parse_size("1XB").is_err());
    }
}
