# Arsitektur asset-sieve

## Tujuan desain

Tool harus cepat pada monorepo, tetap dapat dipakai dalam pipeline, dan lebih memilih false-positive aman (`possibly-used`) daripada false-negative berbahaya yang membuat aset aktif terhapus.

## Flow scan

```mermaid
flowchart LR
    A[Parse CLI] --> B[Canonicalize root dan compile excludes]
    B --> C[Check root .gitignore or prompt, build ignore::WalkBuilder]
    C --> D[Walk asset roots with nested .gitignore & pruned excludes]
    D --> E[Extension + magic/MIME detection]
    E --> F[Size, mtime, BLAKE3 fingerprint]
    C --> G[Walk supported source files excluding generated outputs]
    F --> H[Build normalized path & Android resource matchers]
    G --> I[Parallel source reads]
    H --> J[Aho-Corasick exact, filename, and Android matching]
    I --> J
    I --> K[Dynamic evaluator & interpolation/glob/embed detection]
    J --> L[Aggregate file:line:column & Flutter resolution variants]
    K --> L
    L --> M[Used / PossiblyUsed / Unused]
    M --> N[Stdout table/JSON/manifest + optional atomic manifest & Markdown]
```

Discovery menggunakan `ignore::WalkBuilder` dengan `git_ignore(true)`, `git_exclude(true)`, `require_git(false)`, serta menonaktifkan `parents`, `git_global`, dan `.ignore` agar nested `.gitignore` dan `.git/info/exclude` berlaku konsisten di monorepo tanpa bergantung pada konfigurasi mesin. Jika root tidak memiliki `.gitignore`, CLI interaktif meminta konfirmasi atau path/glob exclude (koma/pipe); non-TTY langsung gagal dengan instruksi memakai `--continue-without-gitignore` atau `--exclude`. Direktori yang dikecualikan dipangkas pada `filter_entry` sebelum isinya ditelusuri. Default exclude bersifat rekursif untuk `.git`, `node_modules`, dan `graphify-out`, sedangkan `target` hanya di root agar folder source seperti `src/target/` tetap ter-scan. Path output (`--manifest` jika bukan `--no-manifest`, dan `--markdown-report`) di-resolve terhadap CWD lalu di-canonicalize sampai ancestor terdekat yang ada agar tidak meracuni scan berikutnya. Source analysis menggunakan Rayon. Progress state bersifat thread-safe dan seluruh UI diarahkan ke stderr; listing/JSON/manifest automation berada di stdout.

## Flow delete

```mermaid
flowchart LR
    A[Read manifest] --> B[Validate schema dan root]
    B --> C[Select status Unused]
    C --> D[AND size filters]
    D --> E[AND extension filter]
    E --> F["Print dry-run plan (table/JSON)"]
    E --> G{apply + yes?}
    G -- no --> F
    G -- yes --> H[Revalidate each path, type, size, hash]
    H --> I[Remove file]
    I --> J[Counter running/total + ETA]
    J --> K["Output summary (table/JSON); non-zero on partial failure"]
```

`used` dan `possibly-used` tidak mempunyai jalur menuju deletion plan. Ini adalah invariant domain, bukan hanya default UI.

## Modul

- `cli.rs`: kontrak Clap, subcommand, value enum (`OutputFormat`, `DeleteOutputFormat`), `--no-manifest`, dan parser ukuran.
- `scanner.rs`: discovery berbasis `ignore::WalkBuilder`, format detection, hashing, exact/Android/dynamic source matching, propagasi varian resolusi Flutter, lokasi reference, dan manifest.
- `dynamic.rs`: bounded symbolic evaluator untuk concat, ternary, template interpolation (termasuk string Dart dengan kutip bersarang & multi-baris), `OnceLock`-cached Angular binding regex, guard konteks navigasi relatif, dan anchored fallback.
- `advice.rs`: constant advice catalog yang dipilih berdasarkan keluarga dynamic pattern.
- `model.rs`: schema serializable v5 (`Manifest`, `DeleteReport`) yang menjadi boundary scan/delete dan output JSON.
- `deletion.rs`: selection deterministik, dry-run, containment/staleness validation, execution, dan output table/JSON (termasuk partial failure).
- `uninstall.rs`: dry-run global-uninstall wrapper yang mendelegasikan penghapusan ke `cargo uninstall`.
- `progress.rs`: progress mode dan template running/total/elapsed/ETA.
- `output.rs`: table/JSON/manifest stdout serta laporan Markdown reviewer-friendly.
- `main.rs`: wiring tipis; error dipropagasikan dengan context.

## Strategi pencocokan

Setiap path aset dinormalisasi ke separator `/`. Scanner membangun full root-relative path dan suffix yang masih memiliki minimal dua komponen. Semua pattern dicari dalam satu lintasan per source memakai Aho-Corasick. Boundary karakter mencegah `icon.png` dianggap cocok dengan `icon.png.bak`.

