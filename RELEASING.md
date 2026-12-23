# Panduan rilis

Dokumen ini untuk maintainer. Cara memasang binary untuk pengguna ada di [README](README.md#instalasi).

## Gambaran alur

```mermaid
flowchart LR
    A[PR atau push ke main] --> B[CI: fmt, clippy, test di 3 OS]
    B --> C[Naikkan versi di Cargo.toml]
    C --> D[Push tag vX.Y.Z]
    D --> E{Tag sama dengan versi?}
    E -- tidak --> F[Rilis berhenti]
    E -- ya --> G[Test, build, dan smoke test per platform]
    G --> H[Arsip dan checksum SHA-256]
    H --> I[Draft GitHub Release]
    I --> J[Maintainer mengecek lalu publish]
```

`asset-sieve` adalah CLI, jadi tidak ada server yang di-deploy. Deploy berarti menerbitkan binary di GitHub Releases.

## Target

| Platform | Runner | Target Rust | Catatan |
|---|---|---|---|
| Linux x86_64 | `ubuntu-latest` | `x86_64-unknown-linux-musl` | Statis; tidak bergantung pada versi glibc |
| Windows x86_64 | `windows-latest` | `x86_64-pc-windows-msvc` | CRT statis; tidak perlu Visual C++ Redistributable |
| macOS Intel | `macos-26-intel` | `x86_64-apple-darwin` | |
| macOS Apple Silicon | `macos-26` | `aarch64-apple-darwin` | |

Label runner macOS dipensiunkan secara berkala. Bila job macOS tidak pernah mulai, cek [daftar runner](https://github.com/actions/runner-images) lalu perbarui [release.yml](.github/workflows/release.yml).

## Langkah rilis

1. Pastikan CI di `main` hijau.
2. Pilih versi. Selama masih `0.x`, perubahan yang memutus kompatibilitas (misalnya schema manifest) menaikkan angka tengah: `0.2.0` menjadi `0.3.0`. Perbaikan bug menaikkan angka terakhir.
3. Ubah `version` di `Cargo.toml`, lalu perbarui lockfile dan jalankan validasi:

   ```bash
   cargo check
   cargo fmt -- --check
   cargo clippy --locked --all-targets --all-features -- -D warnings
   cargo test --locked
   ```

4. Commit `Cargo.toml` dan `Cargo.lock`, lalu merge ke `main`.
5. Opsional: jalankan workflow **Build release binaries** secara manual dari tab **Actions**. Semua platform dibangun tanpa membuat release.
6. Buat dan push tag dari `main`:

   ```bash
   git tag -a v0.3.0 -m "v0.3.0"
   git push origin v0.3.0
   ```

7. Buka draft di halaman **Releases** dan jalankan daftar cek di bawah.
8. Tekan **Publish release**. Sebelum langkah ini, pengguna belum bisa mengunduhnya.

## Daftar cek sebelum publish

- [ ] Ada empat arsip dan empat file `.sha256`.
- [ ] Checksum cocok, minimal untuk satu arsip.
- [ ] `asset-sieve --version` sesuai tag.
- [ ] `scan` dan `delete` tanpa `--apply` dicoba pada satu project nyata.
- [ ] Catatan rilis menyebut perubahan yang memutus kompatibilitas dan apakah manifest harus dibuat ulang.

## Bila rilis bermasalah

- **Workflow gagal, belum di-publish:** hapus draft bila ada, perbaiki, lalu hapus dan buat ulang tag.
- **Sudah di-publish:** jangan ganti isi tag atau arsip. Tandai release sebagai bermasalah di catatannya, lalu terbitkan versi patch baru. Pengguna dapat kembali ke versi lama dengan memasang arsip versi tersebut dan menjalankan `scan` ulang.

## Code signing

Binary belum ditandatangani. macOS Gatekeeper dan Windows SmartScreen dapat memperingatkan pengguna yang mengunduh lewat browser. Untuk menghilangkannya:

- **macOS:** butuh keanggotaan Apple Developer, sertifikat Developer ID Application, dan notarization dengan `xcrun notarytool`.
- **Windows:** butuh sertifikat code signing dari CA atau layanan signing, lalu `signtool`. Peringatan SmartScreen bisa tetap muncul sampai reputasinya terbentuk.

Simpan kredensial signing sebagai GitHub Actions secrets, jangan di repository. Checksum hanya membuktikan file tidak rusak saat diunduh; checksum tidak membuktikan identitas penerbit.
