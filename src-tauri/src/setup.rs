use super::*;

pub fn inspect(a: &V) -> Result<V> {
    let path = Path::new(s(a, "path"));
    ensure!(path.is_dir(), "Choose an existing project folder");
    let has = |file: &str| path.join(file).is_file();
    let package: V =
        serde_json::from_str(&fs::read_to_string(path.join("package.json")).unwrap_or_default())
            .unwrap_or_default();
    let template = if has("go.mod") {
        "Go"
    } else if has("artisan") && has("composer.json") {
        "Laravel"
    } else if has("bun.lock")
        || has("bun.lockb")
        || s(&package, "packageManager").starts_with("bun@")
    {
        "Bun"
    } else if has("package.json") {
        "Node.js"
    } else {
        "Custom"
    };
    let mut files = vec![];
    if let Ok(entries) = fs::read_dir(path.join(".deploy/workflows")) {
        for entry in entries.flatten() {
            let p = entry.path();
            if matches!(p.extension().and_then(|x| x.to_str()), Some("yaml" | "yml"))
                && !entry.file_type()?.is_symlink()
            {
                let raw = fs::read_to_string(&p)?;
                files.push(json!({"file":p.file_name().unwrap().to_string_lossy(),"raw":raw}));
            }
        }
    }
    files.sort_by_key(|f| s(f, "file").to_owned());
    let git = |args: &[&str]| output(cmd("git").arg("-C").arg(path).args(args)).unwrap_or_default();
    let repo = path.join(".git").exists();
    let mut url = if repo {
        git(&["remote", "get-url", "origin"])
    } else {
        String::new()
    };
    if !(url.starts_with("git@")
        || url.starts_with("https://") && !url.contains('@')
        || url.starts_with("ssh://git@"))
    {
        url.clear()
    }
    let branch = if repo {
        git(&["branch", "--show-current"])
    } else {
        String::new()
    };
    let go = if has("cmd/server/main.go") {
        "./cmd/server"
    } else {
        "."
    };
    Ok(
        json!({"template":template,"go":go,"git":repo,"remote":url,"branch":branch,"files":files,"build":package["scripts"]["build"].is_string(),"npmLock":has("package-lock.json"),"bunLock":has("bun.lock")||has("bun.lockb"),"name":path.file_name().unwrap_or_default().to_string_lossy()}),
    )
}

