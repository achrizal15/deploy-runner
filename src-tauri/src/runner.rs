use super::*;
use std::{
    collections::BTreeMap as Map,
    io::{BufRead, BufReader},
    process::Stdio,
    sync::atomic::Ordering,
};
use walkdir::WalkDir;
pub mod preview;
mod storage;
#[cfg(test)]
mod tests;
pub fn queue(c: &Connection, w: &V, trigger: &str, old: Option<i64>) -> Result<i64> {
    queue_at(c, w, trigger, old, None)
}
fn queue_at(
    c: &Connection,
    w: &V,
    trigger: &str,
    old: Option<i64>,
    expected: Option<&str>,
) -> Result<i64> {
    ensure!(
        w["policy"] != "Pending Setup" && w["missing"] != true,
        "Aktifkan workflow di desktop terlebih dahulu"
    );
    let p = one(c, s(w, "project"))?;
    let v = json!({"workflow":w["id"],"name":w["name"],"project":p["name"],"pid":p["id"],"trigger":trigger,"old":old,"environment":w["environment"],"expected":expected});
    c.execute(
        "insert into runs(w,status,v,created) values(?,'Pending',?,?)",
        params![w["id"].as_str(), v.to_string(), now()],
    )?;
    Ok(c.last_insert_rowid())
}
fn set(c: &Connection, id: i64, r: &V) -> Result<()> {
    c.execute("update runs set v=? where id=?", params![r.to_string(), id])?;
    Ok(())
}
fn dir(id: i64) -> PathBuf {
    root().join("runs").join(id.to_string())
}
fn snap(id: i64) -> PathBuf {
    dir(id).join("snapshot")
}
fn fingerprint(src: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    for item in WalkDir::new(src)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.file_name() != ".git")
    {
        let entry = item?;
        if entry.file_type().is_file() {
            let name = entry.path().strip_prefix(src)?.to_string_lossy();
            digest.update((name.len() as u64).to_le_bytes());
            digest.update(name.as_bytes());
            let mut file = fs::File::open(entry.path())?;
            let mut content = Sha256::new();
            std::io::copy(&mut file, &mut content)?;
            digest.update(content.finalize());
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}
pub fn masks(ex: &[String]) -> Result<globset::GlobSet> {
    let mut b = globset::GlobSetBuilder::new();
    for pat in ex {
        b.add(globset::Glob::new(pat)?);
    }
    Ok(b.build()?)
}
fn copy(src: &Path, dst: &Path, local: bool) -> Result<()> {
    let from = src.canonicalize()?;
    fs::create_dir_all(dst)?;
    ensure!(
        !dst.canonicalize()?.starts_with(&from),
        "Folder asal berisi direktori runner"
    );
    let mut ex = vec!["**/.git".to_string()];
    if local {
        ex.extend(
            [
                "**/.env",
                "**/.env.*",
                "**/node_modules",
                "**/*.pem",
                "**/*.key",
            ]
            .map(String::from),
        );
        if let Ok(t) = fs::read_to_string(src.join(".deployignore")) {
            ex.extend(
                t.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(String::from),
            )
        }
    }
    let m = masks(&ex)?;
    for e in WalkDir::new(src)
        .into_iter()
        .filter_entry(|e| !m.is_match(e.path().strip_prefix(src).unwrap()))
    {
        let e = e?;
        if e.file_type().is_symlink() {
            continue;
        }
        let to = dst.join(e.path().strip_prefix(src)?);
        if e.file_type().is_dir() {
            fs::create_dir_all(to)?;
        } else if e.file_type().is_file() {
            fs::copy(e.path(), &to)
                .with_context(|| format!("Tidak bisa menyalin {}", e.path().display()))?;
        }
    }
    Ok(())
}
fn git(p: &V, args: &[&str]) -> Result<String> {
    let mut co = cmd("git");
    co.env("GIT_TERMINAL_PROMPT", "0").env(
        "GIT_SSH_COMMAND",
        "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes",
    );
    if !s(p, "gitKey").is_empty() {
        ensure!(
            !s(p, "gitKey").contains(['\'', '\n']),
            "Lokasi kunci tidak valid"
        );
        co.env(
            "GIT_SSH_COMMAND",
            format!(
                "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -i '{}'",
                s(p, "gitKey").replace('\\', "/")
            ),
        );
    }
    if !s(p, "gitKnown").is_empty() {
        let known = s(p, "gitKnown").replace('\\', "/");
        ensure!(!known.contains(['\'', '\n']), "Invalid known hosts path");
        let base = co
            .get_envs()
            .find(|(k, _)| *k == "GIT_SSH_COMMAND")
            .and_then(|(_, v)| v)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        co.env(
            "GIT_SSH_COMMAND",
            format!("{base} -o UserKnownHostsFile='{known}'"),
        );
    }
    output(co.args(args))
}
// Only trace runner-owned arguments. Never persist remote URLs or SSH options.
fn git_line(args: &[&str]) -> String {
    let mut line = String::from("git");
    for (i, &arg) in args.iter().enumerate() {
        line.push(' ');
        if i > 0 && args[i - 1] == "--" {
            line.push_str("<source>");
        } else if !arg.is_empty()
            && arg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_./:=\\".contains(&b))
        {
            line.push_str(arg);
        } else {
            line.push('\'');
            line.push_str(&arg.replace(char::is_control, " ").replace('\'', "''"));
            line.push('\'');
        }
    }
    line
}
fn traced_git(c: &Connection, id: i64, p: &V, args: &[&str]) -> Result<String> {
    log(c, id, "Git", &git_line(args));
    git(p, args)
}
fn branch(p: &V) -> &str {
    if s(p, "branch").is_empty() {
        "HEAD"
    } else {
        s(p, "branch")
    }
}
fn prepare(c: &Connection, id: i64, r: &mut V, p: &V, w: &V) -> Result<()> {
    let dest = snap(id);
    fs::create_dir_all(dir(id))?;
    if let Some(n) = r["old"].as_i64() {
        let prev = run(c, n)?;
        ensure!(prev["workflow"] == r["workflow"], "Workflow berbeda");
        ensure!(
            prev["tree"] == fingerprint(&snap(n))?,
            "Snapshot sumber berubah"
        );
        copy(&snap(n), &dest, false)?;
        for key in ["commit", "branch", "subject"] {
            r[key] = prev[key].clone();
        }
        set(c, id, r)?;
        log(c, id, "Snapshot", &format!("Reused snapshot from run #{n}"));
        r["localYaml"] = prev["localYaml"].clone();
    } else if p["source"] == "Local Folder" {
        copy(Path::new(s(p, "path")), &dest, true)?;
    } else {
        let src = if p["source"] == "Git Remote" {
            s(p, "remote")
        } else {
            s(p, "path")
        };
        ensure!(
            !src.starts_with('-') && !src.contains("::"),
            "Sumber Git tidak valid"
        );
        let d = dest.to_str().context("Lokasi Git")?;
        r["branch"] = json!(branch(p));
        set(c, id, r)?;
        traced_git(
            c,
            id,
            p,
            &["clone", "--no-local", "--no-checkout", "--", src, d],
        )?;
        let b = branch(p);
        ensure!(!b.starts_with('-'), "Branch tidak valid");
        let rev = if b == "HEAD" {
            "HEAD".to_string()
        } else {
            format!("refs/remotes/origin/{b}")
        };
        let checkout = r["expected"].as_str().unwrap_or(&rev);
        traced_git(
            c,
            id,
            p,
            &[
                "-C",
                d,
                "-c",
                "core.autocrlf=false",
                "checkout",
                "--detach",
                checkout,
            ],
        )?;
        r["commit"] = json!(traced_git(c, id, p, &["-C", d, "rev-parse", "HEAD"])?);
        set(c, id, r)?;
        log(c, id, "Git", s(r, "commit"));
        if let Ok(subject) = traced_git(c, id, p, &["-C", d, "log", "-1", "--format=%s", "HEAD"]) {
            r["subject"] = json!(subject
                .replace(char::is_control, " ")
                .chars()
                .take(256)
                .collect::<String>());
            set(c, id, r)?;
        }
        let folder = dest.join(".deploy/workflows");
        let file = folder.join(s(w, "file"));
        if p["source"] == "Git Remote" && p["localYaml"] == true && !file.try_exists()? {
            // A fallback outside the Git commit always requires approval.
            // Both check and execute enforce this on the recorded snapshot.
            release::relative(s(w, "file"))?;
            for path in [dest.join(".deploy"), folder.clone()] {
                if !path.try_exists()? {
                    fs::create_dir(&path)?;
                }
                ensure!(
                    fs::symlink_metadata(&path)?.is_dir()
                        && path.canonicalize()?.starts_with(dest.canonicalize()?),
                    "Folder YAML tidak valid"
                );
            }
            use std::io::Write;
            fs::File::create_new(file)?.write_all(s(w, "raw").as_bytes())?;
            r["localYaml"] = json!(true);
            log(
                c,
                id,
                "Workspace",
                "Using scanned local YAML (missing from Git branch)",
            );
        }
    }
    let raw = fs::read_to_string(dest.join(".deploy/workflows").join(s(w, "file")))
        .context("YAML tidak ada di snapshot")?;
    let spec = parse(&raw)?;
    if r["trigger"] == "Build only" {
        ensure!(
            spec.deployment.strategy == "scripted",
            "Build only memerlukan workflow scripted"
        );
    }
    ensure!(r["trigger"]!="Git Remote" || spec.on.git.as_ref().is_some_and(|g|g.branches.is_empty()||g.branches.iter().any(|b|b==branch(p))),"Pemicu Git sudah berubah, lakukan Rescan");
    ensure!(
        r["trigger"] != "Schedule" || !spec.on.schedule.is_empty(),
        "Jadwal dinonaktifkan"
    );
    ensure!(
        r["trigger"] != "Manual" || spec.on.manual != Some(false),
        "Trigger manual dinonaktifkan"
    );
    r["tree"] = json!(fingerprint(&dest)?);
    r["hash"] = json!(hash(&raw));
    r["name"] = json!(spec.name);
    r["environment"] = json!(spec.environment);
    r["group"] = json!(if spec.concurrency.group.is_empty() {
        s(w, "id").to_string()
    } else {
        format!("{}:{}", s(p, "id"), spec.concurrency.group)
    });
    r["strategy"] = json!(spec.concurrency.strategy);
    if r["trigger"] == "Build only" {
        r["group"] = json!(format!("preview:{id}"));
        r["strategy"] = json!("fifo");
    }
    r["limit"] = json!(spec.concurrency.max_parallel.unwrap_or(2));
    set(c, id, r)?;
    Ok(())
}
pub fn yaml(id: i64, w: &V) -> Result<String> {
    Ok(fs::read_to_string(
        snap(id).join(".deploy/workflows").join(s(w, "file")),
    )?)
}
fn version_ok(got: &str, want: &str) -> bool {
    if want.contains("||") {
        return want.split("||").any(|x| version_ok(got, x.trim()));
    }
    if want.contains(' ') && !want.contains(',') {
        return want.split_whitespace().all(|x| version_ok(got, x));
    }
    if matches!(want, "*" | "x") {
        return true;
    }
    let want = want
        .trim_start_matches('v')
        .trim_end_matches(".*")
        .trim_end_matches(".x");
    if want.starts_with(['^', '~', '>', '<', '=']) {
        return semver::VersionReq::parse(want)
            .is_ok_and(|req| semver::Version::parse(got).is_ok_and(|v| req.matches(&v)));
    }
    want.is_empty() || got == want || got.starts_with(&format!("{want}."))
}
fn runtimes(
    c: &Connection,
    w: &Workflow,
    p: &V,
    src: &Path,
) -> Result<(Vec<PathBuf>, Vec<String>)> {
    let mut all = list(c, "runtime")?;
    let mut versions = requirements(w, p, src)?;
    for item in &all {
        if item["default"] == true && Path::new(s(item, "path")).is_file() {
            versions.entry(s(item, "name").into()).or_default();
        }
    }
    let mut result = pick(&versions, &all);
    if !result.1.is_empty() {
        all.extend(host::detect()?.as_array().unwrap().iter().cloned());
        result = pick(&versions, &all);
    }
    Ok((
        result
            .0
            .iter()
            .filter_map(|v| Path::new(s(v, "path")).parent().map(Path::to_path_buf))
            .collect(),
        result.1,
    ))
}
pub(crate) fn pick(versions: &Map<String, String>, all: &[V]) -> (Vec<V>, Vec<String>) {
    let mut paths = vec![];
    let mut missing = vec![];
    for (name, ver) in versions {
        if let Some(v) = all
            .iter()
            .filter(|v| {
                v["name"] == name.as_str()
                    && version_ok(s(v, "version"), &ver)
                    && Path::new(s(v, "path")).is_file()
            })
            .max_by_key(|v| {
                (
                    v["default"] == true,
                    semver::Version::parse(s(v, "version")).ok(),
                )
            })
        {
            paths.push(v.clone());
        } else {
            missing.push(format!("{name} {ver}"))
        }
    }
    (paths, missing)
}
pub(crate) fn requirements(w: &Workflow, p: &V, src: &Path) -> Result<Map<String, String>> {
    let mut versions = w.runtime.clone();
    versions.retain(|_, v| !v.is_empty());
    for x in s(p, "versions").split(',').filter(|x| !x.trim().is_empty()) {
        let (k, v) = x
            .trim()
            .split_once('=')
            .context("Gunakan go=1.24,bun=1.2")?;
        versions.entry(k.into()).or_insert(v.into());
    }
    if let Ok(raw) = fs::read_to_string(src.join("go.mod")) {
        if let Some(tool) = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("toolchain go"))
        {
            if let Some(ver) = tool.split_whitespace().next() {
                versions.entry("go".into()).or_insert(ver.to_owned());
            }
        }
        if let Some(v) = raw.lines().find_map(|l| l.strip_prefix("go ")) {
            versions.entry("go".into()).or_insert(format!(
                ">={}",
                v.split_whitespace().next().context("go.mod tidak valid")?
            ));
        }
    }
    for (file, k) in [
        ("composer.json", "php"),
        ("package.json", "bun"),
        ("package.json", "node"),
    ] {
        if let Ok(raw) = fs::read_to_string(src.join(file)) {
            let v: V = serde_json::from_str(&raw)?;
            let constraint = if k == "php" {
                s(&v["require"], k)
            } else {
                s(&v["engines"], k)
            };
            let ver = if k == "bun" && s(&v, "packageManager").starts_with("bun@") {
                &s(&v, "packageManager")[4..]
            } else {
                constraint
            };
            if !ver.is_empty() {
                versions.entry(k.into()).or_insert(ver.to_owned());
            }
        }
    }
    for name in w.runtime.keys() {
        versions.entry(name.clone()).or_default();
    }
    Ok(versions)
}
pub fn resolve(c: &Connection, a: &V) -> Result<V> {
    let detected = host::detect()?;
    let mut all = list(c, "runtime")?;
    all.extend(detected.as_array().unwrap().iter().cloned());
    let spec = if s(a, "raw").is_empty() {
        Workflow::default()
    } else {
        parse(s(a, "raw"))?
    };
    let mut req = requirements(&spec, a, Path::new(s(a, "path")))?;
    for k in a["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
    {
        req.entry(k.to_owned()).or_default();
    }
    let (selected, missing) = pick(&req, &all);
    Ok(json!({"selected":selected,"missing":missing,"all":all,"requirements":req}))
}
fn target(c: &Connection, r: &V) -> Result<V> {
    if s(r, "environment").is_empty() {
        return Ok(V::Null);
    }
    let mut e = list(c, "env")?
        .into_iter()
        .find(|e| e["name"] == r["environment"] && e["project"] == r["pid"])
        .context("Environment belum terdaftar")?;
    e["host"] = one(c, s(&e, "server"))?;
    Ok(e)
}
fn values(c: &Connection, r: &V, e: &V, raw: &str) -> Result<Map<String, String>> {
    let mut vals = Map::new();
    vals.insert("environment.path".into(), s(e, "path").into());
    let data = list(c, "")?;
    for scope in ["global", "project", "environment"] {
        for v in &data {
            if !matches!(s(v, "kind"), "secret" | "variable") || v["scope"] != scope {
                continue;
            }
            if scope == "global"
                && v["all"] != true
                && !v["allowed"]
                    .as_array()
                    .is_some_and(|a| a.contains(&r["pid"]))
            {
                continue;
            }
            if scope != "global" && v["project"] != r["pid"] {
                continue;
            }
            if scope == "environment" && (e.is_null() || v["environment"] != e["name"]) {
                continue;
            }
            let secret = v["kind"] == "secret";
            let key = format!(
                "{}.{}",
                if secret { "secrets" } else { "vars" },
                s(v, "name")
            );
            if !raw.contains(&key) {
                continue;
            }
            let value = if secret {
                String::from_utf8(host::crypt(
                    &serde_json::from_value::<Vec<u8>>(v["encrypted"].clone())?,
                    false,
                )?)?
            } else {
                s(v, "value").to_string()
            };
            vals.insert(key, value);
        }
    }
    for part in raw.split("$\u{7b}\u{7b}").skip(1) {
        let key = part
            .split_once("}}")
            .context("Referensi belum ditutup")?
            .0
            .trim();
        ensure!(
            vals.contains_key(key),
            "Referensi tidak tersedia atau akses ditolak: {key}"
        );
    }
    Ok(vals)
}
fn expand(x: &str, v: &Map<String, String>) -> String {
    let mut parts = x.split("$\u{7b}\u{7b}");
    let mut out = parts.next().unwrap().to_string();
    for part in parts {
        if let Some((key, tail)) = part.split_once("}}") {
            out.push_str(v.get(key.trim()).map(String::as_str).unwrap_or(""));
            out.push_str(tail)
        }
    }
    out
}
fn mask(line: &str, vals: &Map<String, String>) -> String {
    let mut out = line.to_string();
    let mut keys = vals
        .iter()
        .filter(|(k, v)| k.starts_with("secrets.") && !v.is_empty())
        .map(|(_, v)| v)
        .collect::<Vec<_>>();
    keys.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for v in keys {
        for piece in v.lines().filter(|s| !s.is_empty()) {
            out = out.replace(piece, "***");
        }
    }
    out
}
fn stream(
    c: &Connection,
    id: i64,
    name: &str,
    co: &mut Command,
    vals: &Map<String, String>,
    input: Stdio,
) -> Result<()> {
    let mut child = co
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(input)
        .spawn()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(4096);
    for pipe in [
        Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ] {
        let tx = tx.clone();
        thread::spawn(move || {
            for l in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                if tx
                    .send(String::from_utf8_lossy(&l).trim_end().to_owned())
                    .is_err()
                {
                    break;
                }
            }
        });
    }
    drop(tx);
    loop {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(first) => {
                let mut lines = vec![mask(&first, vals)];
                let deadline = std::time::Instant::now() + Duration::from_millis(25);
                while lines.len() < 128 {
                    let Some(left) = deadline.checked_duration_since(std::time::Instant::now())
                    else {
                        break;
                    };
                    let Ok(line) = rx.recv_timeout(left) else {
                        break;
                    };
                    lines.push(mask(&line, vals));
                }
                let mut retry = Duration::from_millis(100);
                while let Err(error) = storage::write_lines(c, id, name, &lines) {
                    storage::report("build logs", Some(id), &error);
                    if !storage::contended(&error)
                        || host::STOP.load(Ordering::SeqCst)
                        || status(c, id) == "Cancelled"
                    {
                        break;
                    }
                    thread::sleep(retry);
                    retry = (retry * 2).min(Duration::from_secs(2));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            _ => (),
        }
        if status(c, id) == "Cancelled" || host::STOP.load(Ordering::SeqCst) {
            let _ = cmd("taskkill.exe")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .output();
            let _ = child.kill();
            let _ = child.wait();
            bail!("Cancelled")
        }
    }
    let rc = child.wait()?;
    ensure!(rc.success(), "Exit code {}", rc.code().unwrap_or(-1));
    Ok(())
}

fn health(h: &Health) -> Result<()> {
    for i in 0..=h.retries.unwrap_or(0) {
        if i > 0 {
            thread::sleep(Duration::from_secs(secs(&h.interval, 5)?))
        }
        let mut co = cmd("curl.exe");
        co.args([
            "-s",
            "--proto",
            "=http,https",
            "-o",
            "NUL",
            "-w",
            "%{http_code}",
            "--max-time",
            &secs(&h.timeout, 10)?.to_string(),
            "--",
            &h.url,
        ]);
        if output(&mut co).ok().and_then(|x| x.parse::<u16>().ok()) == Some(h.status.unwrap_or(200))
        {
            return Ok(());
        }
    }
    bail!("Health check gagal")
}
fn execute(id: i64) -> Result<()> {
    let c = db()?;
    let mut r = run(&c, id)?;
    let w = one(&c, s(&r, "workflow"))?;
    let p = one(&c, s(&r, "pid"))?;
    ensure!(w["policy"] != "Pending Setup", "Workflow tidak aktif");
    let raw = yaml(id, &w)?;
    ensure!(hash(&raw) == r["hash"], "Snapshot YAML berubah");
    let spec = parse(&raw)?;
    let preview = r["trigger"] == "Build only";
    let e = if preview { V::Null } else { target(&c, &r)? };
    if preview {
        ensure!(
            spec.deployment.strategy == "scripted",
            "Workflow preview tidak valid"
        );
    }
    ensure!(
        r["target"] == target_key(&e),
        "Target berubah. Buat deployment baru."
    );
    if requires_approval(&w, &r) && get(&c, &format!("approval{id}")) != s(&r, "hash") {
        change(&c, id, "Running", "Awaiting Approval")?;
        return Ok(());
    }
    let vals = values(&c, &r, &e, &raw)?;
    let (mut paths, missing) = runtimes(&c, &spec, &p, &snap(id))?;
    ensure!(
        missing.is_empty(),
        "Runtime tidak tersedia: {}",
        missing.join(", ")
    );
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(paths)?;
    let work = dir(id).join("work");
    copy(&snap(id), &work, false)?;
    ensure!(
        fingerprint(&work)? == r["tree"],
        "Isi snapshot berubah, deploy diblokir"
    );
    let mut remote = remote::Deploy::new(&e, id, &spec.deployment)?;
    let mut switched = false;
    let mut package = None;
    let result = (|| -> Result<()> {
        for (i, step) in spec.steps.iter().enumerate() {
            storage::require_running(&c, id)?;
            let label = format!(
                "{} · {}",
                i + 1,
                if step.name.is_empty() {
                    if step.uses.is_empty() {
                        "Command"
                    } else {
                        &step.uses
                    }
                } else {
                    &step.name
                }
            );
            log(&c, id, &label, "Started");
            let mut env = spec.env.clone();
            env.extend(step.env.clone());
            let env: Map<_, _> = env
                .iter()
                .map(|(k, v)| (k.clone(), expand(v, &vals)))
                .collect();
            let script = expand(&step.run, &vals);
            match step.uses.as_str() {
                "archive" => {
                    let publish = &spec.steps.last().unwrap().with;
                    let pkg = release::package(&work, &step.with.source, &publish.script)?;
                    log(
                        &c,
                        id,
                        &label,
                        &format!("{} · SHA-256 {}", pkg.file.display(), pkg.digest),
                    );
                    r["archive"] = json!(pkg.file);
                    r["sha256"] = json!(pkg.digest);
                    set(&c, id, &r)?;
                    package = Some(pkg);
                }
                "publish" => {
                    let pkg = package.take().context("Paket tidak tersedia")?;
                    if preview {
                        log(
                            &c,
                            id,
                            &label,
                            "Build only: publish skipped. No server connection.",
                        );
                        log(&c, id, &label, "Skipped");
                        continue;
                    }
                    let base = s(&e, "path").trim_end_matches('/');
                    ensure!(
                        base == step.with.destination,
                        "Deployment path berbeda dari YAML"
                    );
                    if p["source"] == "Git Remote" && r["trigger"] != "Redeploy" {
                        ensure!(
                            read_head(&p, |line| log(&c, id, "Git", line))? == s(&r, "commit"),
                            "Branch berubah saat build. Publikasi dibatalkan."
                        );
                    }
                    let stamp = Utc::now().format("%Y%m%d%H%M%S").to_string();
                    let script =
                        release::publish_command(base, &step.with.script, &pkg.digest, &stamp)?;
                    let mut co = remote::ssh(&e["host"])?;
                    co.arg(script);
                    storage::require_running(&c, id)?;
                    log(&c, id, &label, &format!("Release {base}/releases/{stamp}"));
                    stream(
                        &c,
                        id,
                        &label,
                        &mut co,
                        &vals,
                        Stdio::from(fs::File::open(pkg.file)?),
                    )?;
                }
                "upload" | "sync" => {
                    let mut opt = step.with.clone();
                    opt.destination = expand(&opt.destination, &vals);
                    if step.uses == "upload" {
                        opt.mode = "update".into()
                    }
                    remote.sync(&work, &opt, &c)?;
                }
                "http" => {
                    health(&Health {
                        url: expand(&step.with.url, &vals),
                        status: step.with.expected_status,
                        ..Default::default()
                    })?;
                }
                _ => {
                    let mut co = if step.runs_on == "remote" {
                        remote.command(&script, &env)?
                    } else {
                        let mut shell = cmd("powershell.exe");
                        shell.current_dir(&work).args(["-NoProfile","-NonInteractive","-Command",&format!("$ErrorActionPreference='Stop'; {script}\nif ($null -ne $LASTEXITCODE) {{exit $LASTEXITCODE}}")]).env("PATH",&path).env("GOTOOLCHAIN","local").envs(env);
                        shell
                    };
                    stream(&c, id, &label, &mut co, &vals, Stdio::null())?;
                }
            }
            log(&c, id, &label, "Completed");
        }
        storage::require_running(&c, id)?;
        remote.activate()?;
        switched = true;
        if let Some(h) = &spec.deployment.health_check {
            log(&c, id, "Health check", "Started");
            let mut h = h.clone();
            h.url = expand(&h.url, &vals);
            health(&h)?;
            log(&c, id, "Health check", "Completed")
        }
        remote.commit(&c)?;
        Ok(())
    })();
    if let Err(err) = result {
        log(&c, id, "Error", &mask(&format!("{err:#}"), &vals));
        let mode = &spec.deployment.rollback;
        let cause = if switched {
            "health-check-failure"
        } else {
            "post-deploy-failure"
        };
        if remote.recoverable() && (mode.on.is_empty() || mode.on.iter().any(|x| x == cause)) {
            if mode.mode == "automatic" {
                remote.restore()?;
                change(&c, id, "Running", "Rolled Back")?;
                return Ok(());
            }
            if mode.mode == "manual" {
                change(&c, id, "Running", "Rollback Available")?;
                return Ok(());
            }
        }
        bail!("Workflow gagal")
    }
    r["finished"] = json!(now());
    set(&c, id, &r)?;
    if change(&c, id, "Running", "Success")? && !e.is_null() {
        c.execute("update runs set status='Superseded' where id<? and json_extract(v,'$.target')=? and status in ('Queued','Waiting for Runtime','Awaiting Approval','Rollback Available','Checking')",params![id,s(&r,"target")])?;
    }
    Ok(())
}
fn target_key(e: &V) -> V {
    if e.is_null() {
        return V::Null;
    }
    json!(format!(
        "{}@{}:{}",
        s(&e["host"], "host").to_ascii_lowercase(),
        s(&e["host"], "port").parse::<u16>().unwrap_or(22),
        s(e, "path").trim_end_matches('/')
    ))
}
fn requires_approval(w: &V, r: &V) -> bool {
    r["localYaml"] == true || w["policy"] != "Auto Trust"
}

#[test]
fn only_explicit_auto_runs_without_approval() {
    let auto = json!({"policy":"Auto Trust"});
    assert!(!requires_approval(&auto, &json!({})));
    assert!(requires_approval(&auto, &json!({"localYaml":true})));
    for policy in ["Manual Approval", "Approval on Change", "Pending Setup", ""] {
        assert!(requires_approval(&json!({"policy":policy}), &json!({})));
    }
}

fn check(c: &Connection, id: i64, prepare_new: bool) -> Result<()> {
    let mut r = run(c, id)?;
    let w = one(c, s(&r, "workflow"))?;
    let p = one(c, s(&r, "pid"))?;
    if prepare_new {
        log(c, id, "Workspace", "Creating isolated snapshot");
        prepare(c, id, &mut r, &p, &w)?;
    }
    let raw = yaml(id, &w)?;
    let spec = parse(&raw)?;
    let e = if r["trigger"] == "Build only" {
        V::Null
    } else {
        target(c, &r)?
    };
    if spec.deployment.strategy == "scripted" && !e.is_null() {
        ensure!(
            s(&e, "path").trim_end_matches('/') == spec.steps.last().unwrap().with.destination,
            "Deployment path berbeda dari YAML"
        );
        if let Some(g) = &spec.on.git {
            ensure!(
                p["source"] == "Git Remote" && g.branches.iter().any(|b| b == branch(&p)),
                "Publish memerlukan Git Remote dan branch yang sesuai"
            );
        }
    }
    ensure!(
        prepare_new || r["target"] == target_key(&e),
        "Target berubah, buat deployment baru"
    );
    r["target"] = target_key(&e);
    set(c, id, &r)?;
    let (_, missing) = runtimes(c, &spec, &p, &snap(id))?;
    let approved = get(c, &format!("approval{id}")) == s(&r, "hash");
    let next=if !e.is_null()&&c.query_row("select count(*) from runs where id>? and status='Success' and json_extract(v,'$.target')=?",params![id,s(&r,"target")],|r|r.get::<_,i64>(0))?>0{"Superseded"}
 else if !missing.is_empty(){log(c,id,"Runtime",&format!("Missing: {}",missing.join(", ")));"Waiting for Runtime"}
 else if approved || !requires_approval(&w,&r){"Queued"}else{"Awaiting Approval"};
    change(
        c,
        id,
        if prepare_new { "Preparing" } else { "Checking" },
        next,
    )?;

    Ok(())
}
fn task(id: i64, state: &str) {
    let Ok(c) = db() else { return };
    let res = (|| -> Result<()> {
        match state {
            "Preparing" => check(&c, id, true),
            "Checking" => check(&c, id, false),
            "Running" => execute(id),
            "Restoring" => {
                let r = run(&c, id)?;
                let e = target(&c, &r)?;
                ensure!(
                    r["target"] == target_key(&e),
                    "Target berubah, pemulihan diblokir"
                );
                let w = one(&c, s(&r, "workflow"))?;
                let spec = parse(&yaml(id, &w)?)?;
                remote::Deploy::new(&e, id, &spec.deployment)?.restore()?;
                change(&c, id, state, "Rolled Back")?;
                Ok(())
            }
            _ => Ok(()),
        }
    })();
    if let Err(e) = res {
        log(&c, id, "Error", &format!("{e:#}"));
        let _ = change(&c, id, state, "Failed");
    }
    log(&c, id, "Runner", &status(&c, id));
}
pub(crate) fn remote_head(p: &V) -> Result<String> {
    read_head(p, |_| {})
}
fn read_head(p: &V, trace: impl FnOnce(&str)) -> Result<String> {
    let reference = if branch(p) == "HEAD" {
        "HEAD".to_owned()
    } else {
        format!("refs/heads/{}", branch(p))
    };
    let args = ["ls-remote", "--exit-code", "--", s(p, "remote"), &reference];
    trace(&git_line(&args));
    let reply = git(p, &args)?;
    let (sha, name) = reply
        .split_once('\t')
        .context("Referensi Git tidak ditemukan")?;
    ensure!(
        name == reference
            && matches!(sha.len(), 40 | 64)
            && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "Referensi tidak valid"
    );
    Ok(sha.to_owned())
}
pub(crate) fn poll_seconds(w: &V, g: &Git) -> Result<u64> {
    match w.get("pollSeconds").filter(|v| !v.is_null()) {
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=86400).contains(n))
            .context("Check interval must be 1–86400 whole seconds"),
        None => secs(&g.interval, 60),
    }
}

