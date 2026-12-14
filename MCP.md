# Deploy Runner MCP

Server lokal ini memakai stdio dan database Deploy Runner milik pengguna Windows yang menjalankannya. Agen dapat mendaftarkan project tanpa membuka aplikasi desktop. Pemantauan Git dan eksekusi tetap memerlukan desktop atau service yang aktif.

## Pemakaian di Codex

Jalankan perintah berikut sekali dari folder source Deploy Runner setelah membuat paket versi 0.3.5 atau lebih baru. Ganti folder contoh dengan direktori induk project yang boleh diakses agen.

```powershell
./scripts/register-mcp.ps1 -Workspace 'C:\work\projects'
codex mcp get deploy_runner
```

Script mendaftarkan executable versi tertentu pada Codex pengguna saat ini. Buka sesi baru agar daftar tool dimuat ulang. Setelah memperbarui paket, jalankan lagi dengan `-Replace` untuk memindahkan pendaftaran ke versi baru. Hapus pendaftaran dengan `codex mcp remove deploy_runner`. Untuk klien MCP lain yang mendukung stdio, gunakan executable lokal sebagai command dan argumen `["--mcp","--root","C:\\work\\projects"]`. Jalankan klien dengan akun Windows yang sama.

## Contoh instruksi untuk agen

> Pakai MCP deploy_runner. Periksa C:\work\projects\toko-api dan daftarkan jika belum ada. Gunakan workflow yang sudah ada. Jika belum ada, buat template sesuai project dan pantau production setiap 30 detik. Gunakan server Toko dengan path /var/www/toko-api. Tampilkan hasil setup dan hal yang masih harus disiapkan. Jangan push atau deploy.

1. Panggil `list_workspace` untuk melihat project di bawah root, nama dan ID server tersimpan, runtime terdaftar, serta status runner. Nama server dan runtime bersifat global. Akses daftar project dibatasi ke root yang dipilih.
2. Panggil `inspect_project` untuk membaca metadata dan melihat rencana tanpa menulis file project. Jika ada beberapa workflow, pilih salah satu dengan parameter `workflow` berisi nama file. Pilih server berdasarkan ID yang sesuai. Jangan menebak server atau path.
3. Untuk YAML buatan sendiri, periksa dengan `validate_workflow` menggunakan parameter `yaml`. Simpan file di `.deploy/workflows/` melalui editor project sebelum pendaftaran. Hindari password atau token di YAML. Gunakan referensi secret.
4. Setelah pengguna meminta pendaftaran, panggil `setup_project` dengan parameter yang sama seperti pratinjau. Periksa hasilnya dengan `list_workspace`.

Contoh parameter untuk project baru yang belum memiliki workflow:

```json
{
  "path": "C:\\work\\projects\\toko-api",
  "source": "remote",
  "branch": "production",
  "watch_seconds": 30,
  "server_id": "ID_DARI_LIST_WORKSPACE",
  "destination": "/var/www/toko-api"
}
```

## Perilaku setup

- `source` menerima `auto`, `remote`, `git_local`, atau `folder`. Mode otomatis mengutamakan origin yang didukung, kemudian Git lokal, kemudian folder. Git Remote memakai branch workflow atau production secara default. Git lokal memakai HEAD.
- `watch_seconds` hanya berlaku saat membuat workflow Git Remote baru. Jika dihilangkan, template baru hanya dapat dipicu manual. Untuk workflow yang sudah ada, ikuti trigger di file tersebut.
- Jika ada workflow, MCP menggunakannya tanpa menimpa file. Jika tidak ada, MCP dapat membuat starter Go, Node.js, Bun, Laravel atau pemeriksaan sederhana untuk project custom. Template tidak menebak perintah restart, migrasi, build Flutter, atau folder hasil build khusus seperti dist untuk SPA.
- Tanpa server dan destination, starter hanya melakukan pemeriksaan atau build lokal. Untuk target remote, berikan keduanya saat pendaftaran. Jika workflow sudah menentukan environment, keduanya wajib diisi. Untuk custom dengan target remote, buat YAML sendiri. Periksa file yang akan disinkronkan sebelum menyetujui deploy.
- Hasil `already_registered` tidak mengubah project. Gunakan desktop untuk mengedit project yang sudah terdaftar. Workflow pilihan baru memerlukan persetujuan setiap deploy. Workflow lain yang ditemukan perlu ditinjau lewat desktop. Tidak ada tool untuk persetujuan, deploy, mengubah sakelar, membaca secret, atau mengakses shell.
- Jika memakai Git, pastikan YAML masuk ke commit pada branch target. MCP tidak melakukan commit atau push. Pemeriksaan Git pertama menyimpan titik awal. `unregisteredRuntimes` menampilkan kebutuhan yang belum cocok dengan runtime terdaftar, bukan hasil pengunduhan atau instalasi.
- Uji lokal dengan `node scripts/test-mcp.mjs release/latest/deploy-runner.exe` memakai Node.js yang menyediakan node:sqlite. Tes memakai direktori dan database sementara.
