import { stringify } from "yaml";
export const tools: Record<string, string[]> = {
  Go: ["go"],
  Laravel: ["php", "composer"],
  Bun: ["bun"],
  "Node.js": ["node"],
  Custom: [],
};
export function workflow(
  kind: string,
  info: Record<string, any>,
  name: string,
) {
  const steps: any[] = [];
  const run = (name: string, run: string, remote = false) =>
    steps.push({ name, run, ...(remote ? { "runs-on": "remote" } : {}) });
  const env: Record<string, string> = {};
  let source = ".";
  if (kind === "Go") {
    Object.assign(env, { GOOS: "linux", GOARCH: "amd64", CGO_ENABLED: "0" });
    source = "dist";
    run("Build Linux binary", "go build -trimpath -o dist/app " + info.go);
  } else if (kind === "Laravel") {
    run("Check dependencies", "composer validate --no-check-publish");
  } else if (kind === "Custom") {
    run("Prepare files", 'Write-Output "Ready"');
  } else {
    const bun = kind === "Bun";
    run(
      "Install dependencies",
      bun
        ? "bun install" + (info.bunLock ? " --frozen-lockfile" : "")
        : info.npmLock
          ? "npm ci"
          : "npm install",
    );
    if (info.build) run("Build", bun ? "bun run build" : "npm run build");
  }
  steps.push({
    name: "Sync files",
    uses: "sync",
    with: {
      source,
      mode: "update",
      "on-conflict": "fail",
      exclude: [
        "**/.env*",
        "**/.git/**",
        "**/.deploy/**",
        "**/node_modules/**",
        "**/vendor/**",
        "**/storage/**",
        "**/*.pem",
        "**/*.key",
        "**/.npmrc",
        "**/auth.json",
      ],
    },
  });
  if (kind === "Go") run("Make executable", "chmod +x app", true);
  if (kind === "Laravel")
    run(
      "Install production dependencies",
      "composer install --no-dev --no-interaction --optimize-autoloader && php artisan config:cache",
      true,
    );
  if (kind === "Node.js")
    run(
      "Install production dependencies",
      info.npmLock ? "npm ci --omit=dev" : "npm install --omit=dev",
      true,
    );
  if (kind === "Bun")
    run("Install production dependencies", "bun install --production", true);
  return stringify({
    name: "Deploy " + name,
    environment: "production",
    on: { manual: true },
    runtime: Object.fromEntries(tools[kind].map((k) => [k, ""])),
    env,
    deployment: { strategy: "direct", backup: { mode: "incremental" } },
    steps,
  });
}
