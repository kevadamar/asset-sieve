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
        project.path().join("src/assets/img/welcome-card.svg"),
        "<svg/>",
    )
    .unwrap();
    fs::write(
        project
            .path()
            .join("src/assets/img/welcome-card-mobile.svg"),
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
  template: `<img [ src ]="resolve('assets/img/welcome-card'+ (isMobile ? '-mobile' : '') +'.svg')">`,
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
    for filename in ["welcome-card.svg", "welcome-card-mobile.svg"] {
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

fn scan_files(files: &[(&str, &str)], extra: &[&str]) -> Manifest {
    let project = tempdir().unwrap();
    for (path, content) in files {
        let path = project.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let manifest = project.path().join(".asset-sieve.json");
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .arg("scan")
        .arg(project.path())
        .arg("--manifest")
        .arg(&manifest)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .args(extra)
        .assert()
        .success();
    serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap()
}

fn status_of(manifest: &Manifest, path: &str) -> AssetStatus {
    manifest
        .assets
        .iter()
        .find(|asset| asset.path == std::path::Path::new(path))
        .unwrap()
        .status
}

#[test]
fn referenced_assets_are_never_unused() {
    use AssetStatus::{PossiblyUsed, Used};
    let flag = "src/assets/flags/id-x.svg";
    let cases = [
        (
            "src/logo.png",
            "src/a.tsx",
            "import logo from './logo.png'",
            PossiblyUsed,
        ),
        (
            "css/bg.png",
            "css/a.css",
            "a{background:url(bg.png)}",
            PossiblyUsed,
        ),
        (
            "public/logo.png",
            "src/a.html",
            r#"<img src="/logo.png">"#,
            PossiblyUsed,
        ),
        (
            "img/my logo.png",
            "a.html",
            r#"<img src="img/my%20logo.png">"#,
            Used,
        ),
        ("img/é/a-b.png", "a.js", "x = 'img/é/a' + '-b.png'", Used),
        (
            "src/i-x.png",
            "src/a.js",
            "x = './i' + '-x.png'",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `../assets/flags/${l}.svg`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `@/assets/flags/${l}.svg`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `${base}/flags/${l}.svg`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `assets/flags/${file}`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `assets/flags/${l}-x.svg`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "const f = `assets/${dir}/${l}.svg`",
            PossiblyUsed,
        ),
        (
            flag,
            "src/assets/flags/a.ts",
            "new URL(`./${l}.svg`, import.meta.url)",
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.tsx",
            r#"<img className="x" src={`assets/flags/${l}.svg`} />"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.tsx",
            r#"<img alt="x" src={'assets/flags/' + l + '.svg'} />"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.tsx",
            r#"<p>Don't</p><img alt="x" src={'assets/flags/' + l} />"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.html",
            r#"<img src="assets/flags/{{ code }}.svg">"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.php",
            r#"echo "assets/flags/$code.svg";"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.php",
            r#"<img src="assets/flags/<?= $code ?>.svg">"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.go",
            r#"fmt.Sprintf("assets/flags/%s.svg", code)"#,
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.go",
            "//go:embed assets\nvar files embed.FS",
            PossiblyUsed,
        ),
        (
            flag,
            "src/assets/flags/a.go",
            "//go:embed *.svg\nvar files embed.FS",
            PossiblyUsed,
        ),
        (
            flag,
            "src/c/a.ts",
            "import.meta.glob('../assets/flags/*.svg')",
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.ts",
            "import.meta.glob(['./z/*.svg', './assets/flags/*.svg'])",
            PossiblyUsed,
        ),
        (
            flag,
            "src/a.js",
            r"require.context('./assets/flags', false, /\.svg$/)",
            PossiblyUsed,
        ),
        (flag, "src/a.twig", "assets/flags/id-x.svg", Used),
        (flag, "src/a.py", "'assets/flags/id-x.svg'", Used),
    ];
    for (asset, source, code, expected) in cases {
        let manifest = scan_files(&[(asset, "<svg/>"), (source, code)], &[]);
        assert_eq!(status_of(&manifest, asset), expected, "{source}: {code}");
    }
}

#[test]
fn globs_only_hold_the_files_they_can_match() {
    let assets = [("src/img/a.svg", "a"), ("src/img/b.png", "b")];
    let cases = [
        (r"require.context('./', true, /\.spec\.ts$/)", false, false),
        (r"require.context('./', true, /\.(svg|gif)$/)", true, false),
        (
            r"require.context('./img', true, /^\.\/[^/]+\.SVG$/i)",
            true,
            false,
        ),
        (r"require.context('./img', true, filter)", true, true),
        (r"require.context('./img', true, /(?!x)\.svg$/)", true, true),
        ("import.meta.glob('./**/*.stories.tsx')", false, false),
        ("import.meta.glob('./**/*.{svg,gif}')", true, false),
        ("import.meta.glob('./img/*')", true, true),
    ];
    for (code, svg, png) in cases {
        let manifest = scan_files(&[&assets[..], &[("src/a.ts", code)]].concat(), &[]);
        for (path, held) in [("src/img/a.svg", svg), ("src/img/b.png", png)] {
            let expected = if held {
                AssetStatus::PossiblyUsed
            } else {
                AssetStatus::Unused
            };
            assert_eq!(status_of(&manifest, path), expected, "{path}: {code}");
        }
    }
}

#[test]
fn longer_filename_is_found_when_a_shorter_asset_is_its_prefix() {
    let manifest = scan_files(
        &[
            ("img/x.png", "a"),
            ("img/x.png.webp", "b"),
            ("a.html", r#"<img src="img/x.png.webp">"#),
        ],
        &[],
    );
    assert_eq!(status_of(&manifest, "img/x.png.webp"), AssetStatus::Used);
    assert_eq!(status_of(&manifest, "img/x.png"), AssetStatus::Unused);
}

#[test]
fn filename_match_holds_every_candidate_unless_the_path_is_qualified() {
    let assets = [
        ("logo.png", "a"),
        ("src/logo.png", "b"),
        ("old/img/logo.png", "c"),
    ];
    let bare = scan_files(
        &[&assets[..], &[("src/a.ts", "import l from './logo.png'")]].concat(),
        &[],
    );
    assert_eq!(status_of(&bare, "src/logo.png"), AssetStatus::PossiblyUsed);
    assert_eq!(
        status_of(&bare, "old/img/logo.png"),
        AssetStatus::PossiblyUsed
    );

    let qualified = scan_files(
        &[&assets[..], &[("a.ts", "import l from './src/logo.png'")]].concat(),
        &[],
    );
    assert_eq!(status_of(&qualified, "src/logo.png"), AssetStatus::Used);
    assert_eq!(
        status_of(&qualified, "old/img/logo.png"),
        AssetStatus::Unused
    );
}

#[test]
fn source_ext_adds_reference_files_and_escapes_keep_columns() {
    let files = [("img/a b.png", "a"), ("a.tpl", "%20 img/a%20b.png")];
    assert_eq!(
        status_of(&scan_files(&files, &[]), "img/a b.png"),
        AssetStatus::Unused
    );
    let manifest = scan_files(&files, &["--source-ext", "tpl"]);
    let asset = &manifest.assets[0];
    assert_eq!(asset.status, AssetStatus::Used);
    assert_eq!(
        (asset.references[0].line, asset.references[0].column),
        (1, 5)
    );
}
