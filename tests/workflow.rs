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

#[test]
fn android_resources_and_mobile_config_sources_are_detected_safely() {
    let files = [
        ("android/app/src/main/res/mipmap-hdpi/ic_launcher.png", "a"),
        ("android/app/src/main/res/mipmap-xhdpi/ic_launcher.png", "b"),
        ("android/app/src/main/res/drawable-hdpi/ic_stat.png", "c"),
        ("android/app/src/main/res/drawable-xhdpi/ic_stat.png", "d"),
        ("android/app/src/main/res/drawable-hdpi/ic_notify.png", "e"),
        ("android/app/src/main/res/drawable-mdpi/bg.9.png", "f"),
        ("android/app/src/main/res/drawable-hdpi/icon.png", "g"),
        ("android/app/src/main/res/drawable-hdpi/icon_big.png", "h"),
        ("android/app/src/main/res/drawable-hdpi/orphan_res.png", "i"),
        ("android/app/src/main/res/mipmap-hdpi/same_name.png", "j"),
        ("android/app/src/main/res/drawable-hdpi/same_name.png", "k"),
        ("android/app/res_gradle.png", "l"),
        ("ios/Runner/splash.png", "m"),
        (
            "android/app/src/main/AndroidManifest.xml",
            r#"<application android:icon="@mipmap/ic_launcher">
                <meta-data android:resource="@drawable/icon" />
               </application>"#,
        ),
        (
            "android/app/src/main/MainActivity.kt",
            r#"val a = R.drawable.bg
               val b = com.example.R.mipmap.same_name
               val c = resources.getIdentifier("ic_notify", "drawable", packageName)"#,
        ),
        (
            "lib/main.dart",
            "const init = AndroidInitializationSettings('ic_stat');",
        ),
        (
            "android/app/build.gradle.kts",
            r#"val logo = "android/app/res_gradle.png""#,
        ),
        (
            "ios/Runner/Info.plist",
            "<string>ios/Runner/splash.png</string>",
        ),
    ];

    let manifest = scan_files(&files, &[]);
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/mipmap-hdpi/ic_launcher.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/mipmap-xhdpi/ic_launcher.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(&manifest, "android/app/src/main/res/drawable-mdpi/bg.9.png"),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(&manifest, "android/app/src/main/res/drawable-hdpi/icon.png"),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/icon_big.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/mipmap-hdpi/same_name.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/same_name.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/ic_stat.png"
        ),
        AssetStatus::PossiblyUsed
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-xhdpi/ic_stat.png"
        ),
        AssetStatus::PossiblyUsed
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/ic_notify.png"
        ),
        AssetStatus::PossiblyUsed
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/orphan_res.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(&manifest, "android/app/res_gradle.png"),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(&manifest, "ios/Runner/splash.png"),
        AssetStatus::Used
    );
}

#[test]
fn flutter_resolution_variants_inherit_base_asset_status() {
    let files = [
        ("assets/icons/used_icon.png", "a"),
        ("assets/icons/2.0x/used_icon.png", "b"),
        ("assets/icons/3.0x/used_icon.png", "c"),
        ("assets/icons/dyn_icon.png", "d"),
        ("assets/icons/1.5x/dyn_icon.png", "e"),
        ("assets/icons/unused_icon.png", "f"),
        ("assets/icons/2.0x/unused_icon.png", "g"),
        ("assets/icons/unused_base.png", "h"),
        ("assets/icons/2x/unused_base.png", "i"),
        (
            "lib/app.dart",
            r#"
            final a = 'assets/icons/used_icon.png';
            final b = 'dyn_icon.png';
            final c = 'assets/icons/2x/unused_base.png';
            "#,
        ),
    ];

    let manifest = scan_files(&files, &[]);
    assert_eq!(
        status_of(&manifest, "assets/icons/used_icon.png"),
        AssetStatus::Used
    );
    for variant in [
        "assets/icons/2.0x/used_icon.png",
        "assets/icons/3.0x/used_icon.png",
    ] {
        let record = manifest
            .assets
            .iter()
            .find(|a| a.path == std::path::Path::new(variant))
            .unwrap();
        assert_eq!(record.status, AssetStatus::Used, "{variant}");
        assert!(
            !record.references.is_empty(),
            "derived reference must explain why {variant} is held"
        );
        assert!(
            record
                .references
                .iter()
                .any(|r| r.matched_text.contains("assets/icons/used_icon.png")),
            "derived reference should mention base path for {variant}"
        );
    }

    assert_eq!(
        status_of(&manifest, "assets/icons/dyn_icon.png"),
        AssetStatus::PossiblyUsed
    );
    let dyn_variant = manifest
        .assets
        .iter()
        .find(|a| a.path == std::path::Path::new("assets/icons/1.5x/dyn_icon.png"))
        .unwrap();
    assert_eq!(dyn_variant.status, AssetStatus::PossiblyUsed);
    assert!(!dyn_variant.references.is_empty());

    assert_eq!(
        status_of(&manifest, "assets/icons/unused_icon.png"),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(&manifest, "assets/icons/2.0x/unused_icon.png"),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(&manifest, "assets/icons/unused_base.png"),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(&manifest, "assets/icons/2x/unused_base.png"),
        AssetStatus::Used
    );
}

