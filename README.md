# asset-sieve

`asset-sieve` adalah CLI Rust untuk menginventarisasi aset gambar, menunjukkan apakah aset dipakai, mencatat seluruh lokasi referensinya, dan menghapus aset yang terbukti tidak dipakai dengan filter ukuran serta ekstensi.

Scanner mendukung source Go, PHP, Angular, React, Svelte, HTML, TypeScript, dan JavaScript. CSS/SCSS/Sass/Less, JSON, Markdown, JSX/TSX, serta format source terkait juga ikut diperiksa karena sering menjadi lokasi referensi aset.

## Fitur

- Menemukan format gambar umum dari ekstensi dan MIME/magic bytes.
- Mengikuti `.gitignore` root saat menelusuri aset dan source.
- Mendukung ekstensi gambar arbitrary melalui `--asset-ext`.
- Melaporkan status, ukuran file, ekstensi, MIME, dan setiap lokasi `file:line:column`.
- Summary menampilkan jumlah file dan total ukuran untuk `used`, `possibly-used`, serta `unused`.
- Memisahkan `used`, `possibly-used`, dan `unused` untuk mengamankan referensi dinamis.
- Mengevaluasi bounded string concatenation, ternary, dan template interpolation untuk menemukan varian path dinamis.
- Scan paralel berbasis Rayon dan pencocokan multi-pattern Aho-Corasick.
- Progress bar menampilkan running/total, elapsed time, dan ETA.
- Delete default dry-run dan hanya pernah memilih aset berstatus `unused`.
- Sebelum menghapus, path, ukuran, jenis file, dan hash BLAKE3 divalidasi ulang.

## Instalasi

Rust 1.75 atau lebih baru diperlukan.

```bash
cargo install --path .
asset-sieve --help
```

Build binary release yang kecil:

```bash
cargo build --release
./target/release/asset-sieve --help
```

## Build Windows, macOS, dan Linux

Workflow [Build release binaries](.github/workflows/release.yml) membangun binary secara native pada runner masing-masing platform. Target yang dihasilkan:

| Platform | Target Rust | Nama artifact |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `.tar.gz` + SHA-256 |
| Windows x86_64 | `x86_64-pc-windows-msvc` | `.zip` + SHA-256 |
| macOS Intel | `x86_64-apple-darwin` | `.tar.gz` + SHA-256 |
| macOS Apple Silicon | `aarch64-apple-darwin` | `.tar.gz` + SHA-256 |

Jalankan workflow secara manual dari tab **Actions** untuk mendapatkan artifact build. Push tag semver yang diawali `v` untuk membuat GitHub Release beserta keempat archive dan checksum:

```bash
git tag v0.1.0
git push origin v0.1.0
```

Untuk build lokal pada platform yang sama, install target lalu build dengan triple yang sesuai:

```bash
rustup target add x86_64-unknown-linux-gnu
cargo build --locked --release --target x86_64-unknown-linux-gnu
```

Binary berada di `target/<target-triple>/release/`; Windows menghasilkan `asset-sieve.exe`. macOS cross-build membutuhkan SDK/toolchain Apple yang sesuai, sehingga workflow memakai runner macOS native untuk Intel dan Apple Silicon.

### Build lokal

Masuk ke folder proyek lalu build binary release untuk OS yang sedang dipakai:

```bash
cd /path/to/assets-management-tools
rustup show
cargo build --locked --release
```

Output native berada di lokasi berikut:

| OS | Binary |
|---|---|
| macOS/Linux | `target/release/asset-sieve` |
| Windows | `target\\release\\asset-sieve.exe` |

Contoh menjalankan binary hasil build pada macOS/Linux:

```bash
./target/release/asset-sieve --help
./target/release/asset-sieve scan .
```

Sebelum build release, jalankan validasi berikut:

```bash
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

Untuk build target spesifik, install target Rust terlebih dahulu. Artifact akan ditempatkan di `target/<target-triple>/release/`:

```bash
# Linux x86_64
rustup target add x86_64-unknown-linux-gnu
cargo build --locked --release --target x86_64-unknown-linux-gnu

# Windows x86_64
rustup target add x86_64-pc-windows-msvc
cargo build --locked --release --target x86_64-pc-windows-msvc

# macOS Intel
rustup target add x86_64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin

# macOS Apple Silicon
rustup target add aarch64-apple-darwin
cargo build --locked --release --target aarch64-apple-darwin
```

Build native adalah opsi paling sederhana. Cross-compile ke Windows atau macOS dari OS lain membutuhkan linker/SDK target yang sesuai; gunakan workflow GitHub Actions bila environment tersebut belum tersedia.

## Quick start

Scan seluruh codebase dan simpan manifest:

```bash
asset-sieve scan .
```

Untuk membuat laporan Markdown yang siap dibaca reviewer:

```bash
asset-sieve scan . --markdown-report asset-review.md
```

Laporan memuat summary, status keamanan, ukuran, MIME, serta semua lokasi referensi yang terdeteksi. Manifest JSON tetap dibuat untuk workflow delete.

## Instalasi global dan uninstall

Install dari source lokal agar `asset-sieve` dapat dipanggil dari direktori mana pun:

```bash
cd /path/to/assets-management-tools
cargo install --path . --locked
asset-sieve --version
```

Cargo memasang binary pada direktori bin Rust pengguna—umumnya `~/.cargo/bin` di macOS/Linux dan `%USERPROFILE%\\.cargo\\bin` di Windows. Installer `rustup` biasanya sudah menambahkannya ke `PATH`. Jika command belum ditemukan pada macOS dengan Zsh, tambahkan berikut ke `~/.zshrc`, lalu buka terminal baru:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
```

