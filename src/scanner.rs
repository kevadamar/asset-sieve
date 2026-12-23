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
    "go",
    "php",
    "phtml",
    "html",
    "htm",
    "xhtml",
    "js",
    "jsx",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "svelte",
    "vue",
    "astro",
    "css",
    "scss",
    "sass",
    "less",
    "styl",
    "json",
    "jsonc",
    "md",
    "mdx",
    "twig",
    "hbs",
    "ejs",
    "pug",
    "erb",
    "cshtml",
    "xml",
    "webmanifest",
    "yml",
    "yaml",
    "toml",
    "py",
    "rb",
    "java",
    "kt",
    "cs",
    "dart",
    "swift",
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
    let custom_source_exts: HashSet<String> = args
        .source_extensions
        .iter()
        .map(|e| normalize_ext(e))
        .collect();
    let sources = discover_sources(
        &root,
        &excludes,
        gitignore.as_ref(),
        &asset_paths,
        &generated_outputs,
        &custom_source_exts,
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
    custom: &HashSet<String>,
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
        if SOURCE_EXTENSIONS.contains(&ext.as_str()) || custom.contains(&ext) {
            sources.push(entry.into_path());
        }
    }
    sources.sort();
    Ok(sources)
}

#[derive(Default)]
struct PatternTargets {
    exact: Vec<usize>,
    filename: Vec<usize>,
}

struct AssetMatcher {
    automaton: AhoCorasick,
    patterns: Vec<String>,
    targets: BTreeMap<String, PatternTargets>,
    aliases: Vec<Vec<String>>,
    interpolation: Regex,
    glob_call: Regex,
    context_call: Regex,
    quoted: Regex,
    embed: Regex,
}

impl AssetMatcher {
    fn new(assets: &[AssetCandidate]) -> Result<Self> {
        let mut targets: BTreeMap<String, PatternTargets> = BTreeMap::new();
        let mut aliases = Vec::with_capacity(assets.len());
        for (index, asset) in assets.iter().enumerate() {
            let paths = path_patterns(&asset.relative);
            for path in &paths {
                targets.entry(path.clone()).or_default().exact.push(index);
            }
            if let Some(name) = asset.relative.file_name() {
                let name = name.to_string_lossy().into_owned();
                targets.entry(name).or_default().filename.push(index);
            }
            aliases.push(paths.into_iter().filter(|p| !p.starts_with('/')).collect());
        }
        let patterns: Vec<String> = targets.keys().cloned().collect();
        Ok(Self {
            automaton: AhoCorasick::new(&patterns).context("cannot build asset path matcher")?,
            patterns,
            targets,
            aliases,
            interpolation: Regex::new(
                r#"([^\s'"`(){}<>,;=$%#]*/[^\s'"`(){}<>,;=$%#]*)(?:\{\{[^{}\n]*\}\}|[$\#]?\{[^{}\n]*\}|\{!![^\n]*?!!\}|\$\w+|%[sdvq]|<\?.*?\?>)([^\s'"`(){}<>,;$%?\#]*)"#,
            )?,
            glob_call: Regex::new(r"import\.meta\.glob\w*\s*(?:<[^()]*>)?\s*\(([^)]*)")?,
            context_call: Regex::new(
                r#"require\.context\s*\(\s*['"`]([^'"`]+)['"`](?:\s*,\s*[!\w]+\s*,\s*/((?:\[(?:[^\]\\\n]|\\.)*\]|[^/\\\n]|\\.)+)/(\w*))?"#,
            )?,
            quoted: Regex::new(r#"['"`]([^'"`]+)['"`]"#)?,
            embed: Regex::new(r"(?m)^\s*//go:embed\s+([^\r\n]+)$")?,
        })
    }

    fn filename_targets(&self, name: &str) -> &[usize] {
        self.targets.get(name).map_or(&[], |t| &t.filename)
    }

    /// Assets with a path that starts with one of the prefixes and whose
    /// remaining part is accepted by `keep`.
    fn matching_prefix<'a>(
        &'a self,
        prefixes: &'a [String],
        keep: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = usize> + 'a {
        self.aliases
            .iter()
            .enumerate()
            .filter(move |(_, aliases)| {
                aliases.iter().any(|alias| {
                    prefixes
                        .iter()
                        .filter_map(|prefix| alias.strip_prefix(prefix.as_str()))
                        .any(&keep)
                })
            })
            .map(|(index, _)| index)
    }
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
    let matcher = AssetMatcher::new(assets)?;
    let bar = progress::bar(
        sources.len() as u64,
        "Scanning source references",
        args.progress,
    );
    let chunks: Vec<Result<Vec<(usize, Reference)>>> = sources
        .par_iter()
        .map(|source| {
            let result = scan_source(root, source, &matcher);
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
        refs.sort_by(|a, b| {
            (&a.source, a.line, a.column, a.kind).cmp(&(&b.source, b.line, b.column, b.kind))
        });
        refs.dedup_by(|a, b| {
            a.source == b.source && a.line == b.line && a.column == b.column && a.kind == b.kind
        });
    }
    Ok(result)
}

struct SourceReferences<'a> {
    source: &'a Path,
    content: &'a str,
    found: Vec<(usize, Reference)>,
}

