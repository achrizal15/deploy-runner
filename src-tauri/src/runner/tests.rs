use super::*;
#[test]
fn runtimes_and_targets() {
    assert!(version_ok("1.24.6", "1.24"));
    assert!(!version_ok("1.241.6", "1.24"));
    assert!(version_ok("8.4.4", "^8.2"));
    assert!(version_ok("22.1.0", ">=20 <23"));
    assert!(!version_ok("18.4.1", ">=20 <23"));
    assert!(version_ok("22.1.0", "18.x || 22.x"));
    assert_eq!(
        target_key(&json!({"host":{"host":"Host","port":"22"},"path":"/app/"})),
        target_key(&json!({"host":{"host":"host"},"path":"/app"}))
    );
    assert!(remote::path("/var/www/../site").is_err());
    assert!(remote::path("/").is_err());
}
#[test]
fn snapshot_and_access() -> Result<()> {
    let temp = std::env::temp_dir().join(uid());
    std::env::set_var("DEPLOY_RUNNER_DATA", &temp);
    init()?;
    let c = db()?;
    let demo = json!({"name":"Test","kind":"server","host":"example.invalid","sessionPassword":"example-only"});
    let key = request(json!({"op":"save","item":demo}))?;
    let item = one(&c, key.as_str().unwrap())?;
    assert!(!item.to_string().contains("example-only"));
    let ui = request(json!({"op":"state"}))?;
    assert!(!ui.to_string().contains("encrypted"));
    let mut changed = ui["items"][0].clone();
    changed["host"] = json!("another.invalid");
    assert!(request(json!({"op":"save","item":changed})).is_err());
    changed["forget"] = json!(true);
    request(json!({"op":"save","item":changed}))?;
    let id = request(json!({"op":"example"}))?;
    let p = one(&c, id.as_str().unwrap())?;
    let key = format!("{}:check.yml", s(&p, "id"));
    let mut w = one(&c, &key)?;
    assert!(queue(&c, &w, "Manual", None).is_err());
    w["policy"] = json!("Auto Trust");
    save(&c, &w)?;
    let path = Path::new(s(&p, "path"));
    fs::write(path.join("test.txt"), "original")?;
    fs::write(path.join(".env"), "not copied")?;
    let raw = "name: Test\nruntime: {tool: '3'}\nsteps:\n  - run: Get-Content test.txt";
    fs::write(path.join(".deploy/workflows/check.yml"), raw)?;
    let n = queue(&c, &w, "Manual", None)?;
    change(&c, n, "Pending", "Preparing")?;
    check(&c, n, true)?;
    assert_eq!(status(&c, n), "Waiting for Runtime");
    fs::write(path.join("test.txt"), "updated")?;
    assert_eq!(fs::read_to_string(snap(n).join("test.txt"))?, "original");
    assert!(!snap(n).join(".env").exists());
    save(
        &c,
        &json!({"kind":"runtime","id":"runtime","name":"tool","version":"3","path":std::env::current_exe()?}),
    )?;
    assert_eq!(status(&c, n), "Waiting for Runtime");
    request(json!({"op":"resume","id":n}))?;
    check(&c, n, false)?;
    assert_eq!(status(&c, n), "Queued");
    let r = run(&c, n)?;
    let mut secret =
        json!({"id":"key","name":"TOKEN","kind":"secret","scope":"global","allowed":[id]});
    let key = "$\u{7b}\u{7b} secrets.TOKEN }}";
    for v in ["oldvalue", "rotatedvalue"] {
        secret["value"] = json!(v);
        request(json!({"op":"save","item":secret}))?;
        let vals = values(&c, &r, &V::Null, key)?;
        assert_eq!(expand(key, &vals), v);
        assert_eq!(mask(v, &vals), "***");
    }
    secret["allowed"] = json!([]);
    request(json!({"op":"save","item":secret}))?;
    assert!(values(&c, &r, &V::Null, key).is_err());
    // Two independent snapshots must use the original commit despite edits on disk.
    let base = s(&p, "path");
    git(&p, &["-C", base, "init", "-b", "main"])?;
    git(
        &p,
        &["-C", base, "add", "test.txt", ".deploy/workflows/check.yml"],
    )?;
    git(
        &p,
        &[
            "-C",
            base,
            "-c",
            "user.name=Runner Test",
            "-c",
            "user.email=runner@example.invalid",
            "commit",
            "-m",
            "Fixture",
        ],
    )?;
    fs::write(path.join("test.txt"), "uncommitted")?;
    let mut local = p.clone();
    local["source"] = json!("Git Local");
    local["branch"] = json!("main");
    save(&c, &local)?;
    let id = queue(&c, &w, "Manual", None)?;
    change(&c, id, "Pending", "Preparing")?;
    check(&c, id, true)?;
    assert_eq!(fs::read_to_string(snap(id).join("test.txt"))?, "updated");
    assert_eq!(fs::read_to_string(path.join("test.txt"))?, "uncommitted");
    let next = queue(&c, &w, "Redeploy", Some(n))?;
    change(&c, next, "Pending", "Preparing")?;
    check(&c, next, true)?;
    assert_eq!(fs::read_to_string(snap(next).join("test.txt"))?, "original");
    assert_ne!(id, next);
    poll_branch(&c, base, local, w)?;
    Ok(())
}
// Use the existing temporary Git fixture, never a real remote or production ref.
fn poll_branch(c: &Connection, base: &str, p: V, mut w: V) -> Result<()> {
    let path = Path::new(base).join(".deploy/workflows/check.yml");
    let raw="name: Trigger test\non:\n  git: {branches: [production], interval: 1s}\nsteps: [{run: echo}]";
    fs::write(path, raw)?;
    let commit = |title: &str| {
        git(
            &p,
            &[
                "-C",
                base,
                "-c",
                "user.name=Runner Test",
                "-c",
                "user.email=runner@example.invalid",
                "commit",
                "-am",
                title,
            ],
        )
    };
    commit("Set up trigger")?;
    git(&p, &["-C", base, "branch", "production"])?;
    let mut remote = p.clone();
    remote["source"] = json!("Git Remote");
    remote["remote"] = json!(base);
    remote["branch"] = json!("production");
    save(c, &remote)?;
    w["raw"] = json!(raw);
    save(c, &w)?;
    let count = || {
        c.query_row(
            "select count(*) from runs where json_extract(v,'$.trigger')='Git Remote'",
            [],
            |r| r.get::<_, i64>(0),
        )
    };
    let poll = || -> Result<()> {
        c.execute("update kv set v='0' where k like 'git:%:time'", [])?;
        triggers()
    };
    poll()?;
    assert_eq!(count()?, 0);
    fs::write(Path::new(base).join("test.txt"), "main changed")?;
    commit("main only")?;
    poll()?;
    assert_eq!(count()?, 0);
    git(&p, &["-C", base, "branch", "-f", "production", "main"])?;
    let observed = remote_head(&remote)?;
    poll()?;
    poll()?;
    assert_eq!(count()?, 1);
    let run_id = c.query_row("select max(id) from runs", [], |r| r.get::<_, i64>(0))?;
    fs::write(Path::new(base).join("test.txt"), "newer commit")?;
    commit("later")?;
    git(&p, &["-C", base, "branch", "-f", "production", "main"])?;
    change(c, run_id, "Pending", "Preparing")?;
    check(c, run_id, true)?;
    let history = run(c, run_id)?;
    assert_eq!(history["commit"], observed);
    assert_eq!(history["branch"], "production");
    assert_eq!(history["subject"], "main only");
    let trace: String = c.query_row(
        "select group_concat(line, char(10)) from logs where run=? and step='Git'",
        [run_id],
        |r| r.get(0),
    )?;
    assert!(trace.contains("git ls-remote --exit-code -- <source> refs/heads/production"));
    assert!(trace.contains("git clone --no-local --no-checkout -- <source>"));
    assert!(trace.contains(&format!("checkout --detach {observed}")));
    assert!(trace.contains("rev-parse HEAD"));
    assert_eq!(
        fs::read_to_string(snap(run_id).join("test.txt"))?,
        "main changed"
    );
    Ok(())
}
#[test]
fn direct_sync_conflict_and_backup() -> Result<()> {
    direct_sync_fixture(0)?;
    direct_sync_fixture(10)
}