Untuk memperbarui instalasi global setelah source berubah:

```bash
cargo install --path . --locked --force
```

Uninstall standar Cargo:

```bash
cargo uninstall asset-sieve
```

CLI juga menyediakan wrapper uninstall yang aman. Ia hanya menghapus package `asset-sieve` yang pernah dipasang oleh Cargo, bukan source project atau file hasil scan:

```bash
# Lihat rencana tanpa menghapus apa pun
asset-sieve uninstall

# Hapus instalasi global Cargo setelah dikonfirmasi
asset-sieve uninstall --apply --yes
```

Jika instalasi awal memakai `cargo install --root <PATH>`, teruskan root yang sama:

```bash
asset-sieve uninstall --root <PATH> --apply --yes
```

Hanya tampilkan aset unused:

```bash
asset-sieve scan . --status unused
```

Batasi pencarian aset ke direktori tertentu:

```bash
asset-sieve scan . --asset-dir public --asset-dir src/assets
```

Format proprietary atau ekstensi yang belum dikenal tetap dapat dipakai:

```bash
asset-sieve scan . --asset-ext customimg,picture
```

Aturan `.gitignore` root diterapkan otomatis. Bila tidak ada `.gitignore`, CLI interaktif meminta pilihan: lanjut tanpa aturan Git atau masukkan path/glob exclude dengan pemisah koma atau pipe. Untuk CI/script gunakan salah satu opsi eksplisit berikut:

```bash
# Lanjut tanpa .gitignore
asset-sieve scan . --continue-without-gitignore

# Exclude langsung; quote diperlukan untuk pipe pada shell
asset-sieve scan . --exclude 'node_modules,dist|coverage/**'
```

Review rencana penghapusan aset unused PNG/WebP berukuran 100 KB–5 MiB:

```bash
asset-sieve delete \
  --manifest .asset-sieve.json \
  --ext png,webp \
  --min-size 100KB \
  --max-size 5MiB
```

Setelah hasil dry-run diperiksa, lakukan penghapusan permanen:

```bash
asset-sieve delete \
  --manifest .asset-sieve.json \
  --ext png,webp \
  --min-size 100KB \
  --apply --yes
```

## Semantik status

| Status | Makna | Dapat dihapus? |
|---|---|---:|
| `used` | Path aset ditemukan secara exact pada source | Tidak |
| `possibly-used` | Prefix/glob dinamis dapat mencakup aset | Tidak |
| `unused` | Tidak ada referensi exact maupun pola dinamis yang terdeteksi | Ya, setelah validasi ulang |

Contoh pola dinamis adalah ``asset(`/icons/${name}.png`)``, `import.meta.glob(...)`, `require.context(...)`, dan wildcard `//go:embed`. Pola tersebut sengaja konservatif: beberapa aset boleh tertahan sebagai `possibly-used`, tetapi tidak salah dihapus sebagai `unused`.

Static analysis tidak dapat membuktikan referensi runtime yang dibangun sepenuhnya dari database, environment variable, API, reflection, atau string terenkripsi. Scanner tekstual juga bersifat konservatif: path di komentar atau contoh source dapat menahan aset sebagai `used`. Selalu review dry-run dan jalankan ulang scan setelah perubahan build/config.

### Dynamic asset expressions

Scanner melakukan bounded symbolic expansion untuk concatenation, ternary finite, dan template literal pada Angular/React/Svelte/TypeScript/JavaScript serta dot-concatenation PHP. Contoh Angular berikut menghasilkan dua referensi static expansion, sehingga kedua SVG berstatus `used`:

```html
<img
  [src]="'assets/img/il-binding-poslite' + (isMobile ? '-mobile' : '') + '.svg'"
  alt="Binding position"
>
```

Path yang terdeteksi:

```text
assets/img/il-binding-poslite.svg
assets/img/il-binding-poslite-mobile.svg
```

Ekspresi dengan variabel bebas seperti `` `assets/flags/${locale}.svg` `` tidak dapat diekspansi penuh. Scanner memakai prefix/suffix terjangkar dan memberi status `possibly-used` hanya pada SVG di direktori terkait. Evaluator dibatasi maksimal 64 alternatif, expression 4 KiB, dan depth 8 agar waktu serta memory tetap terkendali. Finite concat/ternary yang dibungkus helper menggunakan fallback literal-subsequence dengan batas alternatif yang sama.

