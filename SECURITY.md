# Security policy

`asset-sieve delete --apply --yes` melakukan penghapusan permanen. Laporkan path traversal, symlink escape, TOCTOU yang dapat dieksploitasi, atau bypass validasi manifest secara privat kepada maintainer sebelum publikasi.

Jangan menjalankan manifest dari pihak yang tidak dipercaya. Tool melakukan containment dan fingerprint validation, tetapi manifest tetap merupakan input yang mengarahkan operasi filesystem.