impl SourceReferences<'_> {
    fn push(
        &mut self,
        assets: impl IntoIterator<Item = usize>,
        offset: usize,
        kind: ReferenceKind,
        matched_text: &str,
        advice_code: Option<&str>,
    ) {
        let mut assets = assets.into_iter().peekable();
        if assets.peek().is_none() {
            return;
        }
        let (line, column) = line_column(self.content, offset);
        self.found.extend(assets.map(|index| {
            (
                index,
                Reference {
                    source: self.source.to_owned(),
                    line,
                    column,
                    kind,
                    matched_text: matched_text.to_owned(),
                    advice_code: advice_code.map(ToOwned::to_owned),
                },
            )
        }));
    }
}

fn scan_source(
    root: &Path,
    source: &Path,
    matcher: &AssetMatcher,
) -> Result<Vec<(usize, Reference)>> {
    let bytes =
        fs::read(source).with_context(|| format!("cannot read source {}", source.display()))?;
    let original_content = String::from_utf8_lossy(&bytes);
    let content = original_content.replace('\\', "/");
    let source_rel = source.strip_prefix(root).unwrap_or(source);
    let source_dir = slash_path(source_rel.parent().unwrap_or(Path::new("")));
    let mut refs = SourceReferences {
        source: source_rel,
        content: &content,
        found: Vec::new(),
    };

    find_literal_paths(&content, &[], matcher, &mut refs);
    if let Some((decoded, escapes)) = percent_decode(&content) {
        find_literal_paths(&decoded, &escapes, matcher, &mut refs);
    }

    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    for evaluated in dynamic::evaluate_candidates(&original_content, &extension) {
        let advice = Some(evaluated.advice_code);
        let text = &evaluated.matched_text;
        for candidate in &evaluated.exact_paths {
            let (exact, filename) = resolve_candidate(candidate, matcher);
            refs.push(
                exact,
                evaluated.offset,
                ReferenceKind::StaticExpansion,
                text,
                advice,
            );
            refs.push(
                filename,
                evaluated.offset,
                ReferenceKind::FilenameOnly,
                text,
                advice,
            );
        }
        for anchored in &evaluated.patterns {
            let prefixes = prefix_variants(&anchored.prefix, &source_dir);
            refs.push(
                matcher.matching_prefix(&prefixes, |rest| rest.ends_with(&anchored.suffix)),
                evaluated.offset,
                ReferenceKind::DynamicPattern,
                text,
                advice,
            );
        }
    }

    for capture in matcher.interpolation.captures_iter(&content) {
        let whole = capture.get(0).unwrap();
        let continues = content[whole.end()..].starts_with(['$', '{', '%', '<', '#']);
        let suffix = if continues { "" } else { &capture[2] };
        let prefixes = prefix_variants(&capture[1], &source_dir);
        refs.push(
            matcher.matching_prefix(&prefixes, |rest| rest.ends_with(suffix)),
            whole.start(),
            ReferenceKind::DynamicPattern,
            whole.as_str(),
            Some(advice_for(DynamicPatternFamily::TemplateInterpolation).code),
        );
    }

    let glob_advice = Some(advice_for(DynamicPatternFamily::GlobRuntimeMapping).code);
    for call in matcher.glob_call.captures_iter(&content) {
        let arguments = call.get(1).unwrap();
        for literal in matcher.quoted.captures_iter(arguments.as_str()) {
            let path = &literal[1];
            if !path.contains('/') {
                continue;
            }
            let (prefix, keep) = split_glob(path);
            let prefixes = prefix_variants(&prefix, &source_dir);
            refs.push(
                matcher.matching_prefix(&prefixes, keep),
                arguments.start() + literal.get(1).unwrap().start(),
                ReferenceKind::DynamicPattern,
                path,
                glob_advice,
            );
        }
    }
    // Read from the original text: `content` has the regex backslashes replaced.
    for call in matcher.context_call.captures_iter(&original_content) {
        let directory = call.get(1).unwrap();
        let filter = call.get(2).and_then(|pattern| {
            let flags = if call[3].contains('i') { "(?i)" } else { "" };
            Regex::new(&format!("{flags}{}", pattern.as_str())).ok()
        });
        let prefix = format!("{}/", directory.as_str().trim_end_matches('/'));
        let prefixes = prefix_variants(&prefix, &source_dir);
        refs.push(
            matcher.matching_prefix(&prefixes, |rest| {
                filter
                    .as_ref()
                    .is_none_or(|filter| filter.is_match(&format!("./{rest}")))
            }),
            directory.start(),
            ReferenceKind::DynamicPattern,
            call.get(0).unwrap().as_str(),
            glob_advice,
        );
    }
    for capture in matcher.embed.captures_iter(&content) {
        for token in capture[1].split_whitespace() {
            let path = token.trim_matches(['"', '`']).trim_start_matches("all:");
            let (prefix, keep) = split_glob(path);
            let prefixes = prefix_variants(&format!("./{prefix}"), &source_dir);
            refs.push(
                matcher.matching_prefix(&prefixes, keep),
                capture.get(1).unwrap().start(),
                ReferenceKind::DynamicPattern,
                path,
                glob_advice,
            );
        }
    }
    Ok(refs.found)
}