#[test]
fn rescanning_with_custom_manifest_and_relative_report_does_not_poison_results() {
    let outer = tempdir().unwrap();
    let project = outer.path().join("app");
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(project.join("assets/unused.png"), tiny_png()).unwrap();

    // Run from outer dir with relative --manifest and --markdown-report pointing into `app/`
    for _ in 0..2 {
        Command::cargo_bin("asset-sieve")
            .unwrap()
            .current_dir(outer.path())
            .args([
                "scan",
                "app",
                "--manifest",
                "app/custom-report.json",
                "--markdown-report",
                "app/custom-review.md",
                "--progress",
                "never",
                "--continue-without-gitignore",
            ])
            .assert()
            .success();
    }

    let manifest: Manifest =
        serde_json::from_slice(&fs::read(project.join("custom-report.json")).unwrap()).unwrap();
    assert_eq!(
        status_of(&manifest, "assets/unused.png"),
        AssetStatus::Unused
    );

    #[cfg(unix)]
    {
        fs::remove_file(project.join("custom-report.json")).unwrap();
        fs::remove_file(project.join("custom-review.md")).unwrap();
        let symlink_app = outer.path().join("app-link");
        std::os::unix::fs::symlink(&project, &symlink_app).unwrap();
        for _ in 0..2 {
            Command::cargo_bin("asset-sieve")
                .unwrap()
                .current_dir(outer.path())
                .args([
                    "scan",
                    "app",
                    "--manifest",
                    "app-link/symlink-report.json",
                    "--progress",
                    "never",
                    "--continue-without-gitignore",
                ])
                .assert()
                .success();
        }
        let symlink_manifest: Manifest =
            serde_json::from_slice(&fs::read(project.join("symlink-report.json")).unwrap())
                .unwrap();
        assert_eq!(
            status_of(&symlink_manifest, "assets/unused.png"),
            AssetStatus::Unused
        );
    }
}

#[test]
fn delete_rejects_v4_manifest_and_requests_rescan() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    fs::write(project.path().join("assets/unused.png"), tiny_png()).unwrap();
    let manifest_path = project.path().join("report.json");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success();

    let mut manifest: Manifest =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest.schema_version, 5);
    manifest.schema_version = 4;
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["delete", "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("unsupported manifest schema 4"))
        .stderr(predicates::str::contains("scan"));
}

