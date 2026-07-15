use crate::{
    advice::{advice_for, DynamicPatternFamily},
    cli::ScanArgs,
    dynamic,
    model::{
        AssetRecord, AssetStatus, Manifest, Reference, ReferenceKind, Summary,
        MANIFEST_SCHEMA_VERSION,
    },
    progress,
};
use aho_corasick::AhoCorasick;
use anyhow::{bail, Context, Result};
use chrono::Utc;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rayon::prelude::*;
use regex::Regex;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, IsTerminal, Write},
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};
use walkdir::{DirEntry, WalkDir};

const SOURCE_EXTENSIONS: &[&str] = &[
    "go", "php", "phtml", "html", "htm", "xhtml", "js", "jsx", "mjs", "cjs", "ts", "tsx", "svelte",
    "vue", "css", "scss", "sass", "less", "styl", "json", "jsonc", "md", "mdx",
];

const IMAGE_EXTENSIONS: &[&str] = &[
    "apng", "avif", "bmp", "cur", "dds", "dib", "exr", "gif", "hdr", "heic", "heif", "icns", "ico",
    "j2c", "j2k", "jfif", "jp2", "jpe", "jpeg", "jpg", "jpf", "jpm", "jpx", "jxl", "ktx", "ktx2",
    "pbm", "pcx", "pgm", "pic", "png", "pnm", "ppm", "psb", "psd", "qoi", "ras", "raw", "sgi",
    "svg", "svgz", "tga", "tif", "tiff", "webp", "xbm", "xcf", "xpm",
];

#[derive(Debug)]
struct AssetCandidate {
    absolute: PathBuf,
    relative: PathBuf,
    extension: String,
    mime: Option<String>,
    size: u64,
    modified_ms: Option<u128>,
    fingerprint: String,
}

pub fn scan(args: &ScanArgs) -> Result<Manifest> {
    let root = fs::canonicalize(&args.root)
        .with_context(|| format!("cannot access root {}", args.root.display()))?;
    if !root.is_dir() {
        bail!("scan root must be a directory: {}", root.display());
    }

    let mut exclude_patterns = parse_exclude_inputs(&args.excludes);
    let gitignore = load_gitignore_or_prompt(&root, args, &mut exclude_patterns)?;
    let excludes = compile_excludes(&exclude_patterns)?;
    let custom_exts: HashSet<String> = args
        .asset_extensions
        .iter()
        .map(|e| normalize_ext(e))
        .collect();
    let roots = asset_roots(&root, &args.asset_dirs)?;
    let assets = discover_assets(
        &root,
        &roots,
        &excludes,
        gitignore.as_ref(),
        &custom_exts,
        args,
    )?;
    let asset_paths: HashSet<PathBuf> = assets.iter().map(|a| a.absolute.clone()).collect();
    let generated_outputs: Vec<PathBuf> = args
        .markdown_report
        .as_ref()
        .map(|path| {
            if path.is_absolute() {
                path.to_owned()
            } else {
                root.join(path)
            }
        })
        .into_iter()
        .collect();
    let sources = discover_sources(
        &root,
        &excludes,
        gitignore.as_ref(),
        &asset_paths,
        &generated_outputs,
        args,
    )?;
    let references = match_references(&root, &assets, &sources, args)?;

    let mut records = Vec::with_capacity(assets.len());
    for (index, asset) in assets.into_iter().enumerate() {
        let refs = references.get(&index).cloned().unwrap_or_default();
        let status = if refs.iter().any(|r| {
            matches!(
                r.kind,
                ReferenceKind::Exact | ReferenceKind::StaticExpansion
            )
        }) {
            AssetStatus::Used
        } else if refs.is_empty() {
            AssetStatus::Unused
        } else {
            AssetStatus::PossiblyUsed
        };
        records.push(AssetRecord {
            path: asset.relative,
            extension: asset.extension,
            mime: asset.mime,
            size_bytes: asset.size,
            modified_unix_ms: asset.modified_ms,
            fingerprint: asset.fingerprint,
            status,
            references: refs,
        });
    }
    records.sort_by(|a, b| a.path.cmp(&b.path));

    let summary = Summary {
        assets: records.len(),
        used: records
            .iter()
            .filter(|a| a.status == AssetStatus::Used)
            .count(),
        possibly_used: records
            .iter()
            .filter(|a| a.status == AssetStatus::PossiblyUsed)
            .count(),
        unused: records
            .iter()
            .filter(|a| a.status == AssetStatus::Unused)
            .count(),
        used_bytes: records
            .iter()
            .filter(|a| a.status == AssetStatus::Used)
            .map(|a| a.size_bytes)
            .sum(),
        possibly_used_bytes: records
            .iter()
            .filter(|a| a.status == AssetStatus::PossiblyUsed)
            .map(|a| a.size_bytes)
            .sum(),
        unused_bytes: records
            .iter()
            .filter(|a| a.status == AssetStatus::Unused)
            .map(|a| a.size_bytes)
            .sum(),
        total_bytes: records.iter().map(|a| a.size_bytes).sum(),
        source_files: sources.len(),
    };
    Ok(Manifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        generated_at: Utc::now().to_rfc3339(),
        root,
        summary,
        assets: records,
    })
}