fn direct_sync_fixture(assets: usize) -> Result<()> {
    if !Path::new(r"C:\Program Files\Git\usr\bin\bash.exe").is_file() {
        return Ok(());
    }
    let tmp = std::env::temp_dir().join(uid());
    let work = tmp.join("local");
    let dest = tmp.join("server");
    fs::create_dir_all(&work)?;
    fs::create_dir_all(&dest)?;
    fs::write(work.join("index.html"), "v1")?;
    fs::write(dest.join("index.html"), "original")?;
    fs::write(dest.join("keep.txt"), "keep")?;
    let unix = output(
        cmd(r"C:\Program Files\Git\usr\bin\cygpath.exe")
            .arg("-u")
            .arg(&dest),
    )?;
    let env = json!({"path":unix,"host":{"localFixture":true,"id":"test"}});
    let c = Connection::open_in_memory()?;
    c.execute_batch("create table runs(id integer,status text);insert into runs values(1,'Running'),(2,'Running');create table kv(k text primary key,v text);")?;
    let d = Deployment::default();
    let mut opts = Options::default();
    for n in 0..assets {
        fs::write(work.join(format!("asset-{n}.js")), format!("file {n}"))?;
    }
    let mut first = remote::Deploy::new(&env, 1, &d)?;
    first.sync(&work, &opts, &c)?;
    first.commit(&c)?;
    assert_eq!(fs::read_to_string(dest.join("index.html"))?, "v1");
    assert_eq!(fs::read_to_string(dest.join("keep.txt"))?, "keep");
    for n in 0..assets {
        let asset = format!("asset-{n}.js");
        assert_eq!(fs::read_to_string(dest.join(&asset))?, format!("file {n}"));
        fs::remove_file(work.join(asset))?;
    }
    fs::write(work.join("new.js"), "new")?;
    fs::write(dest.join("index.html"), "hotfix")?;
    fs::write(work.join("index.html"), "v2")?;
    let mut second = remote::Deploy::new(&env, 2, &d)?;
    assert!(second
        .sync(&work, &opts, &c)
        .unwrap_err()
        .to_string()
        .contains("Konflik"));
    opts.on_conflict = "backup".into();
    second.sync(&work, &opts, &c)?;
    assert_eq!(fs::read_to_string(dest.join("index.html"))?, "v2");
    assert!(!dest.join("asset-1.js").exists());
    assert!(dest.join("new.js").exists());
    second.restore()?;
    assert_eq!(dest.join("asset-1.js").exists(), assets > 1);
    assert!(!dest.join("new.js").exists());
    assert_eq!(fs::read_to_string(dest.join("index.html"))?, "hotfix");
    Ok(())
}

#[test]
fn git_history_masks_url_and_quotes_paths() {
    assert_eq!(
        git_line(&[
            "clone",
            "--",
            "https://user:secret@host/repo?key=hidden",
            "a b's"
        ]),
        "git clone -- <source> 'a b''s'"
    );
}
