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
use ignore::WalkBuilder;
use rayon::prelude::*;
use regex::Regex;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, IsTerminal, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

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
    "kts",
    "gradle",
    "cs",
    "dart",
    "swift",
    "plist",
    "storyboard",
    "xib",
    "pbxproj",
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
    ensure_gitignore_or_prompt(&root, args, &mut exclude_patterns)?;
    let excludes = Arc::new(compile_excludes(&exclude_patterns)?);
    let custom_exts: HashSet<String> = args
        .asset_extensions
        .iter()
        .map(|e| normalize_ext(e))
        .collect();
    let roots = asset_roots(&root, &args.asset_dirs)?;
    let assets = discover_assets(&root, &roots, &excludes, &custom_exts, args)?;
    let asset_paths: HashSet<PathBuf> = assets.iter().map(|a| a.absolute.clone()).collect();
    let mut generated_outputs = HashSet::new();
    if !args.no_manifest {
        generated_outputs.insert(resolve_output_path(&args.manifest)?);
    }
    if let Some(path) = &args.markdown_report {
        generated_outputs.insert(resolve_output_path(path)?);
    }
    let custom_source_exts: HashSet<String> = args
        .source_extensions
        .iter()
        .map(|e| normalize_ext(e))
        .collect();
    let sources = discover_sources(
        &root,
        &excludes,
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
    propagate_flutter_resolution_variants(&mut records);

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
    excludes: &Arc<GlobSet>,
    custom: &HashSet<String>,
    args: &ScanArgs,
) -> Result<Vec<AssetCandidate>> {
    let scoped_roots = (!args.asset_dirs.is_empty()).then(|| Arc::new(roots.to_vec()));
    let mut paths = Vec::new();
    for entry in build_walker(root, Arc::clone(excludes), scoped_roots, args) {
        let entry = entry.with_context(|| format!("failed while walking {}", root.display()))?;
        if entry.file_type().is_some_and(|ft| ft.is_file()) {
            paths.push(entry.into_path());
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
    excludes: &Arc<GlobSet>,
    assets: &HashSet<PathBuf>,
    generated_outputs: &HashSet<PathBuf>,
    custom: &HashSet<String>,
    args: &ScanArgs,
) -> Result<Vec<PathBuf>> {
    let output_names: HashSet<&std::ffi::OsStr> = generated_outputs
        .iter()
        .filter_map(|p| p.file_name())
        .collect();
    let mut sources = Vec::new();
    for entry in build_walker(root, Arc::clone(excludes), None, args) {
        let entry = entry.context("failed while discovering source files")?;
        if !entry.file_type().is_some_and(|ft| ft.is_file())
            || assets.contains(entry.path())
            || is_generated_output(
                entry.path(),
                generated_outputs,
                &output_names,
                args.follow_links,
            )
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AndroidMatchKind {
    AtRef,
    PackageAtRef,
    ResourceUriRef,
    AndroidResourceUriRef,
    RRef,
    QuotedTyped,
    QuotedBare,
}

struct AndroidPattern {
    text: String,
    kind: AndroidMatchKind,
    assets: Vec<usize>,
}

struct AndroidResourceMatcher {
    automaton: AhoCorasick,
    patterns: Vec<AndroidPattern>,
}

impl AndroidResourceMatcher {
    fn new(assets: &[AssetCandidate]) -> Result<Option<Self>> {
        let mut typed: BTreeMap<(&'static str, String), Vec<usize>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, asset) in assets.iter().enumerate() {
            if let Some((res_type, res_name)) = android_resource_info(&asset.relative) {
                typed
                    .entry((res_type, res_name.clone()))
                    .or_default()
                    .push(index);
                by_name.entry(res_name).or_default().push(index);
            }
        }
        if typed.is_empty() {
            return Ok(None);
        }
        let mut patterns = Vec::new();
        for ((res_type, res_name), indices) in typed {
            patterns.push(AndroidPattern {
                text: format!("@{res_type}/{res_name}"),
                kind: AndroidMatchKind::AtRef,
                assets: indices.clone(),
            });
            patterns.push(AndroidPattern {
                text: format!(":{res_type}/{res_name}"),
                kind: AndroidMatchKind::PackageAtRef,
                assets: indices.clone(),
            });
            patterns.push(AndroidPattern {
                text: format!("resource://{res_type}/{res_name}"),
                kind: AndroidMatchKind::ResourceUriRef,
                assets: indices.clone(),
            });
            patterns.push(AndroidPattern {
                text: format!("/{res_type}/{res_name}"),
                kind: AndroidMatchKind::AndroidResourceUriRef,
                assets: indices.clone(),
            });
            patterns.push(AndroidPattern {
                text: format!("R.{res_type}.{res_name}"),
                kind: AndroidMatchKind::RRef,
                assets: indices.clone(),
            });
            for quote in ['\'', '"', '`'] {
                patterns.push(AndroidPattern {
                    text: format!("{quote}{res_type}/{res_name}{quote}"),
                    kind: AndroidMatchKind::QuotedTyped,
                    assets: indices.clone(),
                });
            }
        }
        for (res_name, indices) in by_name {
            for quote in ['\'', '"', '`'] {
                patterns.push(AndroidPattern {
                    text: format!("{quote}{res_name}{quote}"),
                    kind: AndroidMatchKind::QuotedBare,
                    assets: indices.clone(),
                });
            }
        }
        let texts: Vec<&str> = patterns.iter().map(|p| p.text.as_str()).collect();
        let automaton = AhoCorasick::new(texts).context("cannot build Android resource matcher")?;
        Ok(Some(Self {
            automaton,
            patterns,
        }))
    }
}

struct AssetMatcher {
    automaton: AhoCorasick,
    patterns: Vec<String>,
    targets: BTreeMap<String, PatternTargets>,
    aliases: Vec<Vec<String>>,
    android: Option<AndroidResourceMatcher>,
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
            android: AndroidResourceMatcher::new(assets)?,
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
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension == "json" && is_asset_sieve_manifest(&original_content) {
        return Ok(Vec::new());
    }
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
    if let Some(android) = &matcher.android {
        find_android_references(&content, android, &mut refs);
    }

    let eval_output = dynamic::evaluate_candidates(&original_content, &extension);
    for evaluated in &eval_output.references {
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
        if eval_output
            .skip_interpolation_spans
            .iter()
            .any(|&(start, end)| whole.start() >= start && whole.end() <= end)
        {
            continue;
        }
        let continues = content[whole.end()..].starts_with(['$', '{', '%', '<', '#']);
        let suffix = if continues { "" } else { &capture[2] };
        let has_no_suffix = !continues && capture[2].is_empty();
        if dynamic::is_pure_relative_traversal(&capture[1])
            && has_no_suffix
            && dynamic::is_navigation_context(&content, whole.start())
        {
            continue;
        }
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

fn android_resource_info(relative: &Path) -> Option<(&'static str, String)> {
    let parts: Vec<String> = relative
        .components()
        .filter_map(|c| match c {
            Component::Normal(v) => Some(v.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.len() < 3 || parts[parts.len() - 3] != "res" {
        return None;
    }
    let dir = parts[parts.len() - 2].as_str();
    let res_type = if dir == "drawable" || dir.starts_with("drawable-") {
        "drawable"
    } else if dir == "mipmap" || dir.starts_with("mipmap-") {
        "mipmap"
    } else {
        return None;
    };
    let name = parts[parts.len() - 1].split('.').next().unwrap_or("");
    (!name.is_empty()).then(|| (res_type, name.to_owned()))
}

fn find_android_references(
    content: &str,
    matcher: &AndroidResourceMatcher,
    refs: &mut SourceReferences,
) {
    for hit in matcher.automaton.find_overlapping_iter(content) {
        let pattern = &matcher.patterns[hit.pattern().as_usize()];
        let before = content[..hit.start()].chars().next_back();
        let after = content[hit.end()..].chars().next();
        let valid_after_resource =
            !after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '.'));
        let (valid, match_start, matched_text) = match pattern.kind {
            AndroidMatchKind::AtRef => (
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && valid_after_resource,
                hit.start(),
                pattern.text.as_str(),
            ),
            AndroidMatchKind::PackageAtRef => {
                match android_package_at_start(content, hit.start()) {
                    Some(at_start) if valid_after_resource => {
                        (true, at_start, &content[at_start..hit.end()])
                    }
                    _ => (false, hit.start(), pattern.text.as_str()),
                }
            }
            AndroidMatchKind::ResourceUriRef => (
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && valid_after_resource,
                hit.start(),
                pattern.text.as_str(),
            ),
            AndroidMatchKind::AndroidResourceUriRef => {
                match android_resource_uri_start(content, hit.start()) {
                    Some(uri_start) if valid_after_resource => {
                        (true, uri_start, &content[uri_start..hit.end()])
                    }
                    _ => (false, hit.start(), pattern.text.as_str()),
                }
            }
            AndroidMatchKind::RRef => (
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_'),
                hit.start(),
                pattern.text.as_str(),
            ),
            AndroidMatchKind::QuotedTyped | AndroidMatchKind::QuotedBare => {
                (true, hit.start(), pattern.text.as_str())
            }
        };
        if !valid {
            continue;
        }
        let kind = match pattern.kind {
            AndroidMatchKind::AtRef
            | AndroidMatchKind::PackageAtRef
            | AndroidMatchKind::ResourceUriRef
            | AndroidMatchKind::AndroidResourceUriRef
            | AndroidMatchKind::RRef => ReferenceKind::Exact,
            AndroidMatchKind::QuotedTyped | AndroidMatchKind::QuotedBare => {
                ReferenceKind::FilenameOnly
            }
        };
        refs.push(
            pattern.assets.iter().copied(),
            match_start,
            kind,
            matched_text,
            None,
        );
    }
}

/// Checks that `colon_pos` is immediately preceded by `@<package>` (excluding
/// Android framework `@android:`) and returns the byte offset of `@`.
fn android_package_at_start(content: &str, colon_pos: usize) -> Option<usize> {
    let prefix = &content[..colon_pos];
    let pkg_start = prefix
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(0, |index| index + 1);
    let pkg = &prefix[pkg_start..];
    if pkg.is_empty() || pkg == "android" || pkg_start == 0 {
        return None;
    }
    let at_pos = pkg_start - 1;
    if prefix.as_bytes()[at_pos] != b'@' {
        return None;
    }
    let before_at = prefix[..at_pos].chars().next_back();
    if before_at.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some(at_pos)
}

/// Checks that `slash_pos` is immediately preceded by `android.resource://<pkg>`
/// and returns the byte offset of `android.resource://`.
fn android_resource_uri_start(content: &str, slash_pos: usize) -> Option<usize> {
    const SCHEME: &str = "android.resource://";
    let prefix = &content[..slash_pos];
    let pkg_start = prefix
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(0, |index| index + 1);
    if pkg_start == slash_pos {
        return None;
    }
    let before_pkg = &prefix[..pkg_start];
    let head = before_pkg.strip_suffix(SCHEME)?;
    let before_scheme = head.chars().next_back();
    if before_scheme.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some(head.len())
}

#[derive(serde::Deserialize)]
struct ManifestProbe {
    schema_version: u32,
    tool_version: String,
    generated_at: String,
    root: PathBuf,
    summary: ManifestSummaryProbe,
    assets: Vec<ManifestAssetProbe>,
}

#[derive(serde::Deserialize)]
struct ManifestSummaryProbe {
    assets: usize,
    used: usize,
    possibly_used: usize,
    unused: usize,
}

#[derive(serde::Deserialize)]
struct ManifestAssetProbe {
    path: PathBuf,
    fingerprint: String,
    status: AssetStatus,
}

fn is_asset_sieve_manifest(content: &str) -> bool {
    if !(content.contains("\"schema_version\"")
        && content.contains("\"tool_version\"")
        && content.contains("\"possibly_used\""))
    {
        return false;
    }
    let Ok(probe) = serde_json::from_str::<ManifestProbe>(content) else {
        return false;
    };
    probe.schema_version >= 1
        && !probe.tool_version.is_empty()
        && !probe.generated_at.is_empty()
        && !probe.root.as_os_str().is_empty()
        && probe.summary.used + probe.summary.possibly_used + probe.summary.unused
            == probe.summary.assets
        && probe.assets.iter().all(|asset| {
            !asset.path.as_os_str().is_empty()
                && !asset.fingerprint.is_empty()
                && matches!(
                    asset.status,
                    AssetStatus::Used | AssetStatus::PossiblyUsed | AssetStatus::Unused
                )
        })
}

fn propagate_flutter_resolution_variants(records: &mut [AssetRecord]) {
    let index_by_path: HashMap<String, usize> = records
        .iter()
        .enumerate()
        .map(|(index, record)| (slash_path(&record.path), index))
        .collect();
    let mut updates: Vec<(usize, AssetStatus, Reference)> = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let Some(base_path) = flutter_base_asset_path(&record.path) else {
            continue;
        };
        let Some(&base_index) = index_by_path.get(&base_path) else {
            continue;
        };
        let base = &records[base_index];
        if base.status == AssetStatus::Unused {
            continue;
        }
        let Some(base_ref) = primary_reference(base) else {
            continue;
        };
        let derived = Reference {
            source: base_ref.source.clone(),
            line: base_ref.line,
            column: base_ref.column,
            kind: ReferenceKind::ResolutionVariant,
            matched_text: format!("resolution variant of {base_path}"),
            advice_code: base_ref.advice_code.clone(),
        };
        updates.push((index, base.status, derived));
    }
    for (index, base_status, derived) in updates {
        let record = &mut records[index];
        if status_rank(base_status) > status_rank(record.status) {
            record.status = base_status;
        }
        record.references.push(derived);
        record.references.sort_by(|a, b| {
            (&a.source, a.line, a.column, a.kind).cmp(&(&b.source, b.line, b.column, b.kind))
        });
        record.references.dedup_by(|a, b| {
            a.source == b.source && a.line == b.line && a.column == b.column && a.kind == b.kind
        });
    }
}

fn primary_reference(asset: &AssetRecord) -> Option<&Reference> {
    if asset.status == AssetStatus::Used {
        asset
            .references
            .iter()
            .find(|r| {
                matches!(
                    r.kind,
                    ReferenceKind::Exact | ReferenceKind::StaticExpansion
                )
            })
            .or_else(|| asset.references.first())
    } else {
        asset.references.first()
    }
}

fn status_rank(status: AssetStatus) -> u8 {
    match status {
        AssetStatus::Unused => 0,
        AssetStatus::PossiblyUsed => 1,
        AssetStatus::Used => 2,
    }
}

fn flutter_base_asset_path(relative: &Path) -> Option<String> {
    let slash = slash_path(relative);
    let parts: Vec<&str> = slash.split('/').collect();
    if parts.len() < 2 || !is_flutter_resolution_dir(parts[parts.len() - 2]) {
        return None;
    }
    let mut base = parts[..parts.len() - 2].to_vec();
    base.push(parts[parts.len() - 1]);
    Some(base.join("/"))
}

fn is_flutter_resolution_dir(segment: &str) -> bool {
    let Some(scale) = segment.strip_suffix('x') else {
        return false;
    };
    if scale.is_empty() || !scale.chars().any(|c| c.is_ascii_digit() && c != '0') {
        return false;
    }
    match scale.split_once('.') {
        Some((whole, frac)) => {
            !whole.is_empty()
                && !frac.is_empty()
                && whole.chars().all(|c| c.is_ascii_digit())
                && frac.chars().all(|c| c.is_ascii_digit())
        }
        None => scale.chars().all(|c| c.is_ascii_digit()),
    }
}

/// Output paths (`--manifest`, `--markdown-report`) are written relative to CWD,
/// not `root`. Canonicalize the deepest existing ancestor so symlinked roots
/// such as `/tmp` -> `/private/tmp` match walked paths even before the file exists.
fn resolve_output_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("cannot determine current working directory")?
            .join(path)
    };
    Ok(canonicalize_maybe_missing(&absolute))
}

fn canonicalize_maybe_missing(path: &Path) -> PathBuf {
    let normalized = lexical_normalize(path);
    if let Ok(canonical) = fs::canonicalize(&normalized) {
        return canonical;
    }
    let mut missing = Vec::new();
    let mut cursor = normalized.as_path();
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            missing.push(name.to_os_string());
        }
        if let Ok(canonical_parent) = fs::canonicalize(parent) {
            let mut resolved = canonical_parent;
            for component in missing.into_iter().rev() {
                resolved.push(component);
            }
            return resolved;
        }
        cursor = parent;
    }
    normalized
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn is_generated_output(
    entry_path: &Path,
    outputs: &HashSet<PathBuf>,
    output_names: &HashSet<&std::ffi::OsStr>,
    follow_links: bool,
) -> bool {
    if outputs.contains(entry_path) {
        return true;
    }
    if follow_links
        && entry_path
            .file_name()
            .is_some_and(|name| output_names.contains(name))
    {
        if let Ok(canonical) = fs::canonicalize(entry_path) {
            return outputs.contains(&canonical);
        }
    }
    false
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
    // Recursive defaults prune VCS/dependency/graph dirs at any monorepo depth.
    // `target` is intentionally root-only so source folders like `src/target/` stay scanned.
    for default in [
        ".git",
        ".git/**",
        "**/.git",
        "**/.git/**",
        "node_modules",
        "node_modules/**",
        "**/node_modules",
        "**/node_modules/**",
        "graphify-out",
        "graphify-out/**",
        "**/graphify-out",
        "**/graphify-out/**",
        "target",
        "target/**",
        ".asset-sieve.json",
    ] {
        builder.add(Glob::new(default)?);
    }
    for pattern in patterns {
        let trimmed = pattern.trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        builder
            .add(Glob::new(trimmed).with_context(|| format!("invalid exclude glob `{pattern}`"))?);
        if let Some(dir_prefix) = trimmed.strip_suffix("/**") {
            if !dir_prefix.is_empty() {
                builder.add(
                    Glob::new(dir_prefix)
                        .with_context(|| format!("invalid exclude glob `{pattern}`"))?,
                );
            }
        } else if !trimmed.contains(['*', '?', '[', '{']) {
            builder.add(
                Glob::new(&format!("{trimmed}/**"))
                    .with_context(|| format!("invalid exclude glob `{pattern}`"))?,
            );
        }
    }
    Ok(builder.build()?)
}

fn ensure_gitignore_or_prompt(
    root: &Path,
    args: &ScanArgs,
    exclude_patterns: &mut Vec<String>,
) -> Result<()> {
    if root.join(".gitignore").is_file()
        || args.continue_without_gitignore
        || !exclude_patterns.is_empty()
    {
        return Ok(());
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
        "y" | "yes" => Ok(()),
        "" | "n" | "no" => {
            bail!("scan cancelled: no .gitignore and no exclusion choice was provided")
        }
        _ => {
            let values = parse_exclude_value(response);
            if values.is_empty() {
                bail!("scan cancelled: exclusion list was empty");
            }
            exclude_patterns.extend(values);
            Ok(())
        }
    }
}

fn build_walker(
    root: &Path,
    excludes: Arc<GlobSet>,
    asset_roots: Option<Arc<Vec<PathBuf>>>,
    args: &ScanArgs,
) -> ignore::Walk {
    let mut builder = WalkBuilder::new(root);
    builder
        .standard_filters(false)
        // Handle hidden filtering in `filter_entry` so explicit hidden `--asset-dir`
        // paths (such as `.storybook/img`) are traversed while other hidden entries stay skipped.
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_global(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(args.follow_links);
    let root_owned = root.to_path_buf();
    let include_hidden = args.hidden;
    builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let path = entry.path();
        let relative = path.strip_prefix(&root_owned).unwrap_or(path);
        if excludes.is_match(relative) {
            return false;
        }
        if !include_hidden && entry.file_name().to_string_lossy().starts_with('.') {
            let allowed_for_asset_root = asset_roots
                .as_ref()
                .is_some_and(|roots| roots.iter().any(|r| r.starts_with(path)));
            if !allowed_for_asset_root {
                return false;
            }
        }
        if let Some(roots) = &asset_roots {
            let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
            if is_dir {
                return roots
                    .iter()
                    .any(|r| r.starts_with(path) || path.starts_with(r));
            }
            return roots.iter().any(|r| path.starts_with(r));
        }
        true
    });
    builder.build()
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