pub fn write_manifest(manifest: &Manifest, path: &Path) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let tmp = path.with_extension("asset-sieve.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(manifest)?)
        .with_context(|| format!("cannot write manifest temporary file {}", tmp.display()))?;
    fs::rename(&tmp, path)
        .with_context(|| format!("cannot replace manifest {}", path.display()))?;
    eprintln!("Manifest written to {}", path.display());
    Ok(())
}

fn asset_roots(root: &Path, configured: &[PathBuf]) -> Result<Vec<PathBuf>> {
    if configured.is_empty() {
        return Ok(vec![root.to_owned()]);
    }
    configured
        .iter()
        .map(|path| {
            let joined = root.join(path);
            let canonical = fs::canonicalize(&joined)
                .with_context(|| format!("cannot access asset directory {}", joined.display()))?;
            if !canonical.starts_with(root) {
                bail!("asset directory escapes scan root: {}", path.display());
            }
            if !canonical.is_dir() {
                bail!("asset directory is not a directory: {}", path.display());
            }
            Ok(canonical)
        })
        .collect()
}

fn discover_assets(
    root: &Path,
    roots: &[PathBuf],
    excludes: &GlobSet,
    gitignore: Option<&Gitignore>,
    custom: &HashSet<String>,
    args: &ScanArgs,
) -> Result<Vec<AssetCandidate>> {
    let mut paths = Vec::new();
    for asset_root in roots {
        for entry in walker(asset_root, args.follow_links, args.hidden)
            .filter_entry(|e| keep_entry(e, root, excludes, gitignore, args.hidden))
        {
            let entry =
                entry.with_context(|| format!("failed while walking {}", asset_root.display()))?;
            if entry.file_type().is_file() {
                paths.push(entry.into_path());
            }
        }
    }
    paths.sort();
    paths.dedup();
    let bar = progress::bar(
        paths.len() as u64,
        "Identifying image assets",
        args.progress,
    );
    let candidates: Vec<Result<Option<AssetCandidate>>> = paths
        .par_iter()
        .map(|path| {
            let result = inspect_asset(root, path, custom);
            bar.inc(1);
            result
        })
        .collect();
    bar.finish_with_message("Image discovery complete");
    candidates
        .into_iter()
        .filter_map(|r| match r {
            Ok(Some(v)) => Some(Ok(v)),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        })
        .collect()
}

fn inspect_asset(
    root: &Path,
    path: &Path,
    custom: &HashSet<String>,
) -> Result<Option<AssetCandidate>> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(normalize_ext)
        .unwrap_or_default();
    let known_ext = IMAGE_EXTENSIONS.contains(&extension.as_str()) || custom.contains(&extension);
    let kind =
        infer::get_from_path(path).with_context(|| format!("cannot inspect {}", path.display()))?;
    let magic_image = kind
        .as_ref()
        .is_some_and(|k| k.mime_type().starts_with("image/"));
    if !known_ext && !magic_image {
        return Ok(None);
    }
    let metadata = fs::metadata(path)
        .with_context(|| format!("cannot read metadata for {}", path.display()))?;
    let bytes = fs::read(path).with_context(|| format!("cannot read asset {}", path.display()))?;
    let modified_ms = metadata
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis());
    Ok(Some(AssetCandidate {
        absolute: path.to_owned(),
        relative: path
            .strip_prefix(root)
            .expect("walked path is below root")
            .to_owned(),
        extension,
        mime: kind
            .map(|k| k.mime_type().to_owned())
            .or_else(|| mime_from_extension(path)),
        size: metadata.len(),
        modified_ms,
        fingerprint: blake3::hash(&bytes).to_hex().to_string(),
    }))
}

