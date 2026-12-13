import { test, expect, chromium } from "@playwright/test";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { once } from "node:events";
let data: string;
test.beforeEach(() => {
  data = mkdtempSync(join(tmpdir(), "runner-ui-"));
  mkdirSync(".tools", { recursive: true });
});
test("TC-POS-02 Go, Bun and PHP via registered runtimes", async () => {
  test.skip(
    process.env.RUN_STACK_TESTS !== "1",
    "Requires Go, PHP and Bun on PATH",
  );
  test.setTimeout(210000);
  const { page: p, close } = await start();
  try {
    for (const name of ["go", "bun", "php"]) {
      const file = execFileSync("where.exe", [name + ".exe"], {
        encoding: "utf8",
      }).split(/\r?\n/)[0];
      const version = execFileSync(
        file,
        [name === "go" ? "version" : "--version"],
        { encoding: "utf8" },
      ).match(/\d+\.\d+\.\d+/)![0];
      await p.getByRole("button", { name: "Runtimes", exact: true }).click();
      await p.getByRole("button", { name: "Add Runtime", exact: true }).click();
      await p.getByLabel("Name", { exact: true }).fill(name);
      await p.getByLabel("Version", { exact: true }).fill(version);
      await p.getByRole("textbox", { name: /Executable/ }).fill(file);
      await p.getByLabel("Global default").check();
      await p.getByRole("button", { name: "Save" }).click();
      await p.getByRole("button", { name: /^Projects/ }).click();
      await p.getByRole("button", { name: "Add Project" }).click();
      await p.getByPlaceholder(/my-app/).fill(resolve("examples", name));
      await p.getByLabel("Name", { exact: true }).fill(name + " sample");
      await p.getByRole("button", { name: "Save" }).click();
      await p.getByRole("button", { name: "Pending Setup" }).click();
      await p
        .getByLabel("Approval policy")
        .selectOption({ label: "Auto Trust" });
      await p.getByRole("button", { name: "Save" }).click();
      await p.getByRole("button", { name: "Run", exact: true }).click();
      await expect(
        p.getByText(/^(Success|Failed|Waiting for Runtime)$/).first(),
      ).toBeVisible({ timeout: 90000 });
      await expect(p.getByText("Success", { exact: true })).toBeVisible();
    }
  } finally {
    await close();
  }
});
async function start() {
  const port = 32000 + Math.floor(Math.random() * 16000);
  const endpoint = "http://127.0.0.1:" + port;
  const child = spawn(resolve("target/release/deploy-runner.exe"), [], {
    env: {
      ...process.env,
      DEPLOY_RUNNER_DATA: data,
      WEBVIEW2_USER_DATA_FOLDER: join(data, "browser"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port,
    },
    stdio: "ignore",
  });
  try {
    await expect
      .poll(
        () =>
          fetch(endpoint + "/json/version")
            .then((r) => r.ok)
            .catch(() => false),
        { timeout: 25000 },
      )
      .toBe(true);
    const browser = await chromium.connectOverCDP(endpoint, { slowMo: 220 });
    const page = browser.contexts()[0].pages()[0];
    await expect(page.getByRole("heading", { name: "Overview" })).toBeVisible({
      timeout: 15000,
    });
    return {
      page,
      close: async () => {
        await browser.close();
        if (child.exitCode === null) {
          const done = once(child, "exit");
          child.kill();
          await done;
        }
      },
    };
  } catch (e) {
    child.kill();
    throw e;
  }
}
test("TC-POS-01 approval, output and reconnect", async () => {
  const { page: p, close } = await start();
  try {
    await p.screenshot({ path: ".tools/overview.png" });
    await p.getByRole("button", { name: "Try example" }).click();
    await expect(
      p.getByRole("button", { name: "Run", exact: true }),
    ).toBeDisabled();
    await p.getByRole("button", { name: "Pending Setup" }).click();
    await p
      .getByLabel("Approval policy")
      .selectOption({ label: "Manual Approval" });
    await p.getByRole("button", { name: "Save" }).click();
    await p.getByRole("button", { name: "Run", exact: true }).click();
    await p.getByRole("button", { name: "Approve", exact: true }).click();
    await expect(p.getByText("Success", { exact: true })).toBeVisible({
      timeout: 30000,
    });
    await expect(
      p.getByText("Hello from Deploy Runner", { exact: false }),
    ).toBeVisible();
    await p.screenshot({ path: ".tools/run.png" });
  } finally {
    await close();
  }
  const second = await start();
  try {
    await expect(
      second.page.getByText("Success", { exact: true }),
    ).toBeVisible();
  } finally {
    await second.close();
  }
});
test("TC-POS-03 Build only without server", async () => {
  const { page: p, close } = await start();
  try {
    const folder = join(data, "build");
    mkdirSync(join(folder, ".deploy", "workflows"), { recursive: true });
    mkdirSync(join(folder, "out"));
    writeFileSync(join(folder, "out", "deploy.sh"), "exit 23\n");
    writeFileSync(
      join(folder, ".deploy", "workflows", "preview.yml"),
      [
        "name: Package only",
        "environment: production",
        "deployment: {strategy: scripted}",
        "steps:",
        "  - uses: archive",
        "    with: {source: out}",
        "  - uses: publish",
        "    with: {destination: /var/www/demo, script: deploy.sh}",
      ].join("\n"),
    );
    await p.getByRole("button", { name: "Add Project" }).click();
    await p.getByPlaceholder(/my-app/).fill(folder);
    await p.getByLabel("Name", { exact: true }).fill("Preview");
    await p.getByRole("button", { name: "Save" }).click();
    await expect(p.getByRole("button", { name: "Build only" })).toBeDisabled();
    await p.getByRole("button", { name: "Pending Setup" }).click();
    await p.getByLabel("Approval policy").selectOption({ label: "Auto Trust" });
    await p.getByRole("button", { name: "Save" }).click();
    await p.getByRole("button", { name: "Build only" }).click();
    await expect(p.getByText("Success", { exact: true })).toBeVisible({
      timeout: 20000,
    });
    await expect(p.getByText(/publish skipped/)).toBeVisible();
    await expect(
      p.getByRole("button", { name: "Redeploy as New" }),
    ).toHaveCount(0);
  } finally {
    await close();
  }
});
test("TC-NEG-01 invalid direct rollback", async () => {
  const { page: p, close } = await start();
  try {
    const folder = join(data, "bad", ".deploy", "workflows");
    mkdirSync(folder, { recursive: true });
    writeFileSync(
      join(folder, "bad.yml"),
      "name: Invalid\nsteps: [{run: echo}]\ndeployment:\n  strategy: direct\n  backup: {mode: disabled}\n  rollback: {mode: automatic}",
    );
    await p.getByRole("button", { name: "Add Project" }).click();
    await p.getByPlaceholder(/my-app/).fill(join(data, "bad"));
    await p.getByLabel("Name", { exact: true }).fill("Invalid project");
    await p.getByRole("button", { name: "Save" }).click();
    await expect(p.getByText(/aktifkan backup/)).toBeVisible();
    await expect(
      p.getByRole("button", { name: "Run", exact: true }),
    ).toBeDisabled();
  } finally {
    await close();
  }
});
test("Smart Setup detects templates, validates and reopens visual edits", async () => {
  test.setTimeout(180000);
  const { page: p, close } = await start();
  try {
    for (const [kind, files] of Object.entries({
      Go: { "go.mod": "module demo\n\ngo 1.22\n" },
      Laravel: { artisan: "", "composer.json": '{"require":{"php":"^8.2"}}' },
      Bun: { "bun.lock": "", "package.json": "{}" },
      "Node.js": {
        "package.json":
          '{"engines":{"node":">=18"},"scripts":{"build":"echo ok"}}',
      },
      Custom: {},
    })) {
      const path = join(data, kind);
      mkdirSync(path);
      for (const [name, raw] of Object.entries(files))
        writeFileSync(join(path, name), raw as string);
      await p.locator(".nav").filter({ hasText: "Projects" }).click();
      await p.getByRole("button", { name: "Add Project" }).click();
      await p.getByPlaceholder(/my-app/).fill(path);
      await expect(p.getByLabel("Template")).toHaveValue(kind);
      await p.getByRole("button", { name: "Add step" }).click();
      await p
        .getByLabel("Step name", { exact: true })
        .last()
        .fill("Check output");
      await p.getByLabel("Step name", { exact: true }).last().blur();
      await p.getByTitle("Move up").last().click();
      await p.getByRole("button", { name: "YAML", exact: true }).click();
      await expect(p.getByLabel("Workflow YAML")).toHaveValue(/Check output/);
      await p.getByRole("button", { name: "Save", exact: true }).click();
      await expect(
        p.getByRole("button", { name: "Pending Setup" }),
      ).toBeVisible({ timeout: 30000 });
      await p.getByRole("button", { name: "Edit workflow" }).click();
      await expect(
        p.getByLabel("Step name", { exact: true }).last(),
      ).not.toHaveValue("Check output");
      await p.getByRole("button", { name: "Cancel" }).click();
    }
  } finally {
    await close();
  }
});