#[test]
fn nested_gitignore_git_exclude_and_monorepo_defaults_preserve_src_target() {
    let outer = tempdir().unwrap();
    // Parent .gitignore above scan root must be ignored for machine independence.
    fs::write(outer.path().join(".gitignore"), "parent_ignored.png\n").unwrap();

    let project = outer.path().join("monorepo");
    let files = [
        (".gitignore", ".vscode/\n"),
        (".git/info/exclude", "local_ignored/\n"),
        (".ignore", "must_not_be_ignored.png\n"),
        ("frontend/.gitignore", "dist/\n"),
        ("api/.gitignore", "vendor/\n"),
        ("frontend/src/assets/unused.png", "a"),
        ("frontend/src/assets/from_target_dir.png", "b"),
        ("frontend/src/assets/parent_ignored.png", "c"),
        ("frontend/src/assets/must_not_be_ignored.png", "d"),
        ("frontend/node_modules/pkg/dep.png", "e"),
        (
            "frontend/node_modules/pkg/ref.js",
            "const x = 'frontend/src/assets/unused.png';",
        ),
        ("frontend/dist/built.png", "f"),
        (
            "frontend/dist/styles.css",
            "a{background:url(frontend/src/assets/unused.png)}",
        ),
        ("api/vendor/lib/v.png", "g"),
        (
            "api/vendor/lib/ref.php",
            "$x = 'frontend/src/assets/unused.png';",
        ),
        ("local_ignored/secret.png", "h"),
        (
            "local_ignored/ref.ts",
            "const x = 'frontend/src/assets/unused.png';",
        ),
        ("sub/graphify-out/graph.png", "i"),
        ("target/build_artifact.png", "j"),
        ("src/target/kept.png", "k"),
        (
            "src/target/view.ts",
            "const x = 'frontend/src/assets/from_target_dir.png';",
        ),
    ];
    for (rel, content) in files {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    let manifest_path = outer.path().join("manifest.json");
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never"])
        .assert()
        .success();

    let manifest: Manifest = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let paths: Vec<String> = manifest
        .assets
        .iter()
        .map(|a| a.path.to_string_lossy().replace('\\', "/"))
        .collect();

    for excluded in [
        "frontend/node_modules/pkg/dep.png",
        "frontend/dist/built.png",
        "api/vendor/lib/v.png",
        "local_ignored/secret.png",
        "sub/graphify-out/graph.png",
        "target/build_artifact.png",
    ] {
        assert!(
            !paths.contains(&excluded.to_owned()),
            "should exclude {excluded}"
        );
    }
    assert!(paths.contains(&"src/target/kept.png".to_owned()));
    assert!(paths.contains(&"frontend/src/assets/parent_ignored.png".to_owned()));
    assert!(paths.contains(&"frontend/src/assets/must_not_be_ignored.png".to_owned()));
    assert_eq!(
        status_of(&manifest, "frontend/src/assets/unused.png"),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(&manifest, "frontend/src/assets/from_target_dir.png"),
        AssetStatus::Used
    );

    // Also verify --asset-dir still honors root .gitignore and .git/info/exclude.
    let scoped_manifest = outer.path().join("scoped.json");
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args([
            "scan",
            project.to_str().unwrap(),
            "--asset-dir",
            "frontend",
            "--manifest",
        ])
        .arg(&scoped_manifest)
        .args(["--progress", "never"])
        .assert()
        .success();
    let scoped: Manifest = serde_json::from_slice(&fs::read(&scoped_manifest).unwrap()).unwrap();
    assert!(scoped
        .assets
        .iter()
        .all(|a| !a.path.to_string_lossy().contains("dist/")));
}

#[test]
fn nested_gitignore_applies_without_dot_git_directory() {
    let manifest = scan_files(
        &[
            (".gitignore", "root_ignored/\n"),
            ("sub/.gitignore", "gen/\n"),
            ("root_ignored/a.png", "a"),
            ("sub/gen/b.png", "b"),
            ("sub/keep.png", "c"),
        ],
        &[],
    );
    assert_eq!(manifest.assets.len(), 1);
    assert_eq!(
        manifest.assets[0].path,
        std::path::Path::new("sub/keep.png")
    );
}

#[test]
fn dart_string_interpolation_expands_finite_ternaries_and_skips_raw_strings() {
    let manifest = scan_files(
        &[
            ("assets/images/grabfood.webp", "a"),
            ("assets/images/gofood.webp", "b"),
            ("assets/images/shopeefood.webp", "c"),
            ("assets/images/payment_qris.webp", "d"),
            ("assets/images/other.webp", "e"),
            (
                "lib/sales.dart",
                r#"
final singleLine = 'assets/images/${order.mode == 5 ? 'grabfood.webp' : 'gofood.webp'}';
final multiLine = "assets/images/${
  order.mode == 5
      ? "grabfood.webp"
      : "shopeefood.webp"
}";
final pay = 'assets/images/payment_$paymentType.webp';
final raw1 = r'assets/images/$notInterpolated.webp';
final raw2 = r"assets/images/${notInterpolated}";
"#,
            ),
        ],
        &[],
    );

    for used in [
        "assets/images/grabfood.webp",
        "assets/images/gofood.webp",
        "assets/images/shopeefood.webp",
    ] {
        let asset = manifest
            .assets
            .iter()
            .find(|a| a.path == std::path::Path::new(used))
            .unwrap();
        assert_eq!(asset.status, AssetStatus::Used, "{used}");
        assert!(asset
            .references
            .iter()
            .any(|r| r.kind == asset_sieve::model::ReferenceKind::StaticExpansion));
    }
    assert_eq!(
        status_of(&manifest, "assets/images/payment_qris.webp"),
        AssetStatus::PossiblyUsed
    );
    assert_eq!(
        status_of(&manifest, "assets/images/other.webp"),
        AssetStatus::Unused
    );

    // Partial unknown in Dart ternary must still hold the folder conservatively.
    let partial = scan_files(
        &[
            ("assets/images/grabfood.webp", "a"),
            ("assets/images/other.webp", "b"),
            (
                "lib/partial.dart",
                "final x = 'assets/images/${cond ? 'grabfood.webp' : fallback}';",
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&partial, "assets/images/grabfood.webp"),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(&partial, "assets/images/other.webp"),
        AssetStatus::PossiblyUsed
    );
}

#[test]
fn relative_navigation_routes_do_not_hold_assets_while_urls_and_imports_do() {
    let nav_cases = [
        r#"this.router.navigate([`../../${this.deliveryId}`], { relativeTo: this.route });"#,
        r#"this.router.navigate(['../../' + this.deliveryId]);"#,
        r#"this.router.navigateByUrl(`../${id}`);"#,
        r#"this.router.navigateByUrl('../' + id);"#,
        r#"<a [routerLink]="['../' + id]">Go</a>"#,
        r#"<a routerLink="../{{ id }}">Go</a>"#,
        r#"router.push(`../../${id}`);"#,
        r#"this.$router.replace('../' + id);"#,
    ];
    for code in nav_cases {
        let manifest = scan_files(
            &[
                ("src/assets/logo.png", "a"),
                ("src/app/order/order.component.ts", code),
            ],
            &[],
        );
        assert_eq!(
            status_of(&manifest, "src/assets/logo.png"),
            AssetStatus::Unused,
            "navigation route should not hold asset: {code}"
        );
    }

    let kept_cases = [
        (
            "src/assets/a.ts",
            r#"const u = new URL(`./${file}`, import.meta.url);"#,
        ),
        (
            "src/app/sub/a.ts",
            r#"const u = new URL(`../../${file}`, import.meta.url);"#,
        ),
        (
            "src/app/sub/a.ts",
            r#"const m = import(`../../${dir}/${n}.png`);"#,
        ),
    ];
    for (source, code) in kept_cases {
        let manifest = scan_files(&[("src/assets/logo.png", "a"), (source, code)], &[]);
        assert_eq!(
            status_of(&manifest, "src/assets/logo.png"),
            AssetStatus::PossiblyUsed,
            "must still hold asset: {source}: {code}"
        );
    }
}

#[test]
fn scan_no_manifest_skips_file_and_conflicts_with_manifest_flag() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    fs::write(project.path().join("assets/unused.png"), tiny_png()).unwrap();

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .current_dir(project.path())
        .args([
            "scan",
            ".",
            "--no-manifest",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .assert()
        .success();
    assert!(!project.path().join(".asset-sieve.json").exists());

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .current_dir(project.path())
        .args([
            "scan",
            ".",
            "--no-manifest",
            "--manifest",
            "custom.json",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
}

#[test]
fn scan_format_manifest_outputs_valid_manifest_while_json_stays_array() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    fs::create_dir_all(project.path().join("src")).unwrap();
    fs::write(project.path().join("assets/used.png"), tiny_png()).unwrap();
    fs::write(project.path().join("assets/unused.png"), tiny_png()).unwrap();
    fs::write(
        project.path().join("src/app.ts"),
        "const x = 'assets/used.png';",
    )
    .unwrap();

    // Legacy `--format json` must remain a JSON array.
    let json_out = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args([
            "scan",
            project.path().to_str().unwrap(),
            "--no-manifest",
            "--format",
            "json",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .output()
        .unwrap();
    assert!(json_out.status.success());
    let json_val: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert!(json_val.is_array());
    assert_eq!(json_val.as_array().unwrap().len(), 2);

    // `--format manifest` outputs a complete Manifest usable by `delete --manifest`.
    let full_out = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args([
            "scan",
            project.path().to_str().unwrap(),
            "--no-manifest",
            "--format",
            "manifest",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .output()
        .unwrap();
    assert!(full_out.status.success());
    let manifest: Manifest = serde_json::from_slice(&full_out.stdout).unwrap();
    assert_eq!(manifest.schema_version, 5);
    assert_eq!(manifest.summary.assets, 2);
    assert_eq!(manifest.assets.len(), 2);

    let piped_dir = tempdir().unwrap();
    let piped_manifest = piped_dir.path().join("piped.json");
    fs::write(&piped_manifest, &full_out.stdout).unwrap();
    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["delete", "--manifest"])
        .arg(&piped_manifest)
        .args(["--progress", "never"])
        .assert()
        .success();

    // `--format manifest --status unused` filters `assets` while preserving full `summary`.
    let filtered_out = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args([
            "scan",
            project.path().to_str().unwrap(),
            "--no-manifest",
            "--format",
            "manifest",
            "--status",
            "unused",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .output()
        .unwrap();
    assert!(filtered_out.status.success());
    let filtered: Manifest = serde_json::from_slice(&filtered_out.stdout).unwrap();
    assert_eq!(filtered.summary.assets, 2);
    assert_eq!(filtered.summary.used, 1);
    assert_eq!(filtered.summary.unused, 1);
    assert_eq!(filtered.assets.len(), 1);
    assert_eq!(
        filtered.assets[0].path,
        std::path::Path::new("assets/unused.png")
    );
}

#[test]
fn delete_format_json_covers_dry_run_and_partial_failure() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    let a = project.path().join("assets/a.png");
    let b = project.path().join("assets/b.png");
    let png = tiny_png();
    fs::write(&a, &png).unwrap();
    fs::write(&b, &png).unwrap();
    let manifest_path = project.path().join("manifest.json");

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["scan", project.path().to_str().unwrap(), "--manifest"])
        .arg(&manifest_path)
        .args(["--progress", "never", "--continue-without-gitignore"])
        .assert()
        .success();

    // Dry-run JSON
    let dry = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["delete", "--manifest"])
        .arg(&manifest_path)
        .args(["--format", "json", "--progress", "never"])
        .output()
        .unwrap();
    assert!(dry.status.success());
    let dry_json: serde_json::Value = serde_json::from_slice(&dry.stdout).unwrap();
    assert_eq!(dry_json["schema_version"], 5);
    assert_eq!(dry_json["dry_run"], true);
    assert_eq!(dry_json["selected"].as_array().unwrap().len(), 2);
    assert_eq!(dry_json["selected_bytes"], (png.len() * 2) as u64);
    assert_eq!(dry_json["deleted"].as_array().unwrap().len(), 0);
    assert_eq!(dry_json["freed_bytes"], 0);
    assert_eq!(dry_json["failures"].as_array().unwrap().len(), 0);
    assert!(a.exists() && b.exists());

    // Tamper with `b.png` so apply partially fails while still emitting valid JSON.
    fs::write(&b, b"tampered content").unwrap();
    let partial = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args(["delete", "--manifest"])
        .arg(&manifest_path)
        .args([
            "--apply",
            "--yes",
            "--format",
            "json",
            "--progress",
            "never",
        ])
        .output()
        .unwrap();
    assert!(!partial.status.success());
    let partial_json: serde_json::Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(partial_json["schema_version"], 5);
    assert_eq!(partial_json["dry_run"], false);
    assert_eq!(partial_json["selected"].as_array().unwrap().len(), 2);
    assert_eq!(partial_json["selected_bytes"], (png.len() * 2) as u64);
    assert_eq!(partial_json["deleted"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::path::Path::new(partial_json["deleted"][0].as_str().unwrap()),
        std::path::Path::new("assets/a.png")
    );
    assert_eq!(partial_json["freed_bytes"], png.len() as u64);
    assert_eq!(partial_json["failures"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::path::Path::new(partial_json["failures"][0]["path"].as_str().unwrap()),
        std::path::Path::new("assets/b.png")
    );
    assert!(!partial_json["failures"][0]["reason"]
        .as_str()
        .unwrap()
        .is_empty());
    assert!(!a.exists());
    assert!(b.exists());
}

#[test]
fn non_tty_missing_gitignore_fails_fast_without_prompt_and_keeps_stdout_empty() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    fs::write(project.path().join("assets/a.png"), tiny_png()).unwrap();

    let out = Command::cargo_bin("asset-sieve")
        .unwrap()
        .args([
            "scan",
            project.path().to_str().unwrap(),
            "--no-manifest",
            "--format",
            "manifest",
            "--progress",
            "never",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--continue-without-gitignore"));
}

#[test]
fn unconsumed_nested_interpolation_falls_back_to_possibly_used() {
    let ts = scan_files(
        &[
            ("assets/a.png", "a"),
            ("assets/b.png", "b"),
            (
                "src/app.ts",
                "const x = `assets/${'id' === lang ? 'a' : 'b'}.png`;",
            ),
        ],
        &[],
    );
    assert_eq!(status_of(&ts, "assets/a.png"), AssetStatus::PossiblyUsed);
    assert_eq!(status_of(&ts, "assets/b.png"), AssetStatus::PossiblyUsed);

    let dart = scan_files(
        &[
            ("assets/a.png", "a"),
            ("assets/b.png", "b"),
            (
                "lib/app.dart",
                "final x = 'assets/${'a'.replaceAll('a', v)}.png';",
            ),
        ],
        &[],
    );
    assert_eq!(status_of(&dart, "assets/a.png"), AssetStatus::PossiblyUsed);
    assert_eq!(status_of(&dart, "assets/b.png"), AssetStatus::PossiblyUsed);

    let method_on_ternary = scan_files(
        &[
            ("assets/a.png", "a"),
            ("assets/b.png", "b"),
            ("assets/c.png", "c"),
            (
                "src/app.ts",
                "const x = `assets/${(cond ? 'a' : 'b').toLowerCase()}.png`;",
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&method_on_ternary, "assets/c.png"),
        AssetStatus::PossiblyUsed
    );
}

#[test]
fn navigation_context_stops_at_tag_and_non_router_assignment_boundaries() {
    let html_adjacent = scan_files(
        &[
            ("src/assets/logo.png", "a"),
            (
                "src/assets/page.html",
                r#"<a routerLink="/x"><img [src]="'./' + file"></a>"#,
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&html_adjacent, "src/assets/logo.png"),
        AssetStatus::PossiblyUsed
    );

    let no_semicolon = scan_files(
        &[
            ("src/assets/logo.png", "a"),
            (
                "src/assets/app.ts",
                "const routerLink = '/x'\nconst img = `./${file}`",
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&no_semicolon, "src/assets/logo.png"),
        AssetStatus::PossiblyUsed
    );

    let same_tag = scan_files(
        &[
            ("src/assets/logo.png", "a"),
            (
                "src/assets/page.html",
                r#"<a routerLink="/x" [src]="'./' + file"></a>"#,
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&same_tag, "src/assets/logo.png"),
        AssetStatus::PossiblyUsed
    );

    let second_arg_cases = [
        r#"router.navigate(['/x'], {state: {img: `./${file}`}});"#,
        r#"router.navigate(['/x'], {state: {img: './' + file}});"#,
        r#"router.navigateByUrl('/x', `./${file}`);"#,
    ];
    for code in second_arg_cases {
        let manifest = scan_files(
            &[("src/assets/logo.png", "a"), ("src/assets/app.ts", code)],
            &[],
        );
        assert_eq!(
            status_of(&manifest, "src/assets/logo.png"),
            AssetStatus::PossiblyUsed,
            "non-first navigation argument must still hold asset: {code}"
        );
    }

    let first_arg_array = scan_files(
        &[
            ("src/assets/logo.png", "a"),
            (
                "src/app/order/order.component.ts",
                r#"router.navigate(['/base', `../../${id}`], { relativeTo: this.route });"#,
            ),
        ],
        &[],
    );
    assert_eq!(
        status_of(&first_arg_array, "src/assets/logo.png"),
        AssetStatus::Unused
    );
}

#[test]
fn android_package_uri_and_quoted_typed_resources_are_detected() {
    let manifest = scan_files(
        &[
            ("android/app/src/main/res/drawable-hdpi/pkg_icon.png", "a"),
            (
                "android/app/src/main/res/drawable-hdpi/pkg_icon_big.png",
                "b",
            ),
            ("android/app/src/main/res/drawable-hdpi/uri_icon.png", "c"),
            (
                "android/app/src/main/res/drawable-hdpi/uri_icon_big.png",
                "d",
            ),
            (
                "android/app/src/main/res/drawable-hdpi/pkg_uri_icon.png",
                "g",
            ),
            (
                "android/app/src/main/res/drawable-hdpi/pkg_uri_icon_big.png",
                "h",
            ),
            ("android/app/src/main/res/mipmap-hdpi/typed_icon.png", "e"),
            ("android/app/src/main/res/drawable-hdpi/typed_icon.png", "f"),
            (
                "android/app/src/main/AndroidManifest.xml",
                r#"<meta-data android:resource="@com.app:drawable/pkg_icon" />"#,
            ),
            (
                "lib/notify.dart",
                r#"
                const a = 'resource://drawable/uri_icon';
                const b = 'mipmap/typed_icon';
                const c = 'android.resource://com.app/drawable/pkg_uri_icon';
                "#,
            ),
        ],
        &[],
    );

    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/pkg_icon.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/pkg_icon_big.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/uri_icon.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/uri_icon_big.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/pkg_uri_icon.png"
        ),
        AssetStatus::Used
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/pkg_uri_icon_big.png"
        ),
        AssetStatus::Unused
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/mipmap-hdpi/typed_icon.png"
        ),
        AssetStatus::PossiblyUsed
    );
    assert_eq!(
        status_of(
            &manifest,
            "android/app/src/main/res/drawable-hdpi/typed_icon.png"
        ),
        AssetStatus::Unused
    );
}

#[test]
fn explicit_hidden_asset_dir_is_scanned_without_hidden_flag() {
    let manifest = scan_files(
        &[
            (".storybook/img/logo.png", "a"),
            (".storybook/img/.secret.png", "b"),
            (".storybook/other.png", "c"),
            (".hidden/unrelated.png", "d"),
            ("src/app.ts", "const x = '.storybook/img/logo.png';"),
        ],
        &["--asset-dir", ".storybook/img"],
    );

    assert_eq!(manifest.assets.len(), 1);
    assert_eq!(
        manifest.assets[0].path,
        std::path::Path::new(".storybook/img/logo.png")
    );
    assert_eq!(manifest.assets[0].status, AssetStatus::Used);
}

#[test]
fn stale_manifest_file_does_not_poison_subsequent_no_manifest_scan() {
    let project = tempdir().unwrap();
    fs::create_dir_all(project.path().join("assets")).unwrap();
    fs::write(project.path().join("assets/unused.png"), tiny_png()).unwrap();

    Command::cargo_bin("asset-sieve")
        .unwrap()
        .current_dir(project.path())
        .args([
            "scan",
            ".",
            "--manifest",
            "report.json",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .assert()
        .success();

    let out = Command::cargo_bin("asset-sieve")
        .unwrap()
        .current_dir(project.path())
        .args([
            "scan",
            ".",
            "--no-manifest",
            "--format",
            "manifest",
            "--progress",
            "never",
            "--continue-without-gitignore",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let manifest: Manifest = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        status_of(&manifest, "assets/unused.png"),
        AssetStatus::Unused
    );
}