Laporan Markdown dan listing terminal menyertakan advice code untuk pola dinamis. Best practice utama adalah menyimpan complete path dalam readonly asset map:

```ts
const BINDING_IMAGE = {
  desktop: 'assets/img/il-binding-poslite.svg',
  mobile: 'assets/img/il-binding-poslite-mobile.svg',
} as const;

const imageSrc = BINDING_IMAGE[isMobile ? 'mobile' : 'desktop'];
```

Pada Angular, bind nilai yang sudah di-resolve melalui `[src]` atau `[ngSrc]`. `ngSrc` dari `NgOptimizedImage` direkomendasikan ketika image memenuhi requirement directive tersebut.

## Referensi yang dikenali

Pencocokan path literal bekerja pada seluruh source yang didukung, sehingga mencakup pola umum berikut tanpa bergantung pada framework parser tertentu:

- Go: string path dan `//go:embed`, termasuk wildcard konservatif.
- PHP: literal di `asset()`, `url()`, `public_path()`, markup, dan string biasa.
- Angular: template HTML, `src`, `srcset`, `ngSrc`, styles, TypeScript, dan konfigurasi JSON.
- React: import/string literal, JSX `src`/`poster`, CSS URL, JS/TS/JSX/TSX.
- Svelte: markup, script, dan style dalam `.svelte`.
- HTML: URL/path literal dalam atribut dan inline style/script.
- TypeScript/JavaScript: import, `require`, `new URL`, literal path, serta dynamic-prefix yang dikenali.

Query string dan fragment tidak mengganggu pencocokan path (`icon.png?v=2`, `sprite.svg#logo`). Separator Windows dinormalisasi menjadi `/` saat source dianalisis.

## Opsi scan

```text
asset-sieve scan [ROOT]
  --asset-dir PATH       Batasi lokasi inventory aset; repeatable
  --asset-ext EXT        Tambah ekstensi arbitrary; CSV/repeatable
  --exclude GLOB         Abaikan path relatif; repeatable, pemisah comma/pipe
  --continue-without-gitignore  Lanjut tanpa .gitignore (untuk CI/script)
  --hidden               Sertakan hidden files/directories
  --follow-links         Ikuti symlink (default off)
  --manifest FILE        Output manifest; default .asset-sieve.json
  --markdown-report FILE Tulis laporan Markdown yang mudah direview
  --format table|json    Format listing stdout
  --status STATUS        all|used|possibly-used|unused
  --progress MODE        auto|always|never
```

Default exclude: `.git`, `target`, `node_modules`, manifest output, dan `graphify-out`.

## Opsi delete dan aturan filter

```text
asset-sieve delete
  --manifest FILE
  --min-size SIZE
  --max-size SIZE
  --ext EXT              CSV/repeatable, case-insensitive
  --apply                Aktifkan penghapusan permanen
  --yes                  Konfirmasi wajib bersama --apply
  --progress MODE        auto|always|never
```

Nilai ukuran menerima bytes, `KB`, `MB`, `GB`, `KiB`, `MiB`, atau `GiB`. Beberapa ekstensi bersifat OR; filter ekstensi, minimum size, maksimum size, dan status unused digabung dengan AND.

## Manifest dan safety

Manifest JSON adalah snapshot audit dan kontrak antara `scan` dengan `delete`. Setiap record berisi root canonical, relative path, ukuran, waktu modifikasi, MIME, status, references, dan fingerprint BLAKE3.

Per-status size summary menggunakan manifest schema v3. Manifest versi sebelumnya harus dibuat ulang dengan `asset-sieve scan` sebelum menjalankan delete.

Saat `delete --apply --yes`, setiap file dicek ulang:

1. schema manifest didukung dan root masih canonical;
2. path relatif tidak absolute/tidak mengandung `..`;
3. hasil canonicalization tetap berada di dalam root;
4. target adalah regular file, bukan symlink/directory;
5. ukuran dan fingerprint sama dengan hasil scan.

Jika validasi gagal, file dilewati, error dirangkum, dan command keluar non-zero. Jalankan scan ulang sebelum retry. Penghapusan bersifat permanen; gunakan version control atau backup.

## Progress dan output automation

Mode `auto` hanya menggambar progress pada stderr ketika terhubung ke terminal. Stdout tetap bersih untuk table/JSON. Gunakan `--progress always` untuk memaksa progress atau `--progress never` untuk CI/script.

```bash
asset-sieve scan . --format json --progress never > assets.json
```

Manifest lengkap tetap ditulis meskipun `--status` membatasi listing stdout.

## Exit behavior

- `0`: operasi berhasil; dry-run tidak mengubah file.
- non-zero: argumen/config salah, scan/read gagal, manifest stale/invalid, atau setidaknya satu penghapusan gagal.

## Pengembangan

```bash
cargo fmt -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
```

Lihat [ARCHITECTURE.md](ARCHITECTURE.md) untuk flow internal dan [CONTRIBUTING.md](CONTRIBUTING.md) untuk aturan kontribusi.

## Lisensi

MIT. Lihat [LICENSE](LICENSE).
