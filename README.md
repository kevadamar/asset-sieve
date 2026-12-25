# asset-sieve

`asset-sieve` adalah CLI Rust untuk menginventarisasi aset gambar, menunjukkan apakah aset dipakai, mencatat seluruh lokasi referensinya, dan menghapus aset yang terbukti tidak dipakai dengan filter ukuran serta ekstensi.

Scanner mendukung source Go, PHP, Angular, React, Svelte, Flutter/Dart, Android/iOS config, HTML, TypeScript, dan JavaScript. CSS/SCSS/Sass/Less, JSON, Markdown, JSX/TSX, serta format source terkait juga ikut diperiksa karena sering menjadi lokasi referensi aset.

## Fitur

- Menemukan format gambar umum dari ekstensi dan MIME/magic bytes.
- Menghormati `.gitignore` root, nested `.gitignore` (monorepo), dan `.git/info/exclude` tanpa terpengaruh global gitignore/mesin lokal.
- Mendukung ekstensi gambar arbitrary melalui `--asset-ext`.
- Mengenali resource Android (`@drawable/`, `@mipmap/`, `R.drawable.`, `R.mipmap.`, dan nama polos dalam tanda kutip) serta varian resolusi Flutter (`1.5x/`, `2.0x/`, `3.0x/`, dst.).
- Melaporkan status, ukuran file, ekstensi, MIME, dan setiap lokasi `file:line:column`.
- Summary menampilkan jumlah file dan total ukuran untuk `used`, `possibly-used`, serta `unused`.
- Memisahkan `used`, `possibly-used`, dan `unused` untuk mengamankan referensi dinamis.
- Mengevaluasi bounded string concatenation, ternary, dan template interpolation (termasuk string Dart dengan kutip bersarang & multi-baris) untuk menemukan varian path dinamis.
- Scan paralel berbasis Rayon dan pencocokan multi-pattern Aho-Corasick.
- Progress bar menampilkan running/total, elapsed time, dan ETA.
- Mendukung mode read-only `--no-manifest`, output `--format manifest`, dan `delete --format json` untuk otomasi serta AI agent (lihat [AGENTS.md](AGENTS.md)).
- Delete default dry-run dan hanya pernah memilih aset berstatus `unused`.
- Sebelum menghapus, path, ukuran, jenis file, dan hash BLAKE3 divalidasi ulang.

## Instalasi

### Binary siap pakai