fn discover_sources(
    root: &Path,
    excludes: &GlobSet,
    gitignore: Option<&Gitignore>,
    assets: &HashSet<PathBuf>,
    generated_outputs: &[PathBuf],
    args: &ScanArgs,
) -> Result<Vec<PathBuf>> {
    let mut sources = Vec::new();
    for entry in walker(root, args.follow_links, args.hidden)
        .filter_entry(|e| keep_entry(e, root, excludes, gitignore, args.hidden))
    {
        let entry = entry.context("failed while discovering source files")?;
        if !entry.file_type().is_file()
            || assets.contains(entry.path())
            || generated_outputs.iter().any(|path| path == entry.path())
        {
            continue;
        }
        let ext = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if SOURCE_EXTENSIONS.contains(&ext.as_str()) {
            sources.push(entry.into_path());
        }
    }
    sources.sort();
    Ok(sources)
}

fn match_references(
    root: &Path,
    assets: &[AssetCandidate],
    sources: &[PathBuf],
    args: &ScanArgs,
) -> Result<BTreeMap<usize, Vec<Reference>>> {
    if assets.is_empty() || sources.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut patterns: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, asset) in assets.iter().enumerate() {
        for pattern in path_patterns(&asset.relative) {
            patterns.entry(pattern).or_default().push(index);
        }
    }
    let pattern_strings: Vec<String> = patterns.keys().cloned().collect();
    let pattern_targets: Vec<Vec<usize>> = patterns.values().cloned().collect();
    let matcher = AhoCorasick::new(&pattern_strings).context("cannot build asset path matcher")?;
    let dynamic_regex = Regex::new(
        r#"(?x)(?:import\.meta\.glob|require\.context|asset|url|public_path)\s*\(\s*[`'\"]([^`'\"$*{}]+)(?:[$*{])"#,
    )?;
    let embed_regex = Regex::new(r"(?m)^\s*//go:embed\s+([^\r\n]+)$")?;
    let bar = progress::bar(
        sources.len() as u64,
        "Scanning source references",
        args.progress,
    );
    let chunks: Vec<Result<Vec<(usize, Reference)>>> = sources
        .par_iter()
        .map(|source| {
            let result = scan_source(
                root,
                source,
                &matcher,
                &pattern_strings,
                &pattern_targets,
                &dynamic_regex,
                &embed_regex,
                assets,
            );
            bar.inc(1);
            result
        })
        .collect();
    bar.finish_with_message("Reference scan complete");
    let mut result: BTreeMap<usize, Vec<Reference>> = BTreeMap::new();
    for chunk in chunks {
        for (index, reference) in chunk? {
            result.entry(index).or_default().push(reference);
        }
    }
    for refs in result.values_mut() {
        refs.sort_by(|a, b| (&a.source, a.line, a.column).cmp(&(&b.source, b.line, b.column)));
        refs.dedup_by(|a, b| {
            a.source == b.source && a.line == b.line && a.column == b.column && a.kind == b.kind
        });
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn scan_source(
    root: &Path,
    source: &Path,
    matcher: &AhoCorasick,
    patterns: &[String],
    targets: &[Vec<usize>],
    dynamic: &Regex,
    embed: &Regex,
    assets: &[AssetCandidate],
) -> Result<Vec<(usize, Reference)>> {
    let bytes =
        fs::read(source).with_context(|| format!("cannot read source {}", source.display()))?;
    let original_content = String::from_utf8_lossy(&bytes);
    let content = original_content.replace('\\', "/");
    let source_rel = source.strip_prefix(root).unwrap_or(source).to_owned();
    let mut found = Vec::new();
    for hit in matcher.find_iter(&content) {
        let text = &patterns[hit.pattern().as_usize()];
        if !valid_path_boundary(&content, hit.start(), hit.end()) {
            continue;
        }
        let (line, column) = line_column(&content, hit.start());
        for &index in &targets[hit.pattern().as_usize()] {
            found.push((
                index,
                Reference {
                    source: source_rel.clone(),
                    line,
                    column,
                    kind: ReferenceKind::Exact,
                    matched_text: text.clone(),
                    advice_code: None,
                },
            ));
        }
    }
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    for evaluated in dynamic::evaluate_candidates(&original_content, &extension) {
        let (line, column) = line_column(&original_content, evaluated.offset);
        for candidate in &evaluated.exact_paths {
            for (pattern_index, pattern) in patterns.iter().enumerate() {
                if candidate_matches_pattern(candidate, pattern) {
                    for &index in &targets[pattern_index] {
                        found.push((
                            index,
                            Reference {
                                source: source_rel.clone(),
                                line,
                                column,
                                kind: ReferenceKind::StaticExpansion,
                                matched_text: evaluated.matched_text.clone(),
                                advice_code: Some(evaluated.advice_code.to_owned()),
                            },
                        ));
                    }
                }
            }
        }
        for anchored in &evaluated.patterns {
            for (index, asset) in assets.iter().enumerate() {
                if path_patterns(&asset.relative).iter().any(|alias| {
                    let alias = alias.trim_start_matches('/');
                    alias.starts_with(&anchored.prefix) && alias.ends_with(&anchored.suffix)
                }) {
                    found.push((
                        index,
                        Reference {
                            source: source_rel.clone(),
                            line,
                            column,
                            kind: ReferenceKind::DynamicPattern,
                            matched_text: evaluated.matched_text.clone(),
                            advice_code: Some(evaluated.advice_code.to_owned()),
                        },
                    ));
                }
            }
        }
    }
    for capture in dynamic.captures_iter(&content) {
        let prefix = normalize_reference(&capture[1]);
        add_dynamic_prefix(
            &mut found,
            &prefix,
            capture.get(1).unwrap().start(),
            &content,
            &source_rel,
            assets,
            advice_for(DynamicPatternFamily::GlobRuntimeMapping).code,
        );
    }
    for capture in embed.captures_iter(&content) {
        let offset = capture.get(1).unwrap().start();
        for token in capture[1]
            .split_whitespace()
            .filter(|t| t.contains(['*', '?', '[']))
        {
            let base = token
                .split(['*', '?', '['])
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            add_dynamic_prefix(
                &mut found,
                base,
                offset,
                &content,
                &source_rel,
                assets,
                advice_for(DynamicPatternFamily::GlobRuntimeMapping).code,
            );
        }
    }
    Ok(found)
}

fn add_dynamic_prefix(
    found: &mut Vec<(usize, Reference)>,
    prefix: &str,
    offset: usize,
    content: &str,
    source: &Path,
    assets: &[AssetCandidate],
    advice_code: &str,
) {
    if prefix.is_empty() {
        return;
    }
    let normalized = prefix.trim_start_matches("./").trim_start_matches('/');
    let (line, column) = line_column(content, offset);
    for (index, asset) in assets.iter().enumerate() {
        if path_patterns(&asset.relative)
            .iter()
            .any(|alias| alias.trim_start_matches('/').starts_with(normalized))
        {
            found.push((
                index,
                Reference {
                    source: source.to_owned(),
                    line,
                    column,
                    kind: ReferenceKind::DynamicPattern,
                    matched_text: prefix.to_owned(),
                    advice_code: Some(advice_code.to_owned()),
                },
            ));
        }
    }
}

fn candidate_matches_pattern(candidate: &str, pattern: &str) -> bool {
    let pattern = pattern.trim_start_matches('/');
    candidate == pattern
        || candidate
            .strip_suffix(pattern)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

fn path_patterns(path: &Path) -> HashSet<String> {
    let slash = slash_path(path);
    let parts: Vec<&str> = slash.split('/').collect();
    let mut result = HashSet::from([slash.clone(), format!("/{slash}")]);
    for index in 1..parts.len().saturating_sub(1) {
        result.insert(parts[index..].join("/"));
    }
    if parts.len() == 1 {
        result.insert(parts[0].to_owned());
    }
    result
}

fn valid_path_boundary(content: &str, start: usize, end: usize) -> bool {
    let invalid = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let before = content[..start].chars().next_back();
    let after = content[end..].chars().next();
    !before.is_some_and(invalid) && !after.is_some_and(invalid)
}

fn line_column(content: &str, offset: usize) -> (usize, usize) {
    let prefix = &content[..offset];
    let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
    let column = prefix
        .rsplit_once('\n')
        .map_or(prefix.chars().count() + 1, |(_, tail)| {
            tail.chars().count() + 1
        });
    (line, column)
}

fn normalize_reference(raw: &str) -> String {
    raw.split(['?', '#'])
        .next()
        .unwrap_or(raw)
        .replace('\\', "/")
}
fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(v) => Some(v.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}
fn normalize_ext(ext: &str) -> String {
    ext.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn mime_from_extension(path: &Path) -> Option<String> {
    match normalize_ext(path.extension()?.to_str()?).as_str() {
        "svg" | "svgz" => Some("image/svg+xml".into()),
        "avif" => Some("image/avif".into()),
        "heic" | "heif" => Some("image/heic".into()),
        _ => None,
    }
}

fn compile_excludes(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for default in [
        ".git/**",
        "target/**",
        "node_modules/**",
        ".asset-sieve.json",
        "graphify-out/**",
    ] {
        builder.add(Glob::new(default)?);
    }
    for pattern in patterns {
        builder
            .add(Glob::new(pattern).with_context(|| format!("invalid exclude glob `{pattern}`"))?);
    }
    Ok(builder.build()?)
}

fn load_gitignore_or_prompt(
    root: &Path,
    args: &ScanArgs,
    exclude_patterns: &mut Vec<String>,
) -> Result<Option<Gitignore>> {
    let path = root.join(".gitignore");
    if path.is_file() {
        let mut builder = GitignoreBuilder::new(root);
        if let Some(error) = builder.add(&path) {
            return Err(error).with_context(|| format!("cannot parse {}", path.display()));
        }
        return builder
            .build()
            .map(Some)
            .with_context(|| format!("cannot compile {}", path.display()));
    }
    if args.continue_without_gitignore || !exclude_patterns.is_empty() {
        return Ok(None);
    }
    if !io::stdin().is_terminal() {
        bail!(
            "no .gitignore found in {}; pass --continue-without-gitignore or --exclude <PATH[,PATH|PATH]>",
            root.display()
        );
    }
    eprint!(
        "No .gitignore found in {}. Continue without Git exclusions? [y/N]\nEnter paths/globs to exclude (comma or pipe separated), or y to continue: ",
        root.display()
    );
    io::stderr()
        .flush()
        .context("cannot display .gitignore prompt")?;
    let mut input = String::new();
    io::stdin()
        .read_line(&mut input)
        .context("cannot read .gitignore prompt response")?;
    let response = input.trim();
    match response.to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(None),
        "" | "n" | "no" => {
            bail!("scan cancelled: no .gitignore and no exclusion choice was provided")
        }
        _ => {
            let values = parse_exclude_value(response);
            if values.is_empty() {
                bail!("scan cancelled: exclusion list was empty");
            }
            exclude_patterns.extend(values);
            Ok(None)
        }
    }
}

fn keep_entry(
    entry: &DirEntry,
    root: &Path,
    excludes: &GlobSet,
    gitignore: Option<&Gitignore>,
    hidden: bool,
) -> bool {
    let relative = entry.path().strip_prefix(root).unwrap_or(entry.path());
    if relative.as_os_str().is_empty() {
        return true;
    }
    if excludes.is_match(relative) {
        return false;
    }
    if gitignore.is_some_and(|rules| {
        rules
            .matched_path_or_any_parents(entry.path(), entry.file_type().is_dir())
            .is_ignore()
    }) {
        return false;
    }
    hidden || !entry.file_name().to_string_lossy().starts_with('.')
}

fn parse_exclude_inputs(values: &[String]) -> Vec<String> {
    values
        .iter()
        .flat_map(|value| parse_exclude_value(value))
        .collect()
}

fn parse_exclude_value(value: &str) -> Vec<String> {
    value
        .split([',', '|'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn walker(path: &Path, follow_links: bool, hidden: bool) -> walkdir::IntoIter {
    let _ = hidden;
    WalkDir::new(path).follow_links(follow_links).into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn produces_useful_suffix_patterns() {
        let patterns = path_patterns(Path::new("src/assets/icons/add.svg"));
        assert!(patterns.contains("src/assets/icons/add.svg"));
        assert!(patterns.contains("assets/icons/add.svg"));
        assert!(patterns.contains("icons/add.svg"));
        assert!(!patterns.contains("add.svg"));
    }
    #[test]
    fn reports_line_and_column() {
        assert_eq!(line_column("a\nhello", 2), (2, 1));
    }

    #[test]
    fn parses_comma_and_pipe_separated_excludes() {
        assert_eq!(
            parse_exclude_value("build, coverage | generated/**"),
            ["build", "coverage", "generated/**"]
        );
    }
}
