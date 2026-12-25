use crate::{
    advice::advice_by_code,
    cli::{OutputFormat, StatusFilter},
    model::{AssetRecord, AssetStatus, Manifest, Summary},
};
use anyhow::Result;
use humansize::{format_size, DECIMAL};
use serde::Serialize;
use std::collections::BTreeSet;
use std::{fmt::Write as _, fs, path::Path};

#[derive(Serialize)]
struct ManifestView<'a> {
    schema_version: u32,
    tool_version: &'a str,
    generated_at: &'a str,
    root: &'a Path,
    summary: &'a Summary,
    assets: Vec<&'a AssetRecord>,
}

pub fn print_scan(manifest: &Manifest, format: OutputFormat, filter: StatusFilter) -> Result<()> {
    let assets: Vec<&AssetRecord> = manifest
        .assets
        .iter()
        .filter(|a| matches_filter(a.status, filter))
        .collect();
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&assets)?),
        OutputFormat::Manifest => {
            let view = ManifestView {
                schema_version: manifest.schema_version,
                tool_version: &manifest.tool_version,
                generated_at: &manifest.generated_at,
                root: &manifest.root,
                summary: &manifest.summary,
                assets,
            };
            println!("{}", serde_json::to_string_pretty(&view)?);
        }
        OutputFormat::Table => {
            println!(
                "{:<15} {:>10} {:<10} PATH / REFERENCES",
                "STATUS", "SIZE", "EXT"
            );
            println!("{}", "-".repeat(88));
            for asset in assets {
                println!(
                    "{:<15} {:>10} {:<10} {}",
                    asset.status.label(),
                    format_size(asset.size_bytes, DECIMAL),
                    display_ext(&asset.extension),
                    asset.path.display()
                );
                for reference in &asset.references {
                    println!(
                        "  ↳ {}:{}:{} ({:?})",
                        reference.source.display(),
                        reference.line,
                        reference.column,
                        reference.kind
                    );
                    if let Some(code) = &reference.advice_code {
                        if let Some(advice) = advice_by_code(code) {
                            println!("    advice: {} — {}", advice.code, advice.title);
                        }
                    }
                }
            }
            println!("\nSummary:");
            println!(
                "  used:          {:>6} file(s) • {}",
                manifest.summary.used,
                format_size(manifest.summary.used_bytes, DECIMAL)
            );
            println!(
                "  possibly-used: {:>6} file(s) • {}",
                manifest.summary.possibly_used,
                format_size(manifest.summary.possibly_used_bytes, DECIMAL)
            );
            println!(
                "  unused:        {:>6} file(s) • {}",
                manifest.summary.unused,
                format_size(manifest.summary.unused_bytes, DECIMAL)
            );
            println!(
                "  total:         {:>6} file(s) • {}",
                manifest.summary.assets,
                format_size(manifest.summary.total_bytes, DECIMAL)
            );
        }
    }
    Ok(())
}

fn display_ext(ext: &str) -> &str {
    if ext.is_empty() {
        "(none)"
    } else {
        ext
    }
}

fn matches_filter(status: AssetStatus, filter: StatusFilter) -> bool {
    match filter {
        StatusFilter::All => true,
        StatusFilter::Used => status == AssetStatus::Used,
        StatusFilter::PossiblyUsed => status == AssetStatus::PossiblyUsed,
        StatusFilter::Unused => status == AssetStatus::Unused,
    }
}