/// Reports path matches as exact and bare filename matches as filename-only.
/// A filename match is dropped only when a directory-qualified path ends at the
/// same position: a lone `logo.png` may mean any asset with that name.
fn find_literal_paths(
    text: &str,
    escapes: &[usize],
    matcher: &AssetMatcher,
    refs: &mut SourceReferences,
) {
    let mut hits: BTreeMap<usize, Vec<(usize, &str)>> = BTreeMap::new();
    for hit in matcher.automaton.find_overlapping_iter(text) {
        if valid_path_boundary(text, hit.start(), hit.end()) {
            hits.entry(hit.end())
                .or_default()
                .push((hit.start(), &matcher.patterns[hit.pattern().as_usize()]));
        }
    }
    let original_offset =
        |offset: usize| offset + 2 * escapes.partition_point(|position| *position < offset);
    for mut group in hits.into_values() {
        group.sort_unstable();
        let mut seen = HashSet::new();
        let mut qualified = false;
        for &(start, pattern) in &group {
            let exact = &matcher.targets[pattern].exact;
            qualified |= !exact.is_empty() && is_qualified(pattern);
            refs.push(
                exact.iter().copied().filter(|index| seen.insert(*index)),
                original_offset(start),
                ReferenceKind::Exact,
                pattern,
                None,
            );
        }
        if qualified {
            continue;
        }
        for &(start, pattern) in &group {
            let filename = &matcher.targets[pattern].filename;
            refs.push(
                filename.iter().copied().filter(|index| seen.insert(*index)),
                original_offset(start),
                ReferenceKind::FilenameOnly,
                pattern,
                None,
            );
        }
    }
}

