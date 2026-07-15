use assert_cmd::Command;
use asset_sieve::model::{AssetStatus, Manifest};
use std::fs;
use tempfile::tempdir;

fn tiny_png() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0, b'I', b'E', b'N', b'D',
    ]
}

#[test]
fn scan_finds_references_across_supported_source_styles() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("public/icons")).unwrap();
    fs::create_dir_all(project.path().join("src")).unwrap();
    fs::write(project.path().join("public/icons/used.png"), tiny_png()).unwrap();
    fs::write(project.path().join("public/icons/dynamic.png"), tiny_png()).unwrap();
    fs::write(project.path().join("public/icons/unused.png"), tiny_png()).unwrap();
    fs::write(
        project.path().join("src/App.tsx"),
        r#"export const App = () => <img src="/public/icons/used.png" />;
           const icon = asset(`/public/icons/${name}.png`);"#,
    )
    .unwrap();
    let manifest_path = project.path().join("report.json");
    let markdown_path = project.path().join("asset-review.md");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .arg("--markdown-report")
        .arg(&markdown_path)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success()
        .stdout(predicates::str::contains("possibly-used:"))
        .stdout(predicates::str::contains("file(s)"))
        .stdout(predicates::str::contains("total:"));

    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    assert_eq!(
        manifest.summary.total_bytes,
        manifest.summary.used_bytes
            + manifest.summary.possibly_used_bytes
            + manifest.summary.unused_bytes
    );
    let status = |name: &str| {
        manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with(name))
            .unwrap()
            .status
    };
    assert_eq!(status("used.png"), AssetStatus::Used);
    assert_eq!(status("dynamic.png"), AssetStatus::PossiblyUsed);
    assert_eq!(status("unused.png"), AssetStatus::PossiblyUsed);
    let markdown = fs::read_to_string(markdown_path).unwrap();
    assert!(markdown.contains("# Asset Sieve scan report"));
    assert!(markdown.contains("| Status | Files | Size |"));
    assert!(markdown.contains("## Used assets"));
    assert!(markdown.contains("public/icons/used.png"));
}

#[test]
fn delete_is_dry_run_by_default_and_revalidates_hash() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    let unused = project.path().join("assets/unused.png");
    fs::write(&unused, tiny_png()).unwrap();
    let manifest = project.path().join("report.json");
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success();

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .arg("delete")
        .arg("--manifest")
        .arg(&manifest)
        .args(["--progress", "never"])
        .assert()
        .success();
    assert!(unused.exists());

    fs::write(&unused, b"changed content!").unwrap();
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .arg("delete")
        .arg("--manifest")
        .arg(&manifest)
        .args(["--apply", "--yes", "--progress", "never"])
        .assert()
        .failure();
    assert!(unused.exists());
}

#[test]
fn uninstall_is_a_dry_run_by_default() {
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["uninstall", "--cargo", "cargo-that-does-not-exist"])
        .assert()
        .success()
        .stdout(predicates::str::contains("DRY-RUN"))
        .stdout(predicates::str::contains("No files removed"));
}

#[test]
fn gitignore_excludes_assets_and_source_references() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("public")).unwrap();
    fs::create_dir_all(project.path().join("src")).unwrap();
    fs::create_dir_all(project.path().join("ignored")).unwrap();
    fs::write(project.path().join(".gitignore"), "ignored/\n").unwrap();
    fs::write(project.path().join("public/visible.png"), tiny_png()).unwrap();
    fs::write(project.path().join("public/hidden.png"), tiny_png()).unwrap();
    fs::write(project.path().join("ignored/asset.png"), tiny_png()).unwrap();
    fs::write(
        project.path().join("src/app.ts"),
        "const image = '/public/visible.png';",
    )
    .unwrap();
    fs::write(
        project.path().join("ignored/reference.ts"),
        "const image = '/public/hidden.png';",
    )
    .unwrap();
    let manifest_path = project.path().join("report.json");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never"])
        .assert()
        .success();

    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    assert!(manifest
        .assets
        .iter()
        .all(|asset| !asset.path.ends_with("asset.png")));
    assert_eq!(
        manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with("visible.png"))
            .unwrap()
            .status,
        AssetStatus::Used
    );
    assert_eq!(
        manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with("hidden.png"))
            .unwrap()
            .status,
        AssetStatus::Unused
    );
}