Semua match yang tumpang tindih dibaca, sehingga `x.png.webp` tetap ditemukan walau `x.png` juga ada. Teks dengan percent-encoding dicocokkan sekali lagi setelah di-decode.

Basename tunggal tidak pernah dianggap exact karena nama yang sama lazim muncul di banyak package. Kemunculannya dicatat sebagai `filename_only` pada semua aset bernama sama, sehingga statusnya minimal `possibly-used`. Petunjuk ini diabaikan hanya bila path dengan direktori yang berakhir di posisi yang sama sudah cocok secara exact.

Dynamic detector mencatat prefix dan suffix literal di sekitar interpolation, wildcard glob, `require.context`, dan `//go:embed`. Alias bundler (`@/`, `~/`) tidak di-resolve; setiap ekor prefix yang masih memuat direktori dicoba, ditambah path relatif terhadap file source. Filter regex `require.context` dan sisa pola glob ikut diperiksa, sehingga pola untuk `.spec.ts` tidak menahan gambar; filter yang tidak dapat dibaca menahan semua aset di direktorinya. Aset yang cocok diberi reference `dynamic_pattern`.

Ekspresi dengan alternatif finite dievaluasi hingga batas 64 hasil, panjang 4 KiB, dan depth 8 — termasuk interpolasi string Dart (`'...'`/`"..."`, bukan raw string `r'...'`). Hasil lengkap dicatat sebagai `static_expansion` dan dianggap `used`, serta span yang diekspansi penuh dilewati oleh regex interpolasi generik agar tidak menahan folder secara berlebihan. Nilai runtime yang tidak diketahui mempertahankan prefix/suffix literal; hanya alias path dengan `starts_with(prefix)` dan `ends_with(suffix)` yang menjadi `possibly-used`. Pola tanpa directory anchor ditolak agar satu variabel bebas tidak menahan seluruh repository; suffix boleh kosong karena nama file sering dibawa utuh oleh variabel. Pola traversal relatif murni (`./`, `../`) tanpa suffix dan tanpa interpolasi lanjutan hanya diabaikan bila berada di konteks navigasi (`navigate`, `navigateByUrl`, `routerLink`, `router.push`, `router.replace`), sehingga `new URL(...)` dan `import(...)` tetap menahan aset.

Untuk mobile: aset di `**/res/{drawable,mipmap}[-qualifier]/` dicocokkan berdasarkan tipe dan nama resource sebelum titik pertama (`bg.9.png` -> `bg`) melalui `@drawable/x`, `@mipmap/x`, `@<pkg>:drawable/x`, `resource://drawable/x`, `android.resource://<pkg>/drawable/x`, `R.drawable.x`, `R.mipmap.x` (`exact` -> `used`) serta nama/path bertipe dalam tanda kutip seperti `'mipmap/x'` atau `'ic_stat'` (`filename_only` -> `possibly-used`). Setelah pencocokan sumber selesai, varian resolusi Flutter (`<angka>x/` atau `<angka>.<angka>x/`) mewarisi status `used`/`possibly-used` dari base asset di folder induknya beserta referensi turunan `resolution_variant`.

Summary mengagregasi count dan byte size secara terpisah untuk `used`, `possibly-used`, dan `unused`. Invariant yang diuji: ketiga subtotal byte harus sama dengan `total_bytes`. Manifest schema dinaikkan ke v5 sehingga `delete` menolak manifest v4 ke bawah yang berpotensi menandai aset mobile aktif sebagai `unused`.

## Kompleksitas

Misalkan `F` jumlah file, `S` total byte source, `P` total panjang pattern aset, dan `R` jumlah match:

- discovery: `O(F)`;
- konstruksi matcher: `O(P)`;
- exact scan: mendekati `O(S + R)`;
- hashing: `O(total bytes aset)`;
- memory utama: inventory/manifest, matcher, serta satu source buffer per Rayon worker.

## Batasan sadar

- Referensi yang tidak menyisakan literal path/prefix tidak dapat dibuktikan oleh static analysis.
- Path di komentar atau source example juga dapat dihitung sebagai exact reference; ini dipilih untuk menghindari false-unused.
- Alias framework dipahami ketika hasil akhirnya tetap mengandung suffix path aset; resolver semantic penuh untuk semua bundler tidak dilakukan.
- Magic detection tidak mungkin mengenali setiap format proprietary. Gunakan `--asset-ext` untuk format tersebut.
- Ukuran yang dilaporkan adalah ukuran file di filesystem, bukan dimensi pixel.
- `--follow-links` berguna saat scan, tetapi delete tetap menolak target symlink.
- Aturan `.gitignore` (root maupun nested) dievaluasi langsung dari file ignore, bukan dari Git index. File yang sudah ter-track Git namun cocok dengan pola `.gitignore` tidak ikut di-scan.