/// Creates a human-reviewable artifact without changing the machine-readable
/// manifest used by the deletion workflow.
pub fn write_markdown_report(manifest: &Manifest, path: &Path) -> Result<()> {
    let mut report = String::new();
    writeln!(report, "# Asset Sieve scan report").expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(report, "- **Generated:** {}", manifest.generated_at)
        .expect("writing to String cannot fail");
    writeln!(
        report,
        "- **Root:** {}",
        code(&manifest.root.display().to_string())
    )
    .expect("writing to String cannot fail");
    writeln!(report, "- **Tool version:** {}", manifest.tool_version)
        .expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(report, "## Summary").expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(report, "| Status | Files | Size |").expect("writing to String cannot fail");
    writeln!(report, "|---|---:|---:|").expect("writing to String cannot fail");
    for (label, files, bytes) in [
        ("Used", manifest.summary.used, manifest.summary.used_bytes),
        (
            "Possibly used",
            manifest.summary.possibly_used,
            manifest.summary.possibly_used_bytes,
        ),
        (
            "Unused",
            manifest.summary.unused,
            manifest.summary.unused_bytes,
        ),
    ] {
        writeln!(
            report,
            "| {label} | {files} | {} |",
            format_size(bytes, DECIMAL)
        )
        .expect("writing to String cannot fail");
    }
    writeln!(
        report,
        "| **Total** | **{}** | **{}** |",
        manifest.summary.assets,
        format_size(manifest.summary.total_bytes, DECIMAL)
    )
    .expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(
        report,
        "Source files scanned: **{}**",
        manifest.summary.source_files
    )
    .expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(report, "## Review guidance").expect("writing to String cannot fail");
    writeln!(report).expect("writing to String cannot fail");
    writeln!(
        report,
        "- **Used:** an exact static reference was found; never selected for deletion."
    )
    .expect("writing to String cannot fail");
    writeln!(
        report,
        "- **Possibly used:** a dynamic path, glob, or bare filename may refer to it; never selected for deletion."
    )
    .expect("writing to String cannot fail");
    writeln!(report, "- **Unused:** no static or dynamic reference was found. Review these first, then use the dry-run `asset-sieve delete` command.")
        .expect("writing to String cannot fail");

    let advice_codes: BTreeSet<&str> = manifest
        .assets
        .iter()
        .flat_map(|asset| &asset.references)
        .filter_map(|reference| reference.advice_code.as_deref())
        .collect();
    if !advice_codes.is_empty() {
        writeln!(report).expect("writing to String cannot fail");
        writeln!(report, "## Best-practice advice").expect("writing to String cannot fail");
        for code in advice_codes {
            if let Some(advice) = advice_by_code(code) {
                writeln!(report).expect("writing to String cannot fail");
                writeln!(report, "### {} — {}", advice.code, advice.title)
                    .expect("writing to String cannot fail");
                writeln!(report).expect("writing to String cannot fail");
                writeln!(report, "{}", advice.recommendation)
                    .expect("writing to String cannot fail");
            }
        }
    }

    for (status, heading) in [
        (AssetStatus::Unused, "Unused assets (review first)"),
        (AssetStatus::PossiblyUsed, "Possibly used assets"),
        (AssetStatus::Used, "Used assets"),
    ] {
        writeln!(report).expect("writing to String cannot fail");
        writeln!(report, "## {heading}").expect("writing to String cannot fail");
        let assets: Vec<&AssetRecord> = manifest
            .assets
            .iter()
            .filter(|asset| asset.status == status)
            .collect();
        if assets.is_empty() {
            writeln!(report).expect("writing to String cannot fail");
            writeln!(report, "_No assets in this category._")
                .expect("writing to String cannot fail");
            continue;
        }
        for asset in assets {
            writeln!(report).expect("writing to String cannot fail");
            writeln!(report, "### {}", code(&asset.path.display().to_string()))
                .expect("writing to String cannot fail");
            writeln!(report, "| Status | Size | Extension | MIME | References |")
                .expect("writing to String cannot fail");
            writeln!(report, "|---|---:|---|---|---:|").expect("writing to String cannot fail");
            writeln!(
                report,
                "| {} | {} | {} | {} | {} |",
                asset.status.label(),
                format_size(asset.size_bytes, DECIMAL),
                text_cell(&asset.extension),
                text_cell(asset.mime.as_deref().unwrap_or("unknown")),
                asset.references.len(),
            )
            .expect("writing to String cannot fail");
            if asset.references.is_empty() {
                writeln!(report).expect("writing to String cannot fail");
                writeln!(report, "No detected references.").expect("writing to String cannot fail");
            } else {
                writeln!(report).expect("writing to String cannot fail");
                writeln!(report, "**Detected references:**")
                    .expect("writing to String cannot fail");
                for reference in &asset.references {
                    writeln!(
                        report,
                        "- `{}`:{}:{} — {} via {}",
                        reference.source.display(),
                        reference.line,
                        reference.column,
                        reference.kind.label(),
                        code(&reference.matched_text),
                    )
                    .expect("writing to String cannot fail");
                    if let Some(advice_code) = &reference.advice_code {
                        writeln!(report, "  - Advice: `{advice_code}`")
                            .expect("writing to String cannot fail");
                    }
                }
            }
        }
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("asset-sieve-report.tmp");
    fs::write(&temporary, report)?;
    fs::rename(&temporary, path)?;
    eprintln!("Markdown report written to {}", path.display());
    Ok(())
}

fn code(value: &str) -> String {
    format!("`{}`", value.replace('`', "\\`"))
}

fn text_cell(value: &str) -> String {
    if value.is_empty() {
        "(none)".into()
    } else {
        value.replace('|', "\\|")
    }
}
