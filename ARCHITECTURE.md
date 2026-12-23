# Arsitektur asset-sieve

## Tujuan desain

Tool harus cepat pada monorepo, tetap dapat dipakai dalam pipeline, dan lebih memilih false-positive aman (`possibly-used`) daripada false-negative berbahaya yang membuat aset aktif terhapus.

## Flow scan

```mermaid
flowchart LR
    A[Parse CLI] --> B[Canonicalize root dan compile excludes]
    B --> C[Load .gitignore or ask for exclusion choice]
    C --> D[Walk asset roots]
    D --> E[Extension + magic/MIME detection]
    E --> F[Size, mtime, BLAKE3 fingerprint]
    C --> G[Walk supported source files]
    F --> H[Build normalized path patterns]
    G --> I[Parallel source reads]
    H --> J[Aho-Corasick exact matching]
    I --> J
    I --> K[Dynamic prefix/glob detection]
    J --> L[Aggregate file:line:column]
    K --> L
    L --> M[Used / PossiblyUsed / Unused]
    M --> N[Stdout listing + atomic JSON manifest + optional Markdown report]
```

Discovery membaca `.gitignore` root melalui crate `ignore`; aturan yang sama diterapkan pada inventory aset dan source. Jika `.gitignore` tidak tersedia, CLI interaktif meminta konfirmasi atau path/glob exclude (koma/pipe); CI harus memakai `--continue-without-gitignore` atau `--exclude`. Source analysis menggunakan Rayon. Progress state bersifat thread-safe dan seluruh UI diarahkan ke stderr. Listing/JSON automation berada di stdout.

## Flow delete

```mermaid
flowchart LR
    A[Read manifest] --> B[Validate schema dan root]
    B --> C[Select status Unused]
    C --> D[AND size filters]
    D --> E[AND extension filter]
    E --> F[Print dry-run plan]
    E --> G{apply + yes?}
    G -- no --> F
    G -- yes --> H[Revalidate each path, type, size, hash]
    H --> I[Remove file]
    I --> J[Counter running/total + ETA]
    J --> K[Summary; non-zero on partial failure]
```

`used` dan `possibly-used` tidak mempunyai jalur menuju deletion plan. Ini adalah invariant domain, bukan hanya default UI.

## Modul

- `cli.rs`: kontrak Clap, subcommand, value enum, dan parser ukuran.
- `scanner.rs`: discovery, format detection, hashing, source matching, lokasi reference, manifest.
- `dynamic.rs`: bounded symbolic evaluator untuk concat, ternary, template interpolation, dan anchored fallback.
- `advice.rs`: constant advice catalog yang dipilih berdasarkan keluarga dynamic pattern.
- `model.rs`: schema serializable yang menjadi boundary scan/delete.
- `deletion.rs`: selection, dry-run, containment/staleness validation, execution.
- `uninstall.rs`: dry-run global-uninstall wrapper yang mendelegasikan penghapusan ke `cargo uninstall`.
- `progress.rs`: progress mode dan template running/total/elapsed/ETA.
- `output.rs`: table/JSON stdout serta laporan Markdown reviewer-friendly.
- `main.rs`: wiring tipis; error dipropagasikan dengan context.

## Strategi pencocokan

Setiap path aset dinormalisasi ke separator `/`. Scanner membangun full root-relative path dan suffix yang masih memiliki minimal dua komponen. Semua pattern dicari dalam satu lintasan per source memakai Aho-Corasick. Boundary karakter mencegah `icon.png` dianggap cocok dengan `icon.png.bak`.

Semua match yang tumpang tindih dibaca, sehingga `x.png.webp` tetap ditemukan walau `x.png` juga ada. Teks dengan percent-encoding dicocokkan sekali lagi setelah di-decode.

Basename tunggal tidak pernah dianggap exact karena nama yang sama lazim muncul di banyak package. Kemunculannya dicatat sebagai `filename_only` pada semua aset bernama sama, sehingga statusnya minimal `possibly-used`. Petunjuk ini diabaikan hanya bila path dengan direktori yang berakhir di posisi yang sama sudah cocok secara exact.

Dynamic detector mencatat prefix dan suffix literal di sekitar interpolation, wildcard glob, `require.context`, dan `//go:embed`. Alias bundler (`@/`, `~/`) tidak di-resolve; setiap ekor prefix yang masih memuat direktori dicoba, ditambah path relatif terhadap file source. Filter regex `require.context` dan sisa pola glob ikut diperiksa, sehingga pola untuk `.spec.ts` tidak menahan gambar; filter yang tidak dapat dibaca menahan semua aset di direktorinya. Aset yang cocok diberi reference `dynamic_pattern`.

Ekspresi dengan alternatif finite dievaluasi hingga batas 64 hasil, panjang 4 KiB, dan depth 8. Hasil lengkap dicatat sebagai `static_expansion` dan dianggap `used`. Nilai runtime yang tidak diketahui mempertahankan prefix/suffix literal; hanya alias path dengan `starts_with(prefix)` dan `ends_with(suffix)` yang menjadi `possibly-used`. Pola tanpa directory anchor ditolak agar satu variabel bebas tidak menahan seluruh repository; suffix boleh kosong karena nama file sering dibawa utuh oleh variabel.

Summary mengagregasi count dan byte size secara terpisah untuk `used`, `possibly-used`, dan `unused`. Invariant yang diuji: ketiga subtotal byte harus sama dengan `total_bytes`.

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