Unduh arsip dari halaman [Releases](https://github.com/kevadamar/asset-sieve/releases). Rust tidak diperlukan. Perintah berikut berfungsi setelah release pertama diterbitkan.

| Platform | Arsip |
|---|---|
| Linux x86_64 | `asset-sieve-x86_64-unknown-linux-musl.tar.gz` |
| Windows x86_64 | `asset-sieve-x86_64-pc-windows-msvc.zip` |
| macOS Intel | `asset-sieve-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `asset-sieve-aarch64-apple-darwin.tar.gz` |

**macOS dan Linux.** Sesuaikan `target` dengan tabel di atas:

```bash
target=aarch64-apple-darwin
base=https://github.com/kevadamar/asset-sieve/releases/latest/download
curl -fLO "$base/asset-sieve-$target.tar.gz"
curl -fLO "$base/asset-sieve-$target.tar.gz.sha256"
shasum -a 256 -c "asset-sieve-$target.tar.gz.sha256"
tar -xzf "asset-sieve-$target.tar.gz"
mkdir -p ~/.local/bin
install -m 755 "asset-sieve-$target/asset-sieve" ~/.local/bin/
```

Pastikan `~/.local/bin` ada di `PATH`. Di Linux tanpa `shasum`, pakai `sha256sum -c`. Lanjutkan hanya bila checksum menampilkan `OK`.

**Windows (PowerShell):**

```powershell
$name = "asset-sieve-x86_64-pc-windows-msvc"
$base = "https://github.com/kevadamar/asset-sieve/releases/latest/download"
Invoke-WebRequest "$base/$name.zip" -OutFile "$name.zip"
Invoke-WebRequest "$base/$name.zip.sha256" -OutFile "$name.zip.sha256"
$expected = (Get-Content "$name.zip.sha256").Split(" ")[0]
if ((Get-FileHash "$name.zip").Hash -ne $expected) { throw "Checksum tidak cocok" }
Expand-Archive "$name.zip" -DestinationPath "$env:LOCALAPPDATA\asset-sieve"
```

Tambahkan `%LOCALAPPDATA%\asset-sieve\asset-sieve-x86_64-pc-windows-msvc` ke `PATH` lewat **Edit environment variables for your account**, lalu buka terminal baru.

Binary belum ditandatangani, sehingga macOS atau Windows dapat menampilkan peringatan bila arsip diunduh lewat browser. Cocokkan checksum sebelum mengizinkannya.

Untuk update, ulangi langkah yang sama; di Windows tambahkan `-Force` pada `Expand-Archive`. Untuk uninstall, hapus file binary-nya. Perintah `asset-sieve uninstall` hanya untuk instalasi lewat Cargo.

### Build dari source

Butuh Rust 1.85 atau lebih baru:

```bash
cargo build --locked --release
```

Hasilnya ada di `target/release/asset-sieve`, atau `target\release\asset-sieve.exe` di Windows. Build untuk OS lain membutuhkan linker dan SDK target tersebut, jadi gunakan GitHub Actions. Alur build semua platform dan langkah rilis ada di [RELEASING.md](RELEASING.md).

### Install dan uninstall lewat Cargo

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

Aturan `.gitignore` (root maupun nested di sub-direktori monorepo) serta `.git/info/exclude` diterapkan otomatis tanpa bergantung pada global gitignore atau `.ignore` mesin lokal. Bila tidak ada `.gitignore` di root, CLI interaktif meminta pilihan: lanjut tanpa aturan Git atau masukkan path/glob exclude dengan pemisah koma atau pipe. Untuk CI/script/AI agent gunakan salah satu opsi eksplisit berikut:

```bash
# Lanjut tanpa .gitignore
asset-sieve scan . --continue-without-gitignore

# Audit read-only tanpa menulis manifest ke repo
asset-sieve scan . --no-manifest --format manifest --progress never

# Exclude langsung; quote diperlukan untuk pipe pada shell
asset-sieve scan . --exclude 'claude-playbook/**,dist|coverage/**'
```

Pada monorepo dengan beberapa aplikasi (misalnya `api/` dan `frontend/`), nested `.gitignore` otomatis dihormati dari root; namun pola dinamis generik di satu aplikasi (seperti `/assets/{id}` di `api/`) tetap dapat menahan aset aplikasi lain. Untuk daftar cleanup yang tajam, scan masing-masing sub-aplikasi secara terpisah (`asset-sieve scan repo/frontend ...`).

Review rencana penghapusan aset unused PNG/WebP berukuran 100 KB–5 MiB (table atau JSON):

```bash
asset-sieve delete \
  --manifest .asset-sieve.json \
  --ext png,webp \
  --min-size 100KB \
  --max-size 5MiB

# Versi JSON untuk otomasi/AI agent
asset-sieve delete --manifest .asset-sieve.json --format json --progress never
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
| `used` | Path exact, finite `static_expansion`, resource Android bertipe (`@drawable/`, `@mipmap/`, `R.drawable.`, `R.mipmap.`), atau varian resolusi Flutter yang mewarisi `used` | Tidak |
| `possibly-used` | Pola dinamis/glob, nama file polos, nama resource Android polos dalam tanda kutip, atau varian resolusi Flutter yang mewarisi `possibly-used` | Tidak |
| `unused` | Tidak ada referensi statis, dinamis, resource Android, maupun varian Flutter yang terdeteksi | Ya, setelah validasi ulang |

Contoh pola dinamis adalah ``asset(`/icons/${name}.png`)``, `import.meta.glob(...)`, `require.context(...)`, dan `//go:embed`. Referensi berupa nama file saja, seperti `./logo.png`, `url(bg.png)`, atau `/logo.png`, menahan semua aset dengan nama itu sebagai `possibly-used`. Pola tersebut sengaja konservatif: beberapa aset boleh tertahan sebagai `possibly-used`, agar tidak salah dihapus sebagai `unused`.

Static analysis tidak dapat membuktikan referensi runtime yang dibangun sepenuhnya dari database, environment variable, API, reflection, atau string terenkripsi. Scanner tekstual juga bersifat konservatif: path di komentar atau contoh source dapat menahan aset sebagai `used`. Aturan `.gitignore` (termasuk nested `.gitignore`) dibaca langsung dari file ignore, bukan dari Git index — jika ada file yang ter-track oleh Git tetapi cocok dengan aturan `.gitignore`, file tersebut akan dilewati saat scan (cek dengan `git ls-files -ci --exclude-standard`). Selalu review dry-run dan jalankan ulang scan setelah perubahan build/config.

### Dynamic asset expressions

Scanner melakukan bounded symbolic expansion untuk concatenation, ternary finite, dan template interpolation pada Angular/React/Svelte/TypeScript/JavaScript, dot-concatenation PHP, serta string Dart (`'...'` dan `"..."`, termasuk kutip bersarang dan ekspresi multi-baris; raw string `r'...'` tidak diinterpolasi). Contoh Angular berikut menghasilkan dua referensi static expansion, sehingga kedua SVG berstatus `used`:

```html
<img
  [src]="'assets/img/welcome-card' + (isMobile ? '-mobile' : '') + '.svg'"
  alt="Welcome card"
>
```

Path yang terdeteksi:

```text
assets/img/welcome-card.svg
assets/img/welcome-card-mobile.svg
```

Ekspresi dengan variabel bebas seperti `` `assets/flags/${locale}.svg` `` tidak dapat diekspansi penuh. Scanner memakai prefix/suffix literalnya dan memberi status `possibly-used` hanya pada SVG di direktori terkait. Hal yang sama berlaku untuk `{{ name }}`, `$name`, `<?= $name ?>`, dan `%s` di dalam path. Tanpa suffix, seluruh isi direktori ditahan. Khusus route navigasi relatif murni (`./`, `../` tanpa suffix di dalam `navigate`, `navigateByUrl`, `routerLink`, `router.push`, `router.replace`), pola diabaikan agar navigasi router tidak menahan seluruh direktori `src/`, sementara `new URL(...)` dan `import(...)` tetap dipertahankan. Evaluator dibatasi maksimal 64 alternatif, expression 4 KiB, dan depth 8 agar waktu serta memory tetap terkendali. Finite concat/ternary yang dibungkus helper menggunakan fallback literal-subsequence dengan batas alternatif yang sama.

Laporan Markdown dan listing terminal menyertakan advice code untuk pola dinamis. Best practice utama adalah menyimpan complete path dalam readonly asset map:

```ts
const WELCOME_IMAGE = {
  desktop: 'assets/img/welcome-card.svg',
  mobile: 'assets/img/welcome-card-mobile.svg',
} as const;

const imageSrc = WELCOME_IMAGE[isMobile ? 'mobile' : 'desktop'];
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
- Android & Flutter: resource di `**/res/{drawable,mipmap}[-qualifier]/` yang dirujuk via `@drawable/x`, `@mipmap/x`, `@<pkg>:drawable/x`, `resource://drawable/x`, `android.resource://<pkg>/drawable/x`, `R.drawable.x`, `R.mipmap.x` (`used`), atau nama/path bertipe dalam tanda kutip seperti `'mipmap/x'` maupun `'ic_stat'` (`possibly-used`); serta pewarisan status varian resolusi Flutter (`1.5x/`, `2.0x/`, `3.0x/`, `2x/`, dll.) dari base asset di folder induknya.

Scanner juga membaca Twig, Handlebars, EJS, Pug, ERB, Razor, Astro, YAML, TOML, XML, Python, Ruby, Java, Kotlin, Gradle (`gradle`, `kts`), C#, Dart, Swift, serta konfigurasi Apple (`plist`, `storyboard`, `xib`, `pbxproj`). Tambahkan ekstensi lain dengan `--source-ext`; referensi di file yang tidak dibaca tidak terdeteksi. Jika repo memiliki folder tooling/dokumentasi non-aplikasi yang berisi pola path dinamis generik, kecualikan secara eksplisit dengan `--exclude 'claude-playbook/**'`.

Percent-encoding dikenali (`my%20logo.png`). Query string dan fragment tidak mengganggu pencocokan path (`icon.png?v=2`, `sprite.svg#logo`). Separator Windows dinormalisasi menjadi `/` saat source dianalisis.

## Opsi scan

```text
asset-sieve scan [ROOT]
  --asset-dir PATH              Batasi lokasi inventory aset; repeatable
  --asset-ext EXT               Tambah ekstensi arbitrary; CSV/repeatable
  --source-ext EXT              Tambah ekstensi file yang dicari referensinya; CSV/repeatable
  --exclude GLOB                Abaikan path relatif; repeatable, pemisah comma/pipe
  --continue-without-gitignore  Lanjut tanpa .gitignore (untuk CI/script)
  --hidden                      Sertakan hidden files/directories
  --follow-links                Ikuti symlink (default off)
  --manifest FILE               Output manifest; default .asset-sieve.json (konflik dengan --no-manifest)
  --no-manifest                 Jangan tulis file manifest (audit read-only)
  --markdown-report FILE        Tulis laporan Markdown yang mudah direview
  --format table|json|manifest  Format listing stdout (`json` = array; `manifest` = objek manifest penuh)
  --status STATUS               all|used|possibly-used|unused
  --progress MODE               auto|always|never
```

Default exclude: `**/.git/**`, `**/node_modules/**`, `**/graphify-out/**`, `target/**` (hanya root agar folder source seperti `src/target/` tetap ter-scan), `.asset-sieve.json`, serta path `--manifest` dan `--markdown-report` yang sedang ditulis.

## Opsi delete dan aturan filter

```text
asset-sieve delete
  --manifest FILE
  --min-size SIZE
  --max-size SIZE
  --ext EXT              CSV/repeatable, case-insensitive
  --apply                Aktifkan penghapusan permanen
  --yes                  Konfirmasi wajib bersama --apply
  --format table|json    Format output stdout (default table)
  --progress MODE        auto|always|never
```

Nilai ukuran menerima bytes, `KB`, `MB`, `GB`, `KiB`, `MiB`, atau `GiB`. Beberapa ekstensi bersifat OR; filter ekstensi, minimum size, maksimum size, dan status unused digabung dengan AND. Pada `--format json`, dry-run maupun apply mencetak satu objek JSON lengkap (`schema_version`, `dry_run`, `root`, `selected`, `selected_bytes`, `deleted`, `freed_bytes`, `failures`), termasuk saat sebagian penghapusan gagal (dengan exit code non-zero).

## Manifest dan safety

Manifest JSON adalah snapshot audit dan kontrak antara `scan` dengan `delete`. Setiap record berisi root canonical, relative path, ukuran, waktu modifikasi, MIME, status, references, dan fingerprint BLAKE3.

Format manifest saat ini adalah schema **v5**. Manifest v4 ke bawah ditolak oleh `delete` karena dapat menandai aset aktif (seperti resource Android atau varian resolusi Flutter) sebagai `unused`; jalankan ulang `asset-sieve scan` sebelum menghapus.

Saat `delete --apply --yes`, setiap file dicek ulang:

1. schema manifest didukung dan root masih canonical;
2. path relatif tidak absolute/tidak mengandung `..`;
3. hasil canonicalization tetap berada di dalam root;
4. target adalah regular file, bukan symlink/directory;
5. ukuran dan fingerprint sama dengan hasil scan.

Jika validasi gagal, file dilewati, error dirangkum, dan command keluar non-zero. Jalankan scan ulang sebelum retry. Penghapusan bersifat permanen; gunakan version control atau backup.

## Progress dan output automation

Mode `auto` hanya menggambar progress pada stderr ketika terhubung ke terminal. Stdout tetap bersih untuk table/JSON/manifest. Gunakan `--progress always` untuk memaksa progress atau `--progress never` untuk CI/script/AI agent.

```bash
# Legacy array JSON (simpan di luar repo agar tidak dibaca scan berikutnya)
asset-sieve scan . --format json --progress never > /tmp/assets.json

# Objek manifest lengkap tanpa menulis file ke repo
asset-sieve scan . --no-manifest --format manifest --progress never > /tmp/manifest.json
```

Simpan file output redirect (`scan --format json`, `delete --format json`, atau `--markdown-report`) di luar direktori repo (misalnya `/tmp/`) agar laporan lama yang memuat daftar path aset tidak ikut dibaca sebagai referensi pada scan berikutnya.

Manifest lengkap tetap ditulis (kecuali `--no-manifest`) meskipun `--status` membatasi listing stdout. Pada `--format manifest`, `summary` tetap utuh sementara `assets` disaring oleh `--status`.

Lihat [AGENTS.md](AGENTS.md) untuk panduan workflow khusus AI agent.

## Exit behavior

- `0`: operasi berhasil; dry-run tidak mengubah file.
- non-zero: argumen/config salah, scan/read gagal, manifest stale/invalid, atau setidaknya satu penghapusan gagal.

## Pengembangan

```bash
cargo fmt -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
```

Lihat [ARCHITECTURE.md](ARCHITECTURE.md) untuk flow internal, [CONTRIBUTING.md](CONTRIBUTING.md) untuk aturan kontribusi, dan [RELEASING.md](RELEASING.md) untuk proses rilis.

## Lisensi

MIT. Lihat [LICENSE](LICENSE).