pub fn browse(c: &Connection, a: &V) -> Result<V> {
    let server = one(c, s(a, "key"))?;
    ensure!(server["kind"] == "server", "Select a server");
    let dir = s(a, "path");
    if dir != "/" {
        remote::path(dir)?;
    }
    let script = format!(
        "set -eu; cd '{dir}'; test -r .; find . -mindepth 1 -maxdepth 1 -type d -printf '%f\\0'"
    );
    let mut folders = output(remote::ssh(&server)?.arg(script))?
        .split('\0')
        .filter(|x| {
            !x.is_empty() && !x.starts_with('.') && remote::path(&format!("/x/{x}")).is_ok()
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    folders.sort();
    Ok(json!(folders))
}

pub fn write(c: &Connection, a: &V) -> Result<V> {
    let project = one(c, s(a, "project"))?;
    ensure!(project["kind"] == "project", "Missing project");
    let base = Path::new(s(&project, "path")).canonicalize()?;
    let name = s(a, "file");
    ensure!(
        !name.contains('/') && (name.ends_with(".yml") || name.ends_with(".yaml")),
        "Invalid workflow name"
    );
    release::relative(name)?;
    let raw = s(a, "raw");
    let w = parse(raw)?;
    let destination = s(a, "path").trim_end_matches('/');
    let server = s(a, "server");
    if !server.is_empty() {
        ensure!(
            one(c, server)?["kind"] == "server" && !w.environment.is_empty(),
            "Specify a workflow environment"
        );
        remote::path(destination)?;
        for st in &w.steps {
            let d = st.with.destination.trim_end_matches('/');
            ensure!(
                d.is_empty() || d == destination || d.contains("environment.path"),
                "Workflow destination differs from selected folder"
            );
        }
    }
    let mut folder = base.clone();
    for sub in [".deploy", "workflows"] {
        folder.push(sub);
        if !folder.try_exists()? {
            fs::create_dir(&folder)?
        }
        ensure!(
            fs::symlink_metadata(&folder)?.is_dir() && folder.canonicalize()?.starts_with(&base),
            "Unsafe workflow directory"
        );
    }
    let file = folder.join(name);
    let key = format!("{}:{name}", s(&project, "id"));
    let changed = if file.try_exists()? {
        ensure!(
            fs::symlink_metadata(&file)?.is_file(),
            "Invalid workflow file"
        );
        let existing = fs::read_to_string(&file)?;
        ensure!(
            a["original"] == existing,
            "File changed. Rescan before editing."
        );
        if existing != raw {
            let tmp = folder.join(format!("{}.tmp", uid()));
            fs::write(&tmp, raw)?;
            fs::rename(tmp, &file)?;
            true
        } else {
            false
        }
    } else {
        use std::io::Write;
        ensure!(
            a["original"].is_null(),
            "File removed. Rescan before editing."
        );
        fs::File::create_new(&file)?.write_all(raw.as_bytes())?;
        true
    };
    c.execute_batch("BEGIN IMMEDIATE")?;
    scan(c, &project)?;
    let mut item = one(c, &key)?;
    if !server.is_empty() {
        let mut e = list(c, "env")?
            .into_iter()
            .find(|e| e["project"] == project["id"] && e["name"] == w.environment)
            .unwrap_or_else(
                || json!({"id":uid(),"kind":"env","project":project["id"],"name":w.environment}),
            );
        if e["server"] != server || e["path"] != destination {
            c.execute("update data set v=json_set(v,'$.policy','Pending Setup') where kind='workflow' and json_extract(v,'$.project')=? and json_extract(v,'$.environment')=?",params![s(&project,"id"),w.environment])?;
            item["policy"] = json!("Pending Setup");
        }
        e["server"] = json!(server);
        e["path"] = json!(destination);
        save(c, &e)?;
    }
    if changed {
        item["approved"] = V::Null;
    }
    // Saving the reviewed workflow completes setup. Source or target changes
    // reset its policy before this point. Ordinary edits keep the user's choice.
    if item["policy"] != "Auto Trust" {
        item["policy"] = json!("Manual Approval");
    }
    save(c, &item)?;
    c.execute_batch("COMMIT")?;
    Ok(json!(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_browser_is_read_only() -> Result<()> {
        let bash = r"C:\Program Files\Git\usr\bin\bash.exe";
        if !Path::new(bash).exists() {
            return Ok(());
        }
        let temp = std::env::temp_dir().join(uid());
        fs::create_dir_all(temp.join("demo"))?;
        fs::write(temp.join("note"), "unchanged")?;
        let db = Connection::open_in_memory()?;
        db.execute_batch("create table data(id text primary key,kind text,v text)")?;
        save(
            &db,
            &json!({"id":"local","kind":"server","localFixture":true}),
        )?;
        let path = output(
            cmd(r"C:\Program Files\Git\usr\bin\cygpath.exe")
                .arg("-u")
                .arg(&temp),
        )?;
        let items = browse(&db, &json!({"key":"local","path":path}))?;
        assert_eq!(items, json!(["demo"]));
        assert_eq!(fs::read_to_string(temp.join("note"))?, "unchanged");
        assert!(browse(&db, &json!({"key":"local","path":"/var/../bad"})).is_err());
        fs::remove_dir_all(temp)?;
        Ok(())
    }
    #[test]
    fn existing_yaml_protected() -> Result<()> {
        let root = std::env::temp_dir().join(uid());
        fs::create_dir(&root)?;
        fs::write(root.join("go.mod"), "go 1.26")?;
        assert_eq!(inspect(&json!({"path":root}))?["template"], "Go");
        let db = Connection::open_in_memory()?;
        db.execute_batch("create table data(id text primary key,kind text,v text)")?;
        save(&db, &json!({"kind":"project","path":root,"id":"a"}))?;
        let mut req =
            json!({"project":"a","file":"a.yml","raw":"name: Example\nsteps: [{run: echo}]\n"});
        write(&db, &req)?;
        let mut item = one(&db, "a:a.yml")?;
        assert_eq!(item["policy"], "Manual Approval");
        item["policy"] = json!("Auto Trust");
        save(&db, &item)?;
        assert!(write(&db, &req).is_err());
        req["original"] = req["raw"].clone();
        req["raw"] = json!("name: Updated\nsteps: [{run: echo}]\n");
        write(&db, &req)?;
        assert_eq!(one(&db, "a:a.yml")?["policy"], "Auto Trust");
        req["original"] = req["raw"].clone();
        req["raw"] = json!("bad: true");
        assert!(write(&db, &req).is_err());
        assert_eq!(
            fs::read_to_string(root.join(".deploy/workflows/a.yml"))?,
            req["original"]
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
