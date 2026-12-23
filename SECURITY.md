# Security policy

`asset-sieve delete --apply --yes` melakukan penghapusan permanen. Laporkan path traversal, symlink escape, TOCTOU yang dapat dieksploitasi, atau bypass validasi manifest secara privat lewat [Report a vulnerability](https://github.com/kevadamar/asset-sieve/security/advisories/new), bukan lewat issue publik.

Jangan menjalankan manifest dari pihak yang tidak dipercaya. Tool melakukan containment dan fingerprint validation, tetapi manifest tetap merupakan input yang mengarahkan operasi filesystem.

