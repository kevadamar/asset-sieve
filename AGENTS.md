# AGENTS.md

Guide for AI coding agents and contributors using or modifying `asset-sieve`.

## Safe Cleanup Workflow

Always follow this sequence when cleaning up assets in a repository:

1. **Scan** (read-only first with `--no-manifest`, or write the manifest to a temp path):
   ```bash
   asset-sieve scan . --no-manifest --format manifest --progress never
   ```
   When preparing a deletion pass, write the manifest outside the target repo:
   ```bash
   asset-sieve scan /path/to/repo --manifest /tmp/asset-sieve.json --format manifest --progress never
   ```
2. **Review** `unused` entries manually (especially newly flagged assets, dynamic loaders, server-side/API references, or external tooling folders).
3. **Dry-run delete** (default behavior — never modifies files):
   ```bash
   asset-sieve delete --manifest /tmp/asset-sieve.json --format json --progress never
   ```
4. **Human approval**: Present the exact `selected` paths and `selected_bytes` to the user and wait for explicit confirmation before applying.
5. **Apply** only after approval:
   ```bash
   asset-sieve delete --manifest /tmp/asset-sieve.json --apply --yes --format json --progress never
   ```
6. **Verify**: Re-run scan (`--no-manifest`), run project tests/build, and check `git status --short`.

## Copy-Paste Commands

```bash
# Read-only full manifest JSON to stdout (no file written to repo)
asset-sieve scan . --no-manifest --format manifest --progress never

# Read-only unused-only listing with full summary preserved
asset-sieve scan . --no-manifest --format manifest --status unused --progress never

# Non-interactive scan when root has no .gitignore
asset-sieve scan . --no-manifest --format manifest --continue-without-gitignore --progress never

# Exclude non-app directories (e.g. local AI/docs playbooks)
asset-sieve scan . --no-manifest --format manifest --exclude 'claude-playbook/**' --progress never

# Scoped asset audit
asset-sieve scan . --asset-dir src/assets --asset-dir public --no-manifest --format manifest --progress never

# Dry-run delete with size & extension filters as JSON
asset-sieve delete --manifest /tmp/asset-sieve.json --ext png,webp --min-size 100KB --format json --progress never
```

## Output Contract & JSON Schemas

- In JSON modes (`scan --format json`, `scan --format manifest`, `delete --format json`), **stdout contains exactly one valid JSON document**. Progress, manifest-written notices, and errors go to **stderr**.
- Results are deterministically sorted by relative `path`.
- When `stdin` is not a terminal and root has no `.gitignore`, `scan` exits non-zero immediately without prompting; pass `--continue-without-gitignore` or `--exclude`.

### `scan --format manifest` (schema v5)
```json
{
  "schema_version": 5,
  "tool_version": "0.4.0",
  "generated_at": "2026-01-01T00:00:00+00:00",
  "root": "/canonical/path/to/repo",
  "summary": {
    "assets": 10,
    "used": 6,
    "possibly_used": 2,
    "unused": 2,
    "used_bytes": 120000,
    "possibly_used_bytes": 30000,
    "unused_bytes": 15000,
    "total_bytes": 165000,
    "source_files": 250
  },
  "assets": [
    {
      "path": "assets/logo.png",
      "extension": "png",
      "mime": "image/png",
      "size_bytes": 1024,
      "modified_unix_ms": 1700000000000,
      "fingerprint": "<blake3-hex>",
      "status": "used",
      "references": [
        {
          "source": "src/app.ts",
          "line": 12,
          "column": 18,
          "kind": "exact",
          "matched_text": "assets/logo.png"
        }
      ]
    }
  ]
}
```
- `--status` filters `assets` while keeping `summary` complete.
- `references[].kind` values: `exact`, `static_expansion`, `dynamic_pattern`, `filename_only`, `resolution_variant`. Optional `advice_code` (string) is included when dynamic-pattern refactoring advice applies.
- Unfiltered `--format manifest` output can be saved directly and passed to `delete --manifest`.
- Legacy `--format json` remains a bare JSON array of `AssetRecord` items.

