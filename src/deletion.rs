use crate::{
    cli::DeleteArgs,
    model::{AssetRecord, AssetStatus, Manifest, MANIFEST_SCHEMA_VERSION},
    progress,
};
use anyhow::{bail, Context, Result};
use humansize::{format_size, DECIMAL};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub fn run(args: &DeleteArgs) -> Result<()> {
    if args.apply && !args.yes {
        bail!("permanent deletion requires both --apply and --yes; omit --apply for a dry-run");
    }
    if let (Some(min), Some(max)) = (args.min_size, args.max_size) {
        if min > max {
            bail!("--min-size cannot exceed --max-size");
        }
    }
    let manifest: Manifest = serde_json::from_slice(
        &fs::read(&args.manifest)
            .with_context(|| format!("cannot read manifest {}", args.manifest.display()))?,
    )
    .with_context(|| format!("invalid manifest {}", args.manifest.display()))?;
    validate_manifest(&manifest)?;
    let extensions: HashSet<String> = args
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .collect();
    let selected: Vec<&AssetRecord> = manifest
        .assets
        .iter()
        .filter(|asset| {
            asset.status == AssetStatus::Unused
                && args.min_size.map_or(true, |min| asset.size_bytes >= min)
                && args.max_size.map_or(true, |max| asset.size_bytes <= max)
                && (extensions.is_empty()
                    || extensions.contains(&asset.extension.to_ascii_lowercase()))
        })
        .collect();
    let total_bytes: u64 = selected.iter().map(|a| a.size_bytes).sum();
    println!(
        "Selected {} unused asset(s), {}",
        selected.len(),
        format_size(total_bytes, DECIMAL)
    );
    if !args.apply {
        for asset in selected {
            println!(
                "DRY-RUN  {:>10}  {}",
                format_size(asset.size_bytes, DECIMAL),
                asset.path.display()
            );
        }
        println!("No files deleted. Re-run with --apply --yes after reviewing this plan.");
        return Ok(());
    }
    let bar = progress::bar(
        selected.len() as u64,
        "Deleting unused assets",
        args.progress,
    );
    let mut deleted = 0usize;
    let mut freed = 0u64;
    let mut failures = Vec::new();
    for asset in selected {
        match validate_and_delete(&manifest.root, asset) {
            Ok(()) => {
                deleted += 1;
                freed += asset.size_bytes;
            }
            Err(error) => failures.push(format!("{}: {error:#}", asset.path.display())),
        }
        bar.inc(1);
        bar.set_message(format!("Deleting unused assets ({deleted} removed)"));
    }
    bar.finish_with_message(format!("Deletion complete: {deleted} removed"));
    println!(
        "Deleted {deleted} asset(s), freed {}",
        format_size(freed, DECIMAL)
    );
    if !failures.is_empty() {
        eprintln!("Skipped/failed {} asset(s):", failures.len());
        for failure in failures {
            eprintln!("  - {failure}");
        }
        bail!("deletion completed with errors; re-scan before retrying");
    }
    Ok(())
}

fn validate_manifest(manifest: &Manifest) -> Result<()> {
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        bail!(
            "unsupported manifest schema {}; expected {}",
            manifest.schema_version,
            MANIFEST_SCHEMA_VERSION
        );
    }
    let root = fs::canonicalize(&manifest.root)
        .with_context(|| format!("manifest root is unavailable: {}", manifest.root.display()))?;
    if root != manifest.root {
        bail!("manifest root has moved or changed; run scan again");
    }
    Ok(())
}

fn validate_and_delete(root: &Path, asset: &AssetRecord) -> Result<()> {
    if asset.path.is_absolute()
        || asset
            .path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!("unsafe path in manifest");
    }
    let joined: PathBuf = root.join(&asset.path);
    let canonical = fs::canonicalize(&joined).with_context(|| "file no longer exists")?;
    if !canonical.starts_with(root) {
        bail!("resolved path escapes manifest root");
    }
    let metadata = fs::symlink_metadata(&joined)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        bail!("path is not a regular file");
    }
    if metadata.len() != asset.size_bytes {
        bail!("file size changed since scan");
    }
    let current_hash = blake3::hash(&fs::read(&joined)?).to_hex().to_string();
    if current_hash != asset.fingerprint {
        bail!("file content changed since scan");
    }
    fs::remove_file(&joined).with_context(|| "cannot remove file")?;
    Ok(())
}