#[test]
fn angular_ternary_concatenation_expands_both_asset_variants() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("src/assets/img")).unwrap();
    fs::create_dir_all(project.path().join("src")).unwrap();
    fs::write(
        project.path().join("src/assets/img/il-binding-poslite.svg"),
        "<svg/>",
    )
    .unwrap();
    fs::write(
        project
            .path()
            .join("src/assets/img/il-binding-poslite-mobile.svg"),
        "<svg/>",
    )
    .unwrap();
    fs::write(
        project.path().join("src/assets/img/unrelated.svg"),
        "<svg/>",
    )
    .unwrap();
    fs::write(
        project.path().join("src/app.component.ts"),
        r#"@Component({
  template: `<img [ src ]="resolve('assets/img/il-binding-poslite'+ (isMobile ? '-mobile' : '') +'.svg')">`,
})
export class AppComponent {}"#,
    )
    .unwrap();
    let manifest_path = project.path().join("report.json");
    let markdown_path = project.path().join("review.md");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--asset-dir", "src/assets"])
        .arg("--markdown-report")
        .arg(&markdown_path)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success();

    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    for filename in ["il-binding-poslite.svg", "il-binding-poslite-mobile.svg"] {
        let asset = manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with(filename))
            .unwrap();
        assert_eq!(asset.status, AssetStatus::Used);
        assert!(asset.references.iter().any(|reference| {
            reference.kind == asset_sieve::model::ReferenceKind::StaticExpansion
                && reference.advice_code.as_deref() == Some("DYN-TERNARY-001")
        }));
    }
    assert_eq!(
        manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with("unrelated.svg"))
            .unwrap()
            .status,
        AssetStatus::Unused
    );
    let markdown = fs::read_to_string(markdown_path).unwrap();
    assert!(markdown.contains("## Best-practice advice"));
    assert!(markdown.contains("DYN-TERNARY-001"));
    assert!(markdown.contains("Select complete variant paths"));
}

#[test]
fn dynamic_evaluator_handles_template_unknowns_and_php_concatenation() {
    let project = tempdir().unwrap();
    for directory in ["assets/img", "assets/flags", "assets/other", "src"] {
        fs::create_dir_all(project.path().join(directory)).unwrap();
    }
    for path in [
        "assets/img/user-dark.png",
        "assets/img/user-light.png",
        "assets/img/banner-mobile.webp",
        "assets/img/banner-desktop.webp",
        "assets/flags/id.svg",
        "assets/other/id.svg",
    ] {
        fs::write(project.path().join(path), tiny_png()).unwrap();
    }
    fs::write(
        project.path().join("src/app.tsx"),
        "const avatar = `assets/img/user-${dark ? 'dark' : 'light'}.png`;\nconst flag = `assets/flags/${locale}.svg`;",
    )
    .unwrap();
    fs::write(
        project.path().join("src/view.php"),
        "$banner = 'assets/img/banner-' . ($mobile ? 'mobile' : 'desktop') . '.webp';",
    )
    .unwrap();
    let manifest_path = project.path().join("report.json");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success();

    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    let status = |path: &str| {
        manifest
            .assets
            .iter()
            .find(|asset| asset.path.ends_with(path))
            .unwrap()
            .status
    };
    for used in [
        "user-dark.png",
        "user-light.png",
        "banner-mobile.webp",
        "banner-desktop.webp",
    ] {
        assert_eq!(status(used), AssetStatus::Used);
    }
    assert_eq!(status("assets/flags/id.svg"), AssetStatus::PossiblyUsed);
    assert_eq!(status("assets/other/id.svg"), AssetStatus::Unused);
}