### `delete --format json`
```json
{
  "schema_version": 5,
  "dry_run": true,
  "root": "/canonical/path/to/repo",
  "selected": [
    { "path": "assets/old.png", "size_bytes": 4096, "extension": "png" }
  ],
  "selected_bytes": 4096,
  "deleted": [],
  "freed_bytes": 0,
  "failures": []
}
```
- On partial deletion failure, the complete JSON object (with `deleted`, `freed_bytes`, and `failures: [{path, reason}]`) is still printed to stdout before exiting non-zero.

## Status Semantics

- `used`: Exact static reference, finite static expansion, Android typed resource (`@drawable/`, `@mipmap/`, `R.drawable.`, `R.mipmap.`), or Flutter resolution variant inheriting `used`. Never deletable.
- `possibly_used` (`possibly-used` in CLI/table): Dynamic pattern, glob/embed, bare filename, quoted bare Android resource name, or Flutter resolution variant inheriting `possibly-used`. Never deletable.
- `unused`: No static, dynamic, Android, or Flutter variant reference detected. Eligible for `delete` after manual review and revalidation.

## Exit Codes

- `0`: Operation succeeded (`delete` without `--apply` is always a dry-run).
- Non-zero: Invalid arguments (including `--no-manifest` combined with `--manifest`), missing `.gitignore` in non-TTY without `--continue-without-gitignore`/`--exclude`, unreadable root/files, stale or unsupported manifest schema (v4 and below are rejected), or one or more deletion failures.

## Hard Rules for Agents

- **Never run `asset-sieve delete --apply --yes` without explicit human approval.**
- **Never manually delete `possibly-used` assets** unless a human verified they are dead; `asset-sieve` intentionally holds ambiguous dynamic patterns conservatively.
- **Never ignore a schema mismatch error** — re-run `asset-sieve scan` to generate a fresh v5 manifest.
- **Avoid polluting target repos**: use `--no-manifest` for audits, and write any saved outputs (`--manifest`, `--markdown-report`, or redirected `scan --format json` / `delete --format json` files) outside the target repo (e.g. `/tmp/<name>.json`) so stale report files are never scanned as references later.

## Stack Tips

- **Monorepos**: Nested `.gitignore` files and `.git/info/exclude` are honored automatically. However, scanning from a monorepo root can still allow generic dynamic patterns in one app (e.g. `api/` using `/assets/{id}`) to hold assets in a sibling app (e.g. `frontend/`). Scan each app directory separately (`asset-sieve scan repo/frontend ...`) for actionable cleanup lists.
- **Flutter**: Resolution variants (`1.5x/`, `2.0x/`, `3.0x/`, `2x/`, etc.) inherit `used`/`possibly-used` from their base asset, and finite Dart ternaries inside `'...'`/`"..."` expand statically. Use `--exclude` for non-app directories (e.g. `--exclude 'claude-playbook/**'`) that contain unrelated scripts or reference images.
- **Android**: Resources under `**/res/{drawable,mipmap}[-qualifier]/` are matched by resource name without extension or qualifier (`bg.9.png` -> `bg`) via `@drawable/x`, `@mipmap/x`, `@<pkg>:drawable/x`, `resource://drawable/x`, `android.resource://<pkg>/drawable/x`, `R.drawable.x`, `R.mipmap.x` (`used`), and quoted names like `'mipmap/x'`, `AndroidInitializationSettings('ic_stat')`, or `getIdentifier("ic_stat", ...)` (`possibly-used`).
- **Tracked files matching `.gitignore`**: Discovery evaluates `.gitignore` / nested `.gitignore` / `.git/info/exclude` directly rather than querying the Git index. If a repo has tracked files that match an ignore rule, those files are skipped during scan (verify with `git ls-files -ci --exclude-standard` when auditing).

## Contributor Build & Test Commands

```bash
cargo fmt -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --locked --release
```