fn is_qualified(path: &str) -> bool {
    path.trim_start_matches('/').contains('/')
}

fn resolve_candidate(candidate: &str, matcher: &AssetMatcher) -> (Vec<usize>, Vec<usize>) {
    let mut exact = Vec::new();
    let mut qualified = false;
    for suffix in path_suffixes(candidate) {
        if let Some(targets) = matcher.targets.get(suffix) {
            qualified |= !targets.exact.is_empty() && is_qualified(suffix);
            exact.extend(&targets.exact);
        }
    }
    exact.sort_unstable();
    exact.dedup();
    let mut filename = Vec::new();
    if !qualified {
        let name = candidate.rsplit('/').next().unwrap_or(candidate);
        filename.extend(matcher.filename_targets(name));
        filename.retain(|index| !exact.contains(index));
    }
    (exact, filename)
}

fn path_suffixes(path: &str) -> impl Iterator<Item = &str> {
    std::iter::once(path).chain(path.match_indices('/').map(|(index, _)| &path[index + 1..]))
}

/// Aliases such as `@/`, `~/` or `../` cannot be resolved without the bundler
/// config, so every directory-qualified tail of the prefix is tried as well as
/// the path relative to the source file.
fn prefix_variants(raw: &str, source_dir: &str) -> Vec<String> {
    let mut variants: Vec<String> = path_suffixes(raw)
        .filter(|suffix| !suffix.starts_with('/') && suffix.contains('/'))
        .map(ToOwned::to_owned)
        .collect();
    if !raw.starts_with('/') {
        let mut parts: Vec<&str> = source_dir.split('/').filter(|p| !p.is_empty()).collect();
        for part in raw.split('/') {
            match part {
                "." => {}
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        let resolved = parts.join("/");
        if !resolved.is_empty() {
            variants.push(resolved);
        }
    }
    variants
}

/// Splits a glob into the literal part before its first wildcard and a check for
/// the rest. A path without a wildcard is a directory. A glob that cannot be
/// parsed accepts everything, so an asset is never lost to unknown syntax.
fn split_glob(pattern: &str) -> (String, impl Fn(&str) -> bool) {
    let (prefix, matcher) = match pattern.find(['*', '?', '[', '{']) {
        Some(index) => (
            pattern[..index].to_owned(),
            Glob::new(&pattern[index..])
                .ok()
                .map(|glob| glob.compile_matcher()),
        ),
        None => (format!("{}/", pattern.trim_end_matches('/')), None),
    };
    let keep = move |rest: &str| matcher.as_ref().is_none_or(|glob| glob.is_match(rest));
    (prefix, keep)
}

/// Returns the decoded text and the decoded position of every escape, or `None`
/// when nothing was decoded. Invalid UTF-8 and control characters stay encoded so
/// that line numbers are unaffected.
fn percent_decode(content: &str) -> Option<(String, Vec<usize>)> {
    let mut decoded = String::with_capacity(content.len());
    let mut escapes = Vec::new();
    let mut rest = content;
    while let Some(index) = rest.find('%') {
        decoded.push_str(&rest[..index]);
        rest = &rest[index..];
        let run: Vec<u8> = rest
            .as_bytes()
            .chunks(3)
            .map_while(|chunk| match chunk {
                [b'%', high, low] => {
                    let high = (*high as char).to_digit(16)?;
                    let low = (*low as char).to_digit(16)?;
                    Some((high * 16 + low) as u8)
                }
                _ => None,
            })
            .collect();
        match std::str::from_utf8(&run) {
            Ok(text) if !run.is_empty() && !text.contains(char::is_control) => {
                escapes.extend(decoded.len()..decoded.len() + run.len());
                decoded.push_str(text);
                rest = &rest[run.len() * 3..];
            }
            _ => {
                decoded.push('%');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    (!escapes.is_empty()).then_some((decoded, escapes))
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
