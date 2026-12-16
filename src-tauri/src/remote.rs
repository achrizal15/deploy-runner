use super::*;
use std::{collections::BTreeMap as Map, process::Stdio};
pub fn path(x: &str) -> Result<()> {
    ensure!(
        x.starts_with('/')
            && x.len() > 2
            && !x.contains("//")
            && !x.split('/').any(|p| matches!(p, "." | ".."))
            && x.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/_-.@".contains(&c)),
        "Gunakan path absolut POSIX tanpa spasi atau '..'"
    );
    Ok(())
}
fn rel(x: &str) -> Result<()> {
    ensure!(
        !x.starts_with('/') && !x.is_empty() && x != "." && x != "..",
        "Path relatif tidak valid"
    );
    path(&format!("/x/{x}"))
}
pub fn session(c: &Connection, h: &mut V) -> Result<()> {
    h.as_object_mut().unwrap().remove("disabled");
    let previous = one(c, s(h, "id")).ok();
    let obj = h.as_object_mut().unwrap();
    let password = obj.remove("sessionPassword").unwrap_or_default();
    let forget = obj.remove("forget").unwrap_or_default() == true;
    obj.remove("savedPassword");
    obj.remove("encrypted");
    if let Some(value) = password.as_str().filter(|v| !v.is_empty()) {
        ensure!(s(h, "key").is_empty(), "Choose either password or SSH key");
        ensure!(!value.contains(['\r', '\n', '\0']), "Invalid password");
        h["encrypted"] = json!(host::crypt(format!("runner-ssh:{value}").as_bytes(), true)?);
    } else if !forget && s(h, "key").is_empty() {
        if let Some(old) = previous.filter(|v| v["kind"] == "server" && v["encrypted"].is_array()) {
            ensure!(
                ["host", "port", "user", "known"]
                    .iter()
                    .all(|k| s(&old, k) == s(h, k)),
                "Re-enter the password or remove it before changing the destination"
            );
            h["encrypted"] = old["encrypted"].clone();
        }
    }
    Ok(())
}
pub fn askpass(blob: &str) -> Result<()> {
    use std::io::Write;
    ensure!(
        std::env::args()
            .nth(1)
            .is_some_and(|s| s.to_lowercase().contains("password:")),
        "Unexpected SSH prompt"
    );
    let data = host::crypt(&serde_json::from_str::<Vec<u8>>(blob)?, false)?;
    let value = data
        .strip_prefix(b"runner-ssh:")
        .context("Invalid SSH session")?;
    let mut out = std::io::stdout().lock();
    out.write_all(value)?;
    out.write_all(b"\n")?;
    Ok(())
}
pub(crate) fn ssh(h: &V) -> Result<Command> {
    #[cfg(test)]
    if h["localFixture"] == true {
        let mut sh = cmd(r"C:\Program Files\Git\usr\bin\bash.exe");
        sh.env("PATH", "/usr/bin:/bin")
            .args(["--noprofile", "--norc", "-c"]);
        return Ok(sh);
    }
    ensure!(
        h["disabled"] != true,
        "Set up credentials for this service account"
    );
    let mut co = cmd("ssh.exe");
    if h["encrypted"].is_array() {
        let blob = h["encrypted"].to_string();
        co.env("SSH_ASKPASS", std::env::current_exe()?)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DEPLOY_RUNNER_ASKPASS", blob)
            .args([
                "-o",
                "BatchMode=no",
                "-o",
                "PreferredAuthentications=password",
                "-o",
                "NumberOfPasswordPrompts=1",
            ]);
    } else {
        co.args(["-o", "BatchMode=yes"]);
    }
    co.args([
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "UpdateHostKeys=no",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=3",
    ]);
    for k in ["user", "host"] {
        let x = s(h, k);
        ensure!(
            !x.is_empty()
                && !x.starts_with('-')
                && x.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "Server atau pengguna tidak valid"
        )
    }
    if !s(h, "key").is_empty() {
        co.arg("-i").arg(s(h, "key"));
    }
    if !s(h, "known").is_empty() {
        co.arg("-o")
            .arg(format!("UserKnownHostsFile={}", s(h, "known")));
    }
    if !s(h, "port").is_empty() {
        co.arg("-p").arg(s(h, "port").parse::<u16>()?.to_string());
    }
    co.arg(format!("{}@{}", s(h, "user"), s(h, "host")));
    Ok(co)
}
pub fn test(h: &V) -> Result<()> {
    output(ssh(h)?.arg("true"))?;
    Ok(())
}
pub struct Deploy<'a> {
    h: &'a V,
    id: i64,
    d: &'a Deployment,
    base: String,
    to: String,
    bak: String,
    ready: bool,
    manifest: Vec<(String, String)>,
}
impl<'a> Deploy<'a> {
    pub fn new(e: &'a V, id: i64, d: &'a Deployment) -> Result<Self> {
        let base = s(e, "path").trim_end_matches('/').to_string();
        if !e.is_null() {
            path(&base)?
        }
        ensure!(
            d.strategy != "atomic" || !e.is_null(),
            "Atomic memerlukan environment"
        );
        let to = if d.strategy == "atomic" {
            format!("{base}/releases/{id}")
        } else {
            base.clone()
        };
        Ok(Self {
            h: &e["host"],
            id,
            d,
            bak: format!("{base}.deploy-backups/{id}"),
            base,
            to,
            ready: false,
            manifest: vec![],
        })
    }
    fn sh(&self, script: &str) -> Result<String> {
        output(ssh(self.h)?.arg(format!("set -eu; {script}")))
    }
    fn start(&mut self) -> Result<()> {
        if self.ready {
            return Ok(());
        }
        let (to, bak) = (&self.to, &self.bak);
        if self.d.strategy == "atomic" {
            self.sh(&format!(
                "mkdir -p {}/releases {}/shared; mkdir {to}",
                self.base, self.base
            ))?;
            for item in &self.d.shared {
                let x = item.trim_end_matches('/');
                rel(x)?;
                self.sh(&format!("test -e {0}/shared/{x}; mkdir -p $(dirname {to}/{x}); ln -s {0}/shared/{x} {to}/{x}",self.base))?;
            }
        } else {
            self.sh(&format!("mkdir -p {to}"))?;
            if self.d.backup.mode != "disabled" {
                self.sh(&format!("umask 077; mkdir -p {bak}/files; touch {bak}/new"))?;
                if self.d.backup.mode == "full" {
                    self.sh(&format!("cp -a {to}/. {bak}/files/"))?;
                }
            }
        }
        self.ready = true;
        Ok(())
    }
    pub fn command(&mut self, script: &str, env: &Map<String, String>) -> Result<Command> {
        self.start()?;
        let mut prefix = format!("cd {} || exit 1; ", self.to);
        for (k, v) in env {
            ensure!(
                !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "Nama env tidak valid"
            );
            prefix.push_str(&format!("export {k}='{}'; ", v.replace('\'', "'\\''")))
        }
        let mut co = ssh(self.h)?;
        co.arg(prefix + script);
        Ok(co)
    }
    pub fn sync(&mut self, work: &Path, o: &Options, c: &Connection) -> Result<()> {
        let src = work
            .join(if o.source.is_empty() { "." } else { &o.source })
            .canonicalize()?;
        ensure!(
            src.starts_with(work.canonicalize()?),
            "Source keluar dari workspace"
        );
        let dest = o.destination.trim_end_matches('/');
        ensure!(
            dest.is_empty() || dest == self.base,
            "Destination harus sesuai dengan environment.path"
        );
        self.start()?;
        let to = &self.to;
        let bak = &self.bak;
        let mut excludes = o.exclude.clone();
        excludes.extend(
            self.d
                .shared
                .iter()
                .map(|p| format!("{}/**", p.trim_end_matches('/'))),
        );
        excludes.extend(
            self.d
                .shared
                .iter()
                .map(|p| p.trim_end_matches('/').to_string()),
        );
        let m = runner::masks(&excludes)?;
        let mut local = Map::new();
        let mut files = Map::new();
        for f in walkdir::WalkDir::new(&src) {
            let f = f?;
            if !f.file_type().is_file() {
                continue;
            }
            let name = if src.is_file() {
                f.file_name().to_string_lossy().to_string()
            } else {
                f.path()
                    .strip_prefix(&src)?
                    .to_string_lossy()
                    .replace('\\', "/")
            };
            if m.is_match(&name) {
                continue;
            }
            rel(&name)?;
            local.insert(name.clone(), hash(fs::read(f.path())?));
            files.insert(name, f.path().to_owned());
        }
        ensure!(!local.is_empty(), "Tidak ada file sumber, sync dibatalkan");
        let key = format!("manifest:{}:{}:{}", s(self.h, "id"), self.base, o.source);
        let previous: Map<String, String> = serde_json::from_str(&get(c, &key)).unwrap_or_default();
        let mut server = Map::new();
        let listing = self.sh(&format!(
            "cd {to}; find . -type f -exec sha256sum -- {{}} +"
        ))?;
        for l in listing.lines() {
            let (digest, x) = l
                .split_once("  ./")
                .or_else(|| l.split_once(" *./"))
                .context("Format sha256sum tidak didukung")?;
            ensure!(
                digest.len() == 64 && digest.bytes().all(|x| x.is_ascii_hexdigit()),
                "Checksum tidak valid"
            );
            if !m.is_match(x) {
                server.insert(x.to_string(), digest.to_string());
            }
        }
        let mut changes = vec![];
        let mut next = local.clone();
        for (name, old) in &server {
            if local.get(name) == Some(old) {
                continue;
            }
            let tracked = previous.get(name);
            if !local.contains_key(name)
                && !(o.mode == "mirror"
                    || (matches!(o.mode.as_str(), "" | "tracked") && tracked.is_some()))
            {
                continue;
            }
            rel(name)?;
            let conflict = tracked.is_some_and(|v| v != old);
            if conflict {
                match o.on_conflict.as_str() {
                    "skip" => {
                        log(c, self.id, "Warning", &format!("Skipped {name}"));
                        next.insert(name.clone(), tracked.unwrap().clone());
                        continue;
                    }
                    "backup" | "overwrite" => (),
                    _ => bail!("Konflik file {name}"),
                }
            }
            changes.push((name.clone(), true, conflict && o.on_conflict == "backup"));
        }
        for name in local.keys() {
            if !server.contains_key(name) {
                changes.push((name.clone(), false, false));
            }
        }
        // Never remove the active JS bundle before its replacement is ready.
        changes.sort_by_key(|(name, ..)| {
            if !files.contains_key(name) {
                2
            } else if name == "index.html" {
                1
            } else {
                0
            }
        });
        if changes.len() >= 8 {
            self.sync_batch(c, &changes, &files, &local, &server)?;
            self.manifest.push((key, serde_json::to_string(&next)?));
            return Ok(());
        }
        for (name, exists, force) in changes {
            ensure!(status(c, self.id) == "Running", "Cancelled");
            let dst = format!("{to}/{name}");
            self.sh(&format!(
                "test ! -L {dst}; test \"$(realpath -m {dst})\" = \"$(realpath {to})/{name}\""
            ))?;
            let backup = self.d.strategy != "atomic" && self.d.backup.mode != "disabled";
            if exists && (force || (backup && self.d.backup.mode != "full")) {
                self.sh(&format!(
                    "umask 077; mkdir -p $(dirname {bak}/files/{name}); if [ ! -e {bak}/files/{name} ]; then cp -a {dst} {bak}/files/{name}; fi"
                ))?;
            }
            if !exists && backup {
                self.sh(&format!("echo '{name}' >> {bak}/new"))?;
            }
            if let Some(f) = files.get(&name) {
                let tmp = format!("{dst}.upload-{}", uid());
                let digest = &local[&name];
                let mut co = ssh(self.h)?;
                co.arg(format!("set -eu; mkdir -p $(dirname {dst}); cat > {tmp}; echo '{digest}  {tmp}' | sha256sum -c -; if test -f {dst}; then chmod --reference={dst} {tmp}; fi; mv -fT {tmp} {dst}")).stdin(Stdio::from(fs::File::open(f)?));
                output(&mut co)?;
                log(c, self.id, "Upload", &name);
            } else {
                self.sh(&format!("rm -- {dst}"))?;
                log(c, self.id, "Delete", &name);
            }
        }
        self.manifest.push((key, serde_json::to_string(&next)?));
        Ok(())
    }
    fn sync_batch(
        &self,
        c: &Connection,
        changes: &[(String, bool, bool)],
        files: &Map<String, PathBuf>,
        local: &Map<String, String>,
        server: &Map<String, String>,
    ) -> Result<()> {
        let backup = self.d.strategy != "atomic" && self.d.backup.mode != "disabled";
        let temp = tempfile::tempdir()?;
        let payload = temp.path().join("payload");
        fs::create_dir(&payload)?;
        let mut plan = String::new();
        let mut checks = String::new();
        let mut uploads = 0;
        for (i, (name, exists, force)) in changes.iter().enumerate() {
            rel(name)?;
            let action = if let Some(file) = files.get(name) {
                // Numeric archive members isolate user-controlled paths from tar.
                fs::copy(file, payload.join(i.to_string()))?;
                checks.push_str(&format!("{}  {i}\n", local[name]));
                uploads += 1;
                "put"
            } else {
                "delete"
            };
            let save = if !exists && backup {
                "new"
            } else if *exists && (*force || (backup && self.d.backup.mode != "full")) {
                "copy"
            } else {
                "skip"
            };
            let before = server.get(name).map(String::as_str).unwrap_or("-");
            plan.push_str(&format!("{action} {save} {i} {before} {name}\n"));
        }
        fs::write(payload.join("plan"), plan)?;
        fs::write(payload.join("checks"), checks)?;
        let archive = temp.path().join("changes.tar.gz");
        output(
            cmd("tar.exe")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(&payload)
                .arg("."),
        )?;
        let digest = release::digest(&archive)?;
        ensure!(status(c, self.id) == "Running", "Cancelled");
        let count = changes.len();
        log(
            c,
            self.id,
            "Sync",
            &format!(
                "One archive: {uploads} uploads, {} deletions, {} bytes",
                count - uploads,
                archive.metadata()?.len()
            ),
        );
        let script = format!(
            "set -eu\nto='{}'\nbak='{}'\ndigest='{digest}'\n{}",
            self.to,
            self.bak,
            include_str!("sync-batch.sh").replace("\r\n", "\n")
        );
        output(
            ssh(self.h)?
                .arg(script)
                .stdin(Stdio::from(fs::File::open(archive)?)),
        )?;
        ensure!(status(c, self.id) == "Running", "Cancelled");
        for (name, ..) in changes {
            log(
                c,
                self.id,
                if files.contains_key(name) {
                    "Upload"
                } else {
                    "Delete"
                },
                name,
            );
        }
        Ok(())
    }
    pub fn activate(&self) -> Result<()> {
        if self.d.strategy == "atomic" {
            ensure!(self.ready, "Release kosong");
            let base = &self.base;
            let prev = self.sh(&format!("readlink {base}/current || true"))?;
            if !prev.is_empty() {
                path(&prev)?;
                ensure!(
                    prev.starts_with(&format!("{base}/releases/")),
                    "Symlink current di luar releases"
                );
                put(&db()?, &format!("previous:{}", self.id), &prev)?;
            }
            self.switch(&self.to)?;
        }
        Ok(())
    }
    fn switch(&self, dst: &str) -> Result<()> {
        let b = &self.base;
        let tmp = format!("{b}/.next-{}", uid());
        self.sh(&format!(
            "test -d {dst}; ln -s {dst} {tmp}; mv -Tf {tmp} {b}/current"
        ))?;
        Ok(())
    }
    pub fn commit(&self, c: &Connection) -> Result<()> {
        for (k, v) in &self.manifest {
            put(c, k, v)?;
        }
        Ok(())
    }
    pub fn recoverable(&self) -> bool {
        self.ready
            && if self.d.strategy == "atomic" {
                db().is_ok_and(|c| !get(&c, &format!("previous:{}", self.id)).is_empty())
            } else {
                self.d.backup.mode != "disabled"
            }
    }
    pub fn restore(&self) -> Result<()> {
        if self.d.strategy == "atomic" {
            let prev = get(&db()?, &format!("previous:{}", self.id));
            path(&prev)?;
            ensure!(
                self.sh(&format!("readlink {}/current", self.base))? == self.to,
                "Release aktif berubah"
            );
            self.switch(&prev)?;
        } else {
            let (b, t) = (&self.bak, &self.to);
            let added = self.sh(&format!("cat {b}/new"))?;
            // Reinstall the previous assets before removing files introduced by the failed run.
            // Only pass validated filenames on stdin, never execute the server's list as a script.
            for file in added.lines() {
                rel(file)?;
            }
            let temp = tempfile::tempdir()?;
            let list = temp.path().join("added");
            fs::write(
                &list,
                if added.is_empty() {
                    String::new()
                } else {
                    format!("{added}\n")
                },
            )?;
            let script = format!(
                r#"set -eu
root=$(realpath {t})
cp -a {b}/files/. {t}/
while IFS= read -r file; do
    test "$(realpath -m "{t}/$file")" = "$root/$file"
    rm -f -- "{t}/$file"
done"#
            );
            output(
                ssh(self.h)?
                    .arg(script)
                    .stdin(Stdio::from(fs::File::open(list)?)),
            )?;
        }
        Ok(())
    }
}
