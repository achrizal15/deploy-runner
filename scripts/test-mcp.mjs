import { DatabaseSync } from "node:sqlite";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import {
  mkdtempSync,
  mkdirSync,
  existsSync,
  readFileSync,
  writeFileSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { once } from "node:events";
const temp = mkdtempSync(join(tmpdir(), "deploy-mcp-"));
const root = join(temp, "projects"),
  data = join(temp, "state");
mkdirSync(root);
const child = spawn(
  resolve(process.argv[2] || "target/release/deploy-runner.exe"),
  ["--mcp", "--root", root],
  {
    env: { ...process.env, DEPLOY_RUNNER_DATA: data },
    windowsHide: true,
    stdio: ["pipe", "pipe", "inherit"],
  },
);
const exited = once(child, "exit");
const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
let id = 0;
async function send(method, params = {}, notify = false) {
  const req = { jsonrpc: "2.0", method, params };
  if (!notify) req.id = ++id;
  child.stdin.write(JSON.stringify(req) + "\n");
  if (notify) return;
  for (;;) {
    const line = await lines.next();
    assert(!line.done, "MCP process closed stdout");
    const message = JSON.parse(line.value);
    if (message.id === undefined) continue;
    assert.equal(message.id, id);
    assert(!message.error, JSON.stringify(message.error));
    return message.result;
  }
}
async function call(name, args = {}, error = false) {
  const r = await send("tools/call", { name, arguments: args });
  assert.equal(Boolean(r.isError), error, JSON.stringify(r));
  return r.structuredContent ?? JSON.parse(r.content[0].text);
}
const timer = setTimeout(() => child.kill(), 35000);
try {
  const hello = await send("initialize", {
    protocolVersion: "2025-11-25",
    capabilities: {},
    clientInfo: { name: "local-test", version: "1.0" },
  });
  assert(hello.capabilities.tools);
  await send("notifications/initialized", {}, true);
  const { tools } = await send("tools/list");
  assert.deepEqual(tools.map((t) => t.name).sort(), [
    "inspect_project",
    "list_workspace",
    "setup_project",
    "validate_workflow",
  ]);
  console.log("Handshake and tool discovery OK", hello.protocolVersion);
  assert.equal((await call("list_workspace")).projects.length, 0);
  await call("inspect_project", { path: temp }, true);
  await call("validate_workflow", { yaml: "steps: []" }, true);
  const fixture = new DatabaseSync(join(data, "runner.db"));
  fixture
    .prepare("insert into data values(?,?,?)")
    .run(
      "demo",
      "server",
      JSON.stringify({
        kind: "server",
        id: "demo",
        name: "Test Server",
        encrypted: [1, 2, 3],
        host: "not-visible.invalid",
      }),
    );
  fixture.close();
  const servers = (await call("list_workspace")).servers;
  assert.deepEqual(servers, [{ id: "demo", name: "Test Server" }]);
  const path = join(root, "Demo App");
  mkdirSync(path);
  writeFileSync(join(path, "package.json"), '{"scripts":{"build":"echo ok"}}');
  const args = { path };
  const plan = await call("inspect_project", args);
  assert.equal(plan.template, "Node.js");
  assert(!existsSync(join(path, ".deploy")));
  assert.equal(
    (await call("validate_workflow", { yaml: plan.starterYaml })).valid,
    true,
  );
  await call("setup_project", { path, workflow: "../x.yml" }, true);
  await call(
    "setup_project",
    { path, server_id: "missing", destination: "/var/www/test" },
    true,
  );
  assert(!existsSync(join(path, ".deploy")));
  const made = await call("setup_project", args);
  assert.equal(made.status, "registered");
  assert.equal((await call("setup_project", args)).id, made.id);
  assert.equal(
    readFileSync(join(path, ".deploy/workflows/production.yml"), "utf8"),
    plan.starterYaml,
  );
  const second = join(root, "Existing");
  mkdirSync(join(second, ".deploy/workflows"), { recursive: true });
  const file = join(second, ".deploy/workflows/local.yaml");
  const raw = "name: Existing\nsteps:\n  - run: echo private-marker\n";
  writeFileSync(file, raw);
  const saved = await call("setup_project", { path: second });
  assert(!JSON.stringify(saved).includes("private-marker"));
  assert.equal(readFileSync(file, "utf8"), raw);
  const third = join(root, "Go");
  mkdirSync(third);
  writeFileSync(join(third, "go.mod"), "module example\ngo 1.24\n");
  execFileSync("git", ["init", "-q", third]);
  execFileSync("git", [
    "-C",
    third,
    "remote",
    "add",
    "origin",
    "https://example.invalid/project.git",
  ]);
  const git = await call("setup_project", {
    path: third,
    watch_seconds: 30,
    server_id: "demo",
    destination: "/var/www/demo",
  });
  assert.equal(git.source, "Git Remote");
  assert.equal(git.workflow.git.intervalSeconds, 30);
  assert.equal(git.branch, "production");
  const state = await call("list_workspace");
  assert.equal(state.projects.length, 3);
  assert.deepEqual(state.projects.find((p) => p.id === git.id).environments, [
    { name: "production", serverId: "demo", destination: "/var/www/demo" },
  ]);
  const verify = new DatabaseSync(join(data, "runner.db"), { readOnly: true });
  assert.equal(verify.prepare("select count(*) as n from runs").get().n, 0);
  verify.close();
  for (const kind of ["Laravel", "Bun"]) {
    const directory = join(root, kind);
    mkdirSync(directory);
    for (const name of kind === "Laravel"
      ? ["artisan", "composer.json"]
      : ["bun.lock", "package.json"])
      writeFileSync(join(directory, name), "{}");
    const draft = await call("inspect_project", {
      path: directory,
      server_id: "demo",
      destination: "/var/www/demo",
    });
    assert.equal(draft.template, kind);
    assert.equal(draft.workflow.environment, "production");
    assert(!existsSync(join(directory, ".deploy")));
  }
  assert(state.projects.every((p) => p.workflows[0].requiresApproval));
  console.log(
    "Preview, validation, protected paths, project registration, reuse, Git triggers and approval OK",
  );
} finally {
  child.stdin.end();
  const [code] = await exited;
  clearTimeout(timer);
  rmSync(temp, { recursive: true, force: true });
  if (code) console.error("MCP exit code", code);
}
