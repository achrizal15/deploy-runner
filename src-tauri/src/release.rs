//! Script-owned releases. The runner never switches current or runs migrations.
use super::*;

pub struct Archive {
    pub file: PathBuf,
    pub digest: String,
}
pub(crate) fn digest(file: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}
pub fn relative(x: &str) -> Result<()> {
    ensure!(
        !x.is_empty()
            && x.split('/').all(|s| !matches!(s, "" | "." | "..")
                && !s.starts_with('-')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.@".contains(&c))),
        "Path paket tidak valid: {x}"
    );
    Ok(())
}
pub fn package(work: &Path, source: &str, script: &str) -> Result<Archive> {
    relative(source)?;
    relative(script)?;
    let input = work.join(source);
    ensure!(
        input.is_dir() && input.canonicalize()?.starts_with(work.canonicalize()?),
        "Folder paket tidak valid"
    );
    let mut count = 0;
    for e in walkdir::WalkDir::new(&input).follow_root_links(false) {
        let e = e?;
        ensure!(
            e.file_type().is_dir() || e.file_type().is_file(),
            "Symlink tidak boleh masuk paket"
        );
        if e.depth() == 0 {
            continue;
        }
        let rel = e
            .path()
            .strip_prefix(&input)?
            .to_string_lossy()
            .replace('\\', "/");
        relative(&rel)?;
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        ensure!(
            !name.starts_with(".env")
                && name != ".git"
                && !name.ends_with(".pem")
                && !name.ends_with(".key"),
            "File sensitif di folder paket: {rel}"
        );
        if e.file_type().is_file() {
            if name.ends_with(".sh") || name.ends_with(".sql") {
                ensure!(!fs::read(e.path())?.contains(&b'\r'), "Gunakan LF: {rel}")
            }
            count += 1;
        }
    }
    ensure!(
        count > 0 && input.join(script).is_file(),
        "Skrip aktivasi tidak ditemukan"
    );
    let file = work
        .parent()
        .context("Direktori run tidak ditemukan")?
        .join("release.tar.xz");
    ensure!(!file.exists(), "Paket sudah ada");
    output(
        cmd("tar.exe")
            .arg("-cJf")
            .arg(&file)
            .arg("-C")
            .arg(&input)
            .arg("."),
    )?;
    let entries = output(cmd("tar.exe").arg("-tf").arg(&file))?;
    ensure!(
        entries
            .lines()
            .any(|x| x.trim_start_matches("./") == script),
        "Arsip tidak memuat skrip aktivasi"
    );
    Ok(Archive {
        digest: digest(&file)?,
        file,
    })
}
pub fn publish_command(base: &str, script: &str, sha: &str, stamp: &str) -> Result<String> {
    remote::path(base)?;
    relative(script)?;
    ensure!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "SHA-256 tidak valid"
    );
    ensure!(
        stamp.len() == 14 && stamp.bytes().all(|b| b.is_ascii_digit()),
        "Nama release tidak valid"
    );
    // Stage hidden from deploy.sh's retention/rollback glob. Never reuse an existing release.
    Ok(format!(
        r#"set -eu
base='{base}'
test -d "$base/releases"
test -d "$base/shared"
dest="$base/releases/{stamp}"
test ! -e "$dest"
stage=$(mktemp -d "$base/releases/.incoming.XXXXXXXX")
trap 'rm -f -- "$stage/archive.tar.xz"' EXIT
cat > "$stage/archive.tar.xz"
echo "{sha}  $stage/archive.tar.xz" | sha256sum -c -
mkdir "$stage/content"
tar -xJf "$stage/archive.tar.xz" --no-same-owner -C "$stage/content"
test -f "$stage/content/{script}"
chmod +x "$stage/content/{script}"
mv -Tn "$stage/content" "$dest"
test ! -e "$stage/content"
rm -f -- "$stage/archive.tar.xz"
trap - EXIT
rmdir "$stage"
"$dest/{script}" activate "$dest" </dev/null"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_archive() -> Result<()> {
        let dir = std::env::temp_dir().join(uid()).join("work");
        let deploy = dir.join("out/deploy");
        fs::create_dir_all(&deploy)?;
        let script = deploy.join("deploy.sh");
        fs::write(&script, "exit 0\r\n")?;
        assert!(package(&dir, "out", "deploy/deploy.sh").is_err());
        fs::write(&script, "exit 0\n")?;
        let pkg = package(&dir, "out", "deploy/deploy.sh")?;
        assert_eq!(pkg.digest, digest(&pkg.file)?);
        let sh = publish_command(
            "/var/www/demo",
            "deploy/deploy.sh",
            &pkg.digest,
            "20261213120000",
        )?;
        assert!(sh.find("sha256sum").unwrap() < sh.find("tar -xJf").unwrap());
        assert!(!sh.contains("current"));
        assert!(publish_command("/var/www/demo", "../run", &pkg.digest, "20261213120000").is_err());
        Ok(())
    }
}
