# Contributing

1. Buat perubahan yang kecil dan terfokus.
2. Pertahankan invariant bahwa hanya `AssetStatus::Unused` dapat dipilih untuk delete.
3. Tambahkan fixture/test untuk pola bahasa, format gambar, atau edge case baru.
4. Jalankan `cargo fmt -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, dan `cargo test`.
5. Perubahan schema manifest harus menaikkan `MANIFEST_SCHEMA_VERSION` dan menjelaskan migrasinya.

Error harus membawa context path/operasi, output automation harus tetap di stdout, dan progress/log manusia harus tetap di stderr.