#[test]
fn polling_override_is_optional_and_bounded() {
    let g = Git {
        interval: "30s".into(),
        ..Default::default()
    };
    assert_eq!(poll_seconds(&json!({}), &g).unwrap(), 30);
    assert_eq!(
        poll_seconds(&json!({"pollSeconds":null}), &Git::default()).unwrap(),
        60
    );
    for n in [1, 10, 45, 86400] {
        assert_eq!(poll_seconds(&json!({"pollSeconds":n}), &g).unwrap(), n);
    }
    for invalid in [json!(0), json!(-1), json!(86401), json!(1.5), json!("10")] {
        assert!(poll_seconds(&json!({"pollSeconds":invalid}), &g).is_err());
    }
}

fn triggers() -> Result<()> {
    let c = db()?;
    for w in list(&c, "workflow")? {
        if w["policy"] == "Pending Setup" || w["missing"] == true {
            continue;
        }
        let Ok(spec) = parse(s(&w, "raw")) else {
            continue;
        };
        let p = one(&c, s(&w, "project"))?;
        for x in spec.on.schedule {
            let t = Local::now();
            let k = format!("{}:{}:{}", s(&w, "id"), x.cron, t.timestamp() / 60);
            if schedule(&x.cron)?
                .after(&(t - chrono::Duration::seconds(60)))
                .next()
                .is_some_and(|a| a <= t)
                && get(&c, &k).is_empty()
            {
                queue(&c, &w, "Schedule", None)?;
                put(&c, &k, "1")?;
            }
        }
        if let Some(g) = spec.on.git {
            if p["source"] != "Git Remote"
                || (!g.branches.is_empty() && !g.branches.iter().any(|x| x == branch(&p)))
            {
                continue;
            }
            let key = format!(
                "git:{}:{}:{}",
                s(&w, "id"),
                hash(s(&p, "remote")),
                branch(&p)
            );
            let last = get(&c, &key);
            if now() - get(&c, &format!("{key}:time")).parse::<i64>().unwrap_or(0)
                < poll_seconds(&w, &g)? as i64
            {
                continue;
            }
            put(&c, &format!("{key}:time"), &now().to_string())?;
            let mut command = String::new();
            if let Ok(head) = read_head(&p, |line| command.push_str(line)) {
                if !head.is_empty() && head != last {
                    if !last.is_empty() {
                        let id = queue_at(&c, &w, "Git Remote", None, Some(&head))?;
                        log(&c, id, "Git", &command);
                    }
                    put(&c, &key, &head)?;
                }
            }
        }
    }
    Ok(())
}
pub fn worker() -> Result<()> {
    let c = db()?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root().join("worker.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    c.execute_batch("BEGIN IMMEDIATE")?;
    put(&c, "beat", &now().to_string())?;
    c.execute_batch("UPDATE runs SET status='Interrupted' WHERE status in ('Preparing','Running','Restoring'); COMMIT;")?;
    let mut live: Vec<(i64, V, thread::JoinHandle<()>)> = vec![];
    let mut timer = None::<thread::JoinHandle<Result<()>>>;
    let mut last_check = 0;
    let mut last_beat = 0;
    let mut delay = Duration::from_millis(100);
    if root().join("installed").exists() {
        maintenance::probe(&c)?;
    }
    while !host::STOP.load(Ordering::SeqCst) {
        let tick = (|| -> Result<()> {
            if maintenance::paused(&c) {
                live.retain(|x| !x.2.is_finished());
                if live.is_empty() && timer.as_ref().is_none_or(|t| t.is_finished()) {
                    put(&c, "idle", &get(&c, "pause"))?;
                }
                storage::heartbeat(&c, &mut last_beat)?;
                thread::sleep(Duration::from_millis(250));
                return Ok(());
            }
            storage::heartbeat(&c, &mut last_beat)?;
            if now() != last_check && timer.as_ref().is_none_or(|h| h.is_finished()) {
                last_check = now();
                timer = Some(thread::spawn(triggers));
            }
            live.retain(|x| !x.2.is_finished());
            let mut stmt=c.prepare("select id,status,v from runs where status in ('Pending','Checking','Queued','Restoring') order by id")?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, state, raw) in rows {
                if live.iter().any(|x| x.0 == id) {
                    continue;
                }
                let r: V = serde_json::from_str(&raw)?;
                let phase = match state.as_str() {
                    "Pending" => "Preparing",
                    "Checking" => "Checking",
                    "Restoring" => "Restoring",
                    _ => "Running",
                };
                if phase == "Preparing"
                    && c.query_row(
                        "select count(*) from runs where id<? and w=? and status='Preparing'",
                        params![id, s(&r, "workflow")],
                        |row| row.get::<_, i64>(0),
                    )? > 0
                {
                    continue;
                }
                if phase == "Running" || phase == "Restoring" {
                    if phase=="Running" && matches!(s(&r,"strategy"),""|"fifo") && c.query_row("select count(*) from runs where id<? and json_extract(v,'$.group')=? and status in ('Checking','Queued','Waiting for Runtime','Awaiting Approval')",params![id,s(&r,"group")],|row|row.get::<_,i64>(0))?>0{continue}
                    let same = live
                        .iter()
                        .filter(|x| x.1["group"] == r["group"])
                        .collect::<Vec<_>>();
                    if phase == "Running"
                        && matches!(s(&r, "strategy"), "latest-only" | "cancel-previous")
                    {
                        if c.query_row("select count(*) from runs where id>? and status='Queued' and json_extract(v,'$.group')=?",params![id,s(&r,"group")],|row|row.get::<_,i64>(0))?>0{change(&c,id,"Queued","Superseded")?;continue}
                        if r["strategy"] == "cancel-previous" {
                            for x in &same {
                                if x.0 < id {
                                    change(&c, x.0, "Running", "Cancelled")?;
                                }
                            }
                        }
                    }
                    if same.len()
                        >= if r["strategy"] == "parallel" {
                            r["limit"].as_u64().unwrap_or(2) as usize
                        } else {
                            1
                        }
                    {
                        continue;
                    }
                    if !r["target"].is_null() && live.iter().any(|x| x.1["target"] == r["target"]) {
                        continue;
                    }
                }
                if live.len() < 6 && change(&c, id, &state, phase)? {
                    live.push((id, r, thread::spawn(move || task(id, phase))))
                }
            }
            Ok(())
        })();
        if let Err(error) = tick {
            storage::report("worker tick", None, &error);
            // Dropping live detaches build threads and loses target ownership.
            if !storage::contended(&error) && live.iter().all(|x| x.2.is_finished()) {
                return Err(error);
            }
            thread::sleep(delay);
            delay = (delay * 2).min(Duration::from_secs(2));
            continue;
        }
        delay = Duration::from_millis(100);
        thread::sleep(Duration::from_millis(350));
    }
    put(&c, "beat", "0")?;
    Ok(())
}
pub fn smoke() -> Result<()> {
    let temp = std::env::temp_dir().join(uid());
    std::env::set_var("DEPLOY_RUNNER_DATA", &temp);
    init()?;
    let c = db()?;
    let path = temp.join("example/.deploy/workflows");
    fs::create_dir_all(&path)?;
    fs::write(
        path.join("demo.yml"),
        "name: Smoke\nsteps:\n  - run: Write-Output 'runner-ok'",
    )?;
    let p = request(
        json!({"op":"save","item":{"name":"Sample","kind":"project","source":"Local Folder","path":temp.join("example")}}),
    )?;
    let key = format!("{}:demo.yml", p.as_str().unwrap());
    let mut w = one(&c, &key)?;
    w["policy"] = json!("Auto Trust");
    save(&c, &w)?;
    let id = queue(&c, &one(&c, &key)?, "Manual", None)?;
    thread::spawn(worker);
    for _ in 0..100 {
        if matches!(status(&c, id).as_str(), "Success" | "Failed") {
            break;
        }
        thread::sleep(Duration::from_millis(200))
    }
    fs::write(
        temp.join("result.json"),
        request(json!({"op":"logs","id":id}))?.to_string(),
    )?;
    ensure!(status(&c, id) == "Success", "Smoke gagal");
    Ok(())
}
