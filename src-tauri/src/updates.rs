use super::*;
use std::process::Stdio;
const BASE: &str = "https://github.com/achrizal15/deploy-runner/releases";
fn get_file(url: &str, dest: &Path, max: &str) -> Result<()> {
    output(
        cmd("curl.exe")
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-filesize",
                max,
                "--connect-timeout",
                "10",
                "--max-time",
                "180",
                "-o",
            ])
            .arg(dest)
            .arg(url),
    )?;
    Ok(())
}
fn verify(dir: &Path) -> Result<V> {
    output(maintenance::ps(r#"$ErrorActionPreference='Stop'
 $rsa=New-Object System.Security.Cryptography.RSACryptoServiceProvider(2048,(New-Object System.Security.Cryptography.CspParameters(24)))
 $rsa.PersistKeyInCsp=$false
 $rsa.FromXmlString($env:DR_PUB)
 $sig=[Convert]::FromBase64String([IO.File]::ReadAllText("$env:DR_DIR\latest.json.sig"))
 if (!$rsa.VerifyData([IO.File]::ReadAllBytes("$env:DR_DIR\latest.json"),'SHA256',$sig)){throw 'Invalid update signature'}"#).env("DR_PUB",include_str!("../release-public.xml")).env("DR_DIR",dir))?;
    let m: V = serde_json::from_slice(&fs::read(dir.join("latest.json"))?)?;
    let sha = s(&m, "sha256");
    ensure!(
        sha.len() == 64 && sha.bytes().all(|x| x.is_ascii_hexdigit()),
        "Invalid SHA-256"
    );
    Ok(m)
}
fn fetch(dir: &Path) -> Result<V> {
    for file in ["latest.json", "latest.json.sig"] {
        get_file(
            &format!("{BASE}/latest/download/{file}"),
            &dir.join(file),
            "65536",
        )?
    }
    let m = verify(dir)?;
    let ver = semver::Version::parse(s(&m, "version"))?;
    ensure!(
        ver.pre.is_empty() && ver.build.is_empty(),
        "Stable releases only"
    );
    if ver <= semver::Version::parse(env!("CARGO_PKG_VERSION"))? {
        return Ok(V::Null);
    }
    Ok(m)
}
fn staging() -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("DeployRunner-{}", uid()));
    fs::create_dir(&dir)?;
    Ok(dir)
}
pub fn check() -> Result<V> {
    let dir = staging()?;
    let result = fetch(&dir);
    let _ = fs::remove_dir_all(dir);
    result
}
pub fn install(c: &Connection) -> Result<V> {
    let dir = staging()?;
    let m = fetch(&dir)?;
    ensure!(!m.is_null(), "Already up to date");
    let file = dir.join("deploy-runner.exe");
    let sha = s(&m, "sha256");
    get_file(
        &format!("{BASE}/download/v{}/deploy-runner.exe", s(&m, "version")),
        &file,
        "180000000",
    )?;
    ensure!(hash(fs::read(&file)?) == sha, "Download digest mismatch");
    maintenance::idle(c, || {
        maintenance::integrity(c)?;
        let backup = root().join(format!("before-update-{}.db", uid()));
        c.execute(
            "vacuum into ?",
            [backup.to_str().context("Invalid data directory")?],
        )?;
        maintenance::ps(include_str!("../../scripts/apply-update.ps1"))
            .env("DR_HASH", sha)
            .env("DR_NEW", &file)
            .env("DR_EXE", std::env::current_exe()?)
            .env("DR_PID", std::process::id().to_string())
            .env_remove("DR_TEST")
            .env(
                "DR_SERVICE",
                if root().join("installed").exists() {
                    "yes"
                } else {
                    "no"
                },
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_release() -> Result<()> {
        if let Some(dir) = std::env::var_os("RUNNER_SIGNED_RELEASE") {
            let dir = PathBuf::from(dir);
            let m = verify(&dir)?;
            assert_eq!(m["sha256"], hash(fs::read(dir.join("deploy-runner.exe"))?));
        }
        Ok(())
    }
    #[test]
    fn reject_unsigned_metadata() -> Result<()> {
        let p = staging()?;
        fs::write(p.join("latest.json"), "{}")?;
        fs::write(p.join("latest.json.sig"), "AAAA")?;
        assert!(verify(&p).is_err());
        fs::remove_dir_all(p)?;
        Ok(())
    }
}
