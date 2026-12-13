use super::*;
use std::{
    ffi::OsString,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_service::{
    define_windows_service,
    service::*,
    service_control_handler::{self, ServiceControlHandlerResult as Reply},
    service_dispatcher,
};
pub static STOP: AtomicBool = AtomicBool::new(false);
define_windows_service!(entry, start);
pub fn service() -> Result<()> {
    service_dispatcher::start("DeployRunner", entry)?;
    Ok(())
}
fn start(_: Vec<OsString>) {
    let Ok(h) = service_control_handler::register("DeployRunner", |ctrl| match ctrl {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            STOP.store(true, Ordering::SeqCst);
            Reply::NoError
        }
        ServiceControl::Interrogate => Reply::NoError,
        _ => Reply::NotImplemented,
    }) else {
        return;
    };
    let set = |state, code| {
        h.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        })
    };
    let _ = set(ServiceState::Running, 0);
    let res = init().and_then(|_| runner::worker());
    if let Err(ref e) = res {
        let _ = fs::write(root().join("service-error.log"), e.to_string());
    }
    let _ = set(ServiceState::Stopped, if res.is_ok() { 0 } else { 1 });
}
#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}
#[link(name = "Crypt32")]
extern "system" {
    fn CryptProtectData(
        a: *const Blob,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
        f: u32,
        g: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        a: *const Blob,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
        f: u32,
        g: *mut Blob,
    ) -> i32;
    fn LocalFree(ptr: *mut u8) -> usize;
}
pub fn crypt(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    crypt_scope(data, encrypt, root().join("installed").exists())
}
pub fn crypt_scope(data: &[u8], encrypt: bool, machine: bool) -> Result<Vec<u8>> {
    let src = Blob {
        len: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut dest = Blob {
        len: 0,
        data: std::ptr::null_mut(),
    };
    let flags = if encrypt && machine { 5 } else { 1 };
    // DPAPI allocates the result, which must be copied before LocalFree.
    unsafe {
        let f = if encrypt {
            CryptProtectData
        } else {
            CryptUnprotectData
        };
        if f(&src, 0, 0, 0, 0, flags, &mut dest) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let bytes = std::slice::from_raw_parts(dest.data, dest.len as usize).to_vec();
        LocalFree(dest.data);
        Ok(bytes)
    }
}
pub fn detect() -> Result<V> {
    let mut out = vec![];
    for name in ["go", "php", "bun", "composer", "git", "node"] {
        let paths = output(
            cmd("where.exe")
                .current_dir(std::env::var("SystemRoot")?)
                .arg(name),
        )
        .unwrap_or_default();
        let mut all = paths.lines().map(PathBuf::from).collect::<Vec<_>>();
        if name == "php" {
            if let Ok(d) = fs::read_dir(r"C:\laragon\bin\php") {
                all.extend(d.flatten().map(|x| x.path().join("php.exe")))
            }
        }
        if name == "go" {
            if let Some(home) = std::env::var_os("USERPROFILE") {
                if let Ok(entries) = fs::read_dir(PathBuf::from(home).join("go/pkg/mod/golang.org"))
                {
                    all.extend(
                        entries
                            .flatten()
                            .filter(|e| e.file_name().to_string_lossy().starts_with("toolchain@"))
                            .map(|e| e.path().join("bin").join("go.exe")),
                    );
                }
            }
        }
        if matches!(name, "node" | "bun" | "composer") {
            if let Ok(entries) =
                fs::read_dir(Path::new(r"C:\laragon\bin").join(if name == "node" {
                    "nodejs"
                } else {
                    name
                }))
            {
                all.extend(
                    entries
                        .flatten()
                        .map(|e| e.path().join(format!("{name}.exe"))),
                )
            }
        }
        all.sort();
        all.dedup();
        for p in all {
            if !p.is_file()
                || !matches!(
                    p.extension().and_then(|v| v.to_str()),
                    Some("exe" | "bat" | "cmd")
                )
            {
                continue;
            }
            let version = output(
                cmd(&p.to_string_lossy())
                    .current_dir(std::env::var("SystemRoot")?)
                    .env("GOTOOLCHAIN", "local")
                    .arg(if name == "go" { "version" } else { "--version" }),
            )
            .unwrap_or_default();
            let ver = version
                .trim()
                .trim_start_matches('v')
                .split_whitespace()
                .map(|x| x.trim_start_matches("go"))
                .find(|x| x.starts_with(|c: char| c.is_ascii_digit()))
                .unwrap_or("");
            if ver.is_empty() {
                continue;
            }
            out.push(json!({"kind":"runtime","name":name,"version":ver,"path":p}));
        }
    }
    Ok(json!(out))
}
pub fn download(a: &V) -> Result<V> {
    let name = s(a, "name");
    let ver = s(a, "version");
    let digest = s(a, "sha256").to_lowercase();
    ensure!(
        ver.split('.').count() == 3
            && ver.split('.').all(|x| x.parse::<u16>().is_ok())
            && digest.len() == 64,
        "Masukkan versi lengkap dan SHA-256 resmi"
    );
    let (url, exe) = match name {
        "go" => (
            format!("https://go.dev/dl/go{ver}.windows-amd64.zip"),
            "go.exe",
        ),
        "bun" => (
            format!(
                "https://github.com/oven-sh/bun/releases/download/bun-v{ver}/bun-windows-x64.zip"
            ),
            "bun.exe",
        ),
        "php" => {
            let vc = if ver.starts_with("8.4.") || ver.starts_with("8.5.") {
                "vs17"
            } else {
                "vs16"
            };
            (
                format!(
                    "https://windows.php.net/downloads/releases/php-{ver}-nts-Win32-{vc}-x64.zip"
                ),
                "php.exe",
            )
        }
        _ => bail!("Unduhan tersedia untuk Go, Bun, dan PHP"),
    };
    let dir = root()
        .join("runtimes")
        .join(format!("{name}-{ver}-{}", uid()));
    fs::create_dir_all(&dir)?;
    let file = dir.join("package.zip");
    output(
        cmd("curl.exe")
            .args(["-fsSL", "--proto", "=https", "--max-time", "600", "-o"])
            .arg(&file)
            .arg(url),
    )?;
    ensure!(
        hash(fs::read(&file)?) == digest,
        "SHA-256 tidak cocok, instalasi dibatalkan"
    );
    zip::ZipArchive::new(fs::File::open(&file)?)?.extract(&dir)?;
    fs::remove_file(file)?;
    let p = walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .find(|f| f.file_name() == exe)
        .context("Executable tidak ditemukan")?;
    request(
        json!({"op":"save","item":{"name":name,"version":ver,"kind":"runtime","path":p.path(),"managed":true}}),
    )
}
