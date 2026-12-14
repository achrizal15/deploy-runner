# Deploy Runner

Aplikasi Windows x64 untuk mengelola deployment dari komputer sendiri. Runner, penyimpanan SQLite dan Windows Service menggunakan Rust. Antarmuka desktop menggunakan Tauri, Vue 3 dan TypeScript.

[Unduh rilis terbaru](https://github.com/achrizal15/deploy-runner/releases/latest) dalam bentuk installer atau ZIP portable. Gunakan satu salinan aplikasi pada satu waktu.

## Riwayat Git

Di **Run history**, cari berdasarkan branch, judul commit, atau sebagian SHA. Buka satu run untuk menyalin SHA lengkap lewat **Copy SHA**. Label **Expected commit** menunjukkan target yang belum dikonfirmasi oleh checkout.

Mulai v0.3.6, **Git commands** dan **Export** memuat perintah Git bawaan runner. Alamat sumber diganti dengan `<source>`. Perintah di terminal pengguna atau di dalam skrip workflow tidak dilacak. Redeploy memakai snapshot dari run asal. Run lama tetap menampilkan SHA jika tersedia.

## Setup melalui agen

Lihat [Deploy Runner MCP](MCP.md) untuk mendaftarkan project dari Codex atau klien MCP lokal lain.

## Mulai dengan Smart Setup

1. Pasang **Setup** atau ekstrak **Portable** ke folder yang bisa ditulis pengguna dan buka `deploy-runner.exe`. Windows memerlukan WebView2, Git, OpenSSH, PowerShell dan curl.
2. Pilih **Add Project → Browse**. Periksa sumber, branch dan workflow yang terdeteksi di `.deploy/workflows/`. Untuk proyek baru pilih Go, Laravel, Bun, Node.js atau Custom.
3. Periksa runtime. Gunakan **Advanced settings** untuk menentukan versi, **Detect** untuk memindai ulang atau **Runtimes → Download** bila diperlukan.
4. Pilih **Add Server** atau gunakan server tersimpan. Gunakan password terenkripsi atau SSH key dan host key yang sudah diverifikasi. Pilih **Browse server** untuk menelusuri folder yang ada. **Test connection & folder** memeriksa koneksi dan hak baca. Periksa izin tulis dan restart sebelum deploy.
5. Di **Visual**, seret langkah atau gunakan tombol panah dan **Add step**. Gunakan **YAML** untuk konfigurasi lanjutan. Templat memakai sinkronisasi langsung dan backup incremental. Go menargetkan Linux AMD64. Sesuaikan output build, dependensi server, restart, migrasi dan health check. Templat tidak menjalankan migrasi database otomatis.
6. **Save** menyimpan workflow di folder proyek. Untuk sumber Git, commit file pada branch yang dipakai. Git Remote mendukung pilihan **Use local YAML if absent from branch** dengan persetujuan manual. Jika file sudah ada di branch, runner memakai versi commit tersebut. Gunakan **Rescan** setelah mengedit file di luar aplikasi.
7. Pada **Projects → Workflows**, gunakan sakelar **Require approval before deploy**. **On** meminta persetujuan untuk setiap deployment. Periksa commit dan **Snapshot**, lalu pilih **Approve**. **Off** menjalankan deployment langsung ketika dipicu. Run yang sudah menunggu persetujuan tetap memerlukan keputusan. Workflow yang baru disimpan langsung memakai **On**. Untuk workflow yang ditemukan lewat **Rescan**, buka **Review workflow** dan pilih **Save** setelah memeriksanya. Lihat **Run history** untuk 300 run terakhir. **Export** menyimpan baris log yang telah dimuat.

Untuk uji tanpa server, pilih **Try example** di dashboard kosong atau gunakan contoh [Go](examples/go), [Bun](examples/bun) dan [PHP](examples/php) sebagai Local Folder. Pada strategi `scripted`, urutan akhir wajib `archive` kemudian `publish`. **Build only** tetap menjalankan perintah lokal. Tinjau workflow dan uji di staging lebih dahulu.

## Interval pemeriksaan Git

Pada **Projects → Workflows**, pilih **Check interval** untuk workflow Git Remote yang memantau branch aktif. Pilih 10 detik, 30 detik, 1 menit, 5 menit, atau **Custom** (1–86400 detik). **Save** menyimpan interval pada runner ini tanpa mengubah YAML atau kebijakan approval. **Follow YAML** mengembalikan interval dari workflow. Waktu pemeriksaan juga dipengaruhi durasi koneksi Git dan antrean pemeriksaan.

## Mode eksekusi

Tombol **X** menyembunyikan jendela ke system tray. Klik ikon tray atau buka kembali aplikasi untuk menampilkan jendela. Pilih **Quit Deploy Runner** di menu tray setelah deployment selesai untuk keluar. Mode desktop memerlukan sesi Windows yang aktif. Buka aplikasi kembali setelah login. Data berada di `%LOCALAPPDATA%\DeployRunner`.

Windows mengirim notifikasi saat deployment menunggu approval, selesai, gagal, dibatalkan, terputus, atau di-rollback. Klik notifikasi untuk membuka detail run. Persetujuan hanya diberikan lewat tombol **Approve**. Gunakan **Settings → Test notification** untuk memeriksa notifikasi. Saat memakai Windows Service, biarkan aplikasi desktop aktif di tray untuk menerima notifikasi.

Gunakan **Settings → Enable Background Service** untuk menjalankan runner sebagai `NT SERVICE\DeployRunner`. Periksa ringkasan, pilih kredensial yang diizinkan, lalu konfirmasi migrasi dan permintaan administrator. Runner menunggu pekerjaan aktif, menyalin database, riwayat, snapshot dan runtime terkelola ke `%ProgramData%\DeployRunner`, lalu mengecek akses dari akun service. Database desktop tetap disimpan. Migrasi menolak menimpa database service yang sudah ada.

Periksa hasil di Settings. Akun service memiliki PATH, profil Git dan known_hosts tersendiri. Sesuaikan izin folder atau key bila perlu. Alias SSH pribadi mungkin perlu diganti dengan alamat Git asli dan key khusus. Uji sebelum mengaktifkan kembali workflow. Untuk melepas service gunakan `scripts/uninstall-service.ps1` sebagai administrator. Data mode service tetap disimpan dan tidak disalin balik otomatis.

## Pembaruan

Aplikasi memeriksa GitHub Releases saat dibuka dan setiap enam jam. Gunakan **Settings → Check for updates** untuk memeriksa langsung. Saat Anda memilih **Update & restart**, runner memverifikasi tanda tangan RSA manifest dan SHA-256 executable. Setelah pekerjaan aktif selesai, aplikasi menyimpan salinan database dan mengganti executable serta service yang terpasang. Windows meminta izin administrator untuk service. Bila pemasangan gagal, updater mencoba memulihkan executable sebelumnya.

Tanda tangan manifest pembaruan terpisah dari Authenticode. Installer dan EXE belum memiliki sertifikat penerbit Windows. Gunakan halaman rilis resmi untuk unduhan pertama.

## Definisi workflow

Simpan satu file `.yml` atau `.yaml` per workflow di `.deploy/workflows/`, lalu gunakan **Rescan** setelah perubahan. Daftar dan pemicu berasal dari pemindaian folder yang dipilih. Saat run dibuat, eksekusi memakai YAML dari snapshot. Untuk Git, commit file workflow terlebih dahulu. File baru dan file yang diganti namanya perlu aktivasi desktop. Skema ini khusus Deploy Runner. Contoh lengkap tersedia di [check.yml](examples/hello/.deploy/workflows/check.yml) dan [production.yml](examples/production.yml).

```yaml
name: Check backend
on:
  manual: true
  schedule:
    - cron: "0 2 * * *"
  git:
    branches: [main]
    interval: 60s
runtime:
  go: "1.26"
concurrency:
  group: backend
  strategy: fifo
steps:
  - name: Test
    run: go test ./...
  - name: Build
    run: go build -o dist/app.exe .
```

- YAML menerima `steps` atau `jobs.<nama>.steps`. Job dijalankan berurutan sesuai urutan deklarasi. Gunakan `runs-on: local` untuk Windows PowerShell atau `remote` untuk perintah SSH. Aksi bawaan adalah `upload`, `sync` dan `http`. Periksa [schema.rs](src-tauri/src/schema.rs) untuk field dan validasi.
- **Git Local** mengambil commit lokal. **Git Remote** mengambil branch dari origin atau URL Git SSH/HTTPS tanpa token tertanam. Tetapkan nama branch secara eksplisit agar sesuai dengan daftar pemicu. Poll pertama menyimpan titik acuan. Jadwal cron lima kolom memakai waktu lokal dan melewati jadwal yang terlewat ketika komputer mati.
- **Local Folder** menyalin isi folder saat persiapan. Salinan melewati symlink, .git, node_modules, .env, .env.*, *.pem dan *.key. Tambahkan pola glob ke `.deployignore`, satu per baris. Periksa sendiri file sensitif lain. Snapshot diperiksa menggunakan SHA-256 sebelum dieksekusi.
- **FIFO** berlaku jika strategi kosong. Pilihan lain adalah `latest-only`, `cancel-previous`, dan `parallel` dengan `max-parallel`. Runner membatasi enam tugas aktif. Kunci host, port dan path berlaku selama run untuk target yang sama. Hindari alias host dan path yang tumpang tindih. Pembatalan proses lokal tidak menjamin proses yang sudah berjalan di server ikut berhenti.
- Versi runtime berasal dari YAML, pengaturan proyek seperti `go=1.26,bun=1.4`, deteksi file proyek, kemudian default global. Gunakan nama executable dalam huruf kecil. Deteksi mendukung versi sederhana dan sebagian ekspresi semver. Runtime Manager hanya mengunduh arsip Windows x64 Go, Bun, atau PHP NTS setelah pengguna memilih **Download** dan memasukkan SHA-256 resmi. Ketersediaan bergantung pada distribusi versi tersebut. Composer dan Node.js dapat dideteksi dari PATH. Jika belum tersedia, pasang secara terpisah. Pilih **Resume** saat kebutuhan runtime sudah lengkap.
- Atur secret di **Secrets & variables**. Contoh referensi di YAML adalah `${{ secrets.TOKEN }}`, `${{ vars.APP_ENV }}`, dan `${{ environment.path }}`. Gunakan field env untuk menyampaikan nilai kepada perintah. Prioritas dimulai dari environment, proyek, lalu global. Berikan akses global hanya ke proyek yang memerlukannya. Saat Resume dan Redeploy as New, runner memeriksa izin serta mengambil nilai terbaru.
- DPAPI melindungi secret saat disimpan dengan cakupan pengguna pada desktop dan mesin pada mode service. Lindungi direktori data dengan ACL. Proyek berbagi akun proses. Direktori kerja terpisah tidak membatasi akses perintah shell ke komputer. Jalankan hanya proyek dan skrip tepercaya. Masking teks literal pada output tidak menutupi nilai yang telah diubah atau dicetak sebagian. Hindari kredensial dalam URL, perintah, dan file yang masuk snapshot.

## Deploy ke server uji

Buat koneksi di **Servers** dengan password atau key SSH dan file known_hosts yang telah diverifikasi. Buat environment di **Projects → Environments** dengan nama yang sesuai dengan YAML. Satu environment memakai satu server dan satu direktori tujuan POSIX absolut tanpa spasi. Gunakan direktori khusus aplikasi dan akun server dengan hak terbatas.

Transfer memakai stream OpenSSH dengan verifikasi SHA-256. Server perlu shell POSIX dan GNU coreutils termasuk realpath, sha256sum, find, cp serta mv. Mode `update` mempertahankan file yang hanya ada di server. Mode `tracked` merupakan default dan memakai manifest hasil sinkronisasi sukses sebelumnya. Mode `mirror` menghapus file yang tidak ada di sumber dalam cakupan sinkronisasi. Uji pola exclude dahulu di target sementara. Kebijakan konflik dapat berupa `fail` (default), `backup`, `skip`, atau `overwrite`.

**Direct** memperbarui folder aktif. Backup incremental menyimpan file terdampak di direktori saudara dengan akhiran `.deploy-backups/<id>`. Backup full menyalin direktori aktif, termasuk data yang sudah ada di sana. Pastikan kapasitas dan izin direktori memadai. Mematikan backup sekaligus meminta rollback akan ditolak. Gunakan satu langkah sinkronisasi per target per run.

**Atomic** menyiapkan `releases/<id>` dan memindahkan symlink `current` setelah langkah workflow selesai. Siapkan item `shared` terlebih dahulu. Arahkan web server ke `current`. Gunakan `deployment.health-check` untuk pemeriksaan setelah aktivasi. Aksi HTTP di dalam steps berlangsung sebelum aktivasi. Rollback file dapat diatur menjadi automatic, manual, atau disabled (default). Release pertama belum memiliki versi sebelumnya. Perubahan database, restart layanan dan perintah eksternal memerlukan prosedur pemulihan terpisah.

## Batas penggunaan

- Uji deployment ke staging lebih dahulu. Jika koneksi terputus, periksa kondisi server dan backup sebelum mencoba ulang. Pemulihan otomatis setelah koneksi pulih dan pembersihan otomatis snapshot, log, release serta backup belum tersedia. Field keep dan keep-releases divalidasi tetapi belum memangkas data.
- Koneksi SSH nyata, pergantian symlink di server, unduhan runtime resmi dan startup service sebelum login memerlukan verifikasi di lingkungan tujuan. Gunakan service hanya untuk satu operator tepercaya.
- Git polling memantau satu branch per proyek. Rescan diperlukan untuk menemukan workflow baru dan memperbarui pemicu. Perubahan skrip yang dipanggil YAML tetap dapat mengubah perilaku tanpa mengubah YAML.

## Build dan tes

Gunakan Windows x64, Rust stable MSVC, Visual Studio C++ Build Tools, Windows SDK, WebView2, Git dan Node.js. Skrip env.ps1 menambahkan Cargo pada sesi saat ini serta memakai kit lokal jika ada.

```powershell
. .\scripts\env.ps1
npm.cmd ci
cargo test --release
npm.cmd run tauri -- build --bundles nsis
$env:RUN_STACK_TESTS='1'
npm.cmd run test:e2e
```

Untuk pengembangan gunakan `npm.cmd run tauri -- dev`. Tes desktop membuka WebView2 pada data sementara. Tes stack membutuhkan Go, Bun dan PHP di PATH. Tes sinkronisasi menggunakan Git Bash di Windows untuk mensimulasikan target lokal.

## Menyiapkan rilis

Versi mengikuti `src-tauri/Cargo.toml`. Jalankan `scripts/package.ps1` pada mesin penerbit yang memiliki kunci penandatanganan. Paket ada di `release/versions/vX.Y.Z/` dan salinan terbaru ada di `release/latest/`. Publikasikan installer, ZIP portable, `deploy-runner.exe`, `latest.json` dan `latest.json.sig` pada tag yang sesuai. Lindungi profil Windows penerbit.

Untuk fork, sesuaikan alamat rilis di `updates.rs`. Gunakan profil penerbit terpisah, buat kunci publik fork dengan `scripts/sign-release.ps1 -Initialize` saat file kunci publik belum ada, kemudian build ulang. Jangan sertakan kunci privat atau data proyek pengguna di repositori.
