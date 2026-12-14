<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, nextTick } from "vue";
import { parse } from "yaml";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  PanelsTopLeft,
  FolderGit2,
  History,
  Server,
  Box,
  KeyRound,
  Plus,
  Search,
  ChevronRight,
  RefreshCw,
  X,
  Check,
  CircleCheck,
  Play,
  Terminal,
  FolderOpen,
  ArrowUpRight,
  Activity,
  GitBranch,
  Clock3,
  Download,
  FileCode2,
  ArrowLeft,
  Trash2,
  Settings2,
  Ellipsis,
  Globe,
  Eye,
  HardDrive,
} from "lucide-vue-next";
import Maintenance from "./Maintenance.vue";
import Setup from "./Setup.vue";
const setupOpen = ref(false),
  editingProject = ref<any>(),
  editingWorkflow = ref<any>();
function setup(p?: any, w?: any) {
  editingProject.value = p;
  editingWorkflow.value = w;
  setupOpen.value = true;
}
async function configured(id: string, rid?: number) {
  setupOpen.value = false;
  await refresh();
  if (rid) show(rid);
  else go("Project", id);
}
import logo from "../logo.svg";
type Row = Record<string, any>;
const nav = [
  ["Overview", PanelsTopLeft],
  ["Projects", FolderGit2],
  ["Run history", History],
  ["Servers", Server],
  ["Runtimes", Box],
  ["Secrets & variables", KeyRound],
  ["Settings", Settings2],
] as const;
const state = ref<Row>({ items: [], runs: [] }),
  page = ref("Overview"),
  project = ref(""),
  runId = ref(0),
  modal = ref(""),
  form = ref<Row>({}),
  notice = ref(""),
  error = ref(""),
  busy = ref(false),
  filter = ref(""),
  tab = ref("Workflows"),
  auto = ref(true),
  level = ref("All"),
  lines = ref<Row[]>([]),
  terminal = ref<HTMLElement>(),
  chosen = ref(""),
  snapshot = ref(""),
  found = ref<Row[]>([]),
  query = ref(""),
  time = ref(Date.now());
const items = (kind: string): Row[] =>
  state.value.items.filter((v: Row) => v.kind === kind);
const projects = computed(() => items("project")),
  active = computed(() => projects.value.find((p) => p.id === project.value)),
  workflows = computed(() =>
    items("workflow").filter((w) => w.project === project.value && !w.missing),
  ),
  runs = computed<Row[]>(() => state.value.runs),
  current = computed(() => runs.value.find((r) => r.id === runId.value)),
  envs = computed(() =>
    items("env").filter((x) => x.project === project.value),
  ),
  running = [
    "Running",
    "Preparing",
    "Pending",
    "Checking",
    "Queued",
    "Restoring",
  ];
const stats = computed(
  () =>
    [
      ["Projects", projects.value.length, FolderGit2],
      [
        "Workflows",
        items("workflow").filter((x) => !x.missing).length,
        GitBranch,
      ],
      [
        "Running",
        runs.value.filter((r) => running.includes(r.status)).length,
        Activity,
      ],
      [
        "Failed",
        runs.value.filter((r) => r.status === "Failed").length,
        Clock3,
      ],
    ] as const,
);
const collection = computed(() => {
  let map: Record<string, Row[]> = {
    Projects: projects.value,
    Servers: items("server"),
    Runtimes: items("runtime"),
    "Secrets & variables": [...items("secret"), ...items("variable")],
    Project: envs.value,
  };
  return (map[page.value] || []).filter((x) => match(x.name));
});
const kinds: Row = {
  Overview: "project",
  Projects: "project",
  Servers: "server",
  Runtimes: "runtime",
  "Secrets & variables": "secret",
  Project: "env",
};
const names: Row = {
  project: "Project",
  server: "Server",
  runtime: "Runtime",
  secret: "Secret",
  variable: "Variable",
  env: "Environment",
  download: "Runtime",
  remove: "Item",
};
const sample = ref(""),
  kind = computed(() => kinds[page.value]);
const byId = (id: string) =>
  state.value.items.find((i: Row) => i.id === id)?.name || "—";
const match = (s: string) =>
  s.toLowerCase().includes(query.value.toLowerCase());
const history = computed(() =>
  runs.value
    .filter(
      (r) =>
        (page.value !== "Project" || r.pid === project.value) &&
        match(
          [
            r.project,
            r.name,
            r.status,
            r.branch,
            r.commit,
            r.expected,
            r.subject,
          ].join(" "),
        ),
    )
    .slice(0, page.value === "Overview" ? 6 : 300),
);
const groups = computed(() => [...new Set(lines.value.map((l) => l.step))]);
const steps = computed(() =>
  lines.value
    .filter((l) => l.line === "Started")
    .map((l) => {
      const end = lines.value.find(
        (x) =>
          x.id > l.id &&
          x.step === l.step &&
          ["Completed", "Skipped"].includes(x.line),
      );
      const live = running.includes(current.value?.status);
      return {
        name: l.step,
        status:
          end?.line === "Skipped"
            ? "Skipped"
            : end
              ? "Success"
              : live
                ? "Running"
                : current.value?.status || "Stopped",
        seconds: Math.max(
          0,
          ((end?.t ?? (live ? time.value : lines.value.at(-1)?.t)) - l.t) /
            1000,
        ).toFixed(1),
      };
    }),
);
const visible = computed(() =>
  lines.value.filter(
    (x) =>
      (!chosen.value || x.step === chosen.value) &&
      (level.value === "All" ||
        (x.step + " " + x.line)
          .toLowerCase()
          .includes(level.value.toLowerCase())) &&
      x.line.toLowerCase().includes(filter.value.toLowerCase()),
  ),
);
const api = (op: string, a: Row = {}) =>
  invoke<any>("api", { a: { ...a, op } });
let timer: number,
  loading = false;
async function refresh() {
  if (loading) return;
  loading = true;
  try {
    state.value = await api("state");
    time.value = Date.now();
    const id = runId.value;
    if (id) {
      const batch = await api("logs", {
        id,
        after: lines.value.at(-1)?.id || 0,
      });
      if (id === runId.value && batch.length) {
        lines.value.push(...batch);
        await nextTick();
        if (auto.value && terminal.value)
          terminal.value.scrollTop = terminal.value.scrollHeight;
      }
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    loading = false;
  }
}
let stopRunListener: (() => void) | undefined;
onMounted(() => {
  if ("__TAURI_INTERNALS__" in window) {
    listen<number>("open-run", (event) => show(event.payload))
      .then((stop) => {
        stopRunListener = stop;
      })
      .catch(() => {});
  }
  refresh();
  timer = window.setInterval(refresh, 1000);
});
onUnmounted(() => {
  clearInterval(timer);
  stopRunListener?.();
});
function go(name: string, id = "") {
  page.value = name;
  project.value = id;
  tab.value = "Workflows";
  runId.value = 0;
  query.value = "";
  error.value = "";
  notice.value = "";
  modal.value = "";
}
function show(id: number) {
  go("Run");
  runId.value = id;
  lines.value = [];
  level.value = "All";
  filter.value = "";
  chosen.value = "";
  refresh();
}
const presets = [10, 30, 60, 300];
const gitTriggers = computed(() => {
  const entries = new Map<string, number>();
  if (active.value?.source === "Git Remote") {
    for (const w of workflows.value) {
      if (w.error) continue;
      try {
        const git = parse(w.raw, { maxAliasCount: 20 })?.on?.git;
        if (
          git &&
          (!git.branches?.length ||
            git.branches.includes(active.value.branch || "HEAD"))
        )
          entries.set(
            w.id,
            Number(String(git.interval || "60").replace(/s$/, "")),
          );
      } catch {
        continue;
      }
    }
  }
  return entries;
});
function intervalLabel(n: number) {
  return n % 60 ? n + "s" : n / 60 + " min";
}
function edit(k: string, item?: Row) {
  if (k === "project") return setup(item);
  error.value = "";
  notice.value = "";
  modal.value = k;
  form.value = item
    ? JSON.parse(JSON.stringify(item))
    : {
        kind: k,
        name: "",
        source: "Local Folder",
        branch: "",
        scope: "global",
        allowed: [],
        project: k === "env" ? project.value : undefined,
        port: "22",
      };
  if (k === "pollInterval" && item) {
    form.value.choice =
      item.pollSeconds == null
        ? "yaml"
        : presets.includes(item.pollSeconds)
          ? String(item.pollSeconds)
          : "custom";
    form.value.seconds = item.pollSeconds ?? gitTriggers.value.get(item.id);
  }
  if (k === "download") form.value.name = "go";
}
async function pick(field: string, folder = false) {
  const val = await open({ directory: folder, multiple: false });
  if (val) {
    form.value[field] = val;
    if (folder && !form.value.name) form.value.name = val.split(/[\\/]/).pop();
  }
}
async function act(op: string, args: Row = {}) {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  notice.value = "";
  try {
    const result = await api(op, args);
    await refresh();
    if (op === "snapshot") {
      snapshot.value = result;
      modal.value = "snapshot";
      return;
    }
    if (op === "detect") {
      found.value = result;
      modal.value = "detect";
      return;
    }
    if (op === "example" || (op === "save" && form.value.kind === "project")) {
      go("Project", result);
      return;
    }
    if (["queue", "redeploy", "preview"].includes(op)) {
      show(result);
      return;
    }
    if (op === "remove" && args.key === project.value) go("Projects");
    modal.value = "";
    notice.value =
      op === "test"
        ? "SSH connection successful"
        : op === "scan"
          ? "Workflows refreshed"
          : "Changes saved";
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
function submit() {
  const v = form.value;
  const op = modal.value;
  if (op === "pollInterval")
    return act(op, {
      key: v.id,
      seconds:
        v.choice === "yaml"
          ? null
          : v.choice === "custom"
            ? v.seconds
            : Number(v.choice),
    });
  if (op === "remove") return act(op, { key: v.id });
  if (op === "download") return act(op, v);
  if (v.scope === "global" && ["secret", "variable"].includes(v.kind))
    delete v.project;
  const item = { ...v };
  delete v.sessionPassword;
  return act("save", { item });
}
const gitCommands = computed(() =>
  lines.value.filter((l) => l.step === "Git" && l.line.startsWith("git ")),
);
async function copyCommit(sha: string) {
  try {
    await navigator.clipboard.writeText(sha);
    notice.value = "Commit SHA copied";
  } catch {
    error.value = "Select the commit SHA and press Ctrl+C to copy.";
  }
}
function download() {
  const r = current.value;
  const header = [
    r?.branch && "Git ref: " + r.branch,
    r?.commit
      ? "Commit: " + r.commit
      : r?.expected && "Expected commit: " + r.expected,
    r?.subject && "Subject: " + r.subject,
    r?.old && "Snapshot from run #" + r.old,
  ]
    .filter(Boolean)
    .join("\n");
  const url = URL.createObjectURL(
    new Blob(
      [
        header ? header + "\n\n" : "",
        lines.value
          .map(
            (x) => new Date(x.t).toISOString() + " [" + x.step + "] " + x.line,
          )
          .join("\n"),
      ],
      { type: "text/plain" },
    ),
  );
  const a = document.createElement("a");
  a.href = url;
  a.download = "run-" + runId.value + ".log";
  a.click();
  URL.revokeObjectURL(url);
}
function duration(r: Row) {
  const end =
    r.finished || (running.includes(r.status) ? time.value / 1000 : 0);
  return end ? Math.max(0, Math.floor(end - r.created)) + "s" : "—";
}
const tone = (v: string) =>
  v === "Success"
    ? "good"
    : v === "Failed" || v === "Interrupted"
      ? "bad"
      : running.includes(v)
        ? "live"
        : "";
</script>
<template>
  <aside>
    <div class="brand"><img :src="logo" /> Deploy Runner</div>
    <template v-for="([label, icon], i) in nav" :key="label">
      <div v-if="i === 0 || i === 3" class="caption">
        {{ i ? "Configuration" : "Workspace" }}
      </div>
      <button
        class="nav"
        :class="{
          active:
            page === label ||
            (page === 'Project' && i === 1) ||
            (page === 'Run' && i === 2),
        }"
        @click="go(label)"
      >
        <component :is="icon" />{{ label
        }}<span v-if="i === 1" class="count">{{ projects.length }}</span>
      </button>
    </template>
    <div class="bottom">
      <div class="agent">
        <i :class="{ online: state.online }"></i>
        <div>
          <b>{{
            state.online ? "Runner online" : "Runner offline"
          }}</b><small>{{
            state.service ? "Windows Service" : "Desktop mode"
          }}</small>
        </div>
      </div>
      <div class="foot">
        Deploy Runner <span>v{{ state.version }}</span>
      </div>
    </div>
  </aside>
  <main>
    <header>
      <button @click="go('Overview')" class="plain">Workspace</button
      ><ChevronRight />
      <button
        v-if="page === 'Run' || page === 'Project'"
        class="plain"
        @click="go(page === 'Run' ? 'Run history' : 'Projects')"
      >
        {{ page === "Run" ? "Run history" : "Projects" }}
        <ChevronRight /></button
      ><b>{{ active?.name || (runId ? "Run #" + runId : page) }}</b>
      <div class="spacer" />
      <button class="plain" title="Refresh" @click="refresh">
        <RefreshCw />
      </button>
      <div class="avatar">DR</div>
    </header>
    <section>
      <div class="heading">
        <div>
          <h1>{{ active?.name || current?.name || page }}</h1>
          <p>
            {{
              active?.path ||
              (current
                ? "#" +
                  current.id +
                  " · " +
                  current.project +
                  " · " +
                  current.trigger +
                  " · " +
                  new Date(current.created * 1000).toLocaleString()
                : (
                    {
                      Overview: "Monitor your local projects and deployments.",
                      Projects: "Manage project folders and workflow sources.",
                      Servers: "SSH connections shared across your projects.",
                      Runtimes: "Manage tools available to the runner.",
                      "Secrets & variables":
                        "Control which projects can access each value.",
                      "Run history": "Inspect workflow runs and their logs.",
                      Settings: "Local runner and storage information.",
                    } as Row
                  )[page])
            }}
          </p>
        </div>
        <div class="actions">
          <button v-if="active" @click="edit('project', active)">
            <Settings2 /> Settings
          </button>
          <button v-if="page === 'Runtimes'" @click="act('detect')">
            Auto detect</button
          ><button v-if="page === 'Runtimes'" @click="edit('download')">
            <Download /> Download
          </button>
          <button v-if="kind === 'secret'" @click="edit('variable')">
            Add Variable
          </button>
          <button
            v-if="kind && (!active || tab === 'Environments')"
            class="primary"
            @click="edit(kind)"
          >
            <Plus /> Add {{ names[kind] }}
          </button>
          <button
            v-if="active && tab === 'Workflows'"
            @click="act('scan', { key: project })"
          >
            <RefreshCw /> Rescan
          </button>
        </div>
      </div>
      <div
        class="flash"
        v-if="!modal && (error || notice)"
        :class="{ bad: error }"
      >
        {{ error || notice
        }}<button class="plain" @click="notice = error = ''"><X /></button>
      </div>
      <Maintenance :state="state" :show="page === 'Settings'" />
      <div class="metrics" v-if="page === 'Overview'">
        <div v-for="[name, num, icon] in stats">
          <span><component :is="icon" />{{ name }}</span
          ><strong>{{ num }}</strong>
        </div>
      </div>
      <div class="welcome" v-if="!projects.length && page === 'Overview'">
        <div class="intro">
          <h2>Start with a project</h2>
          <p>
            Choose a local folder to discover YAML workflows in
            <code>.deploy/workflows/</code>.
          </p>
          <div class="actions">
            <button class="primary" @click="edit('project')">
              <FolderOpen /> Choose folder</button
            ><button @click="act('example')" :disabled="busy">
              Try example <ArrowUpRight />
            </button>
          </div>
        </div>
        <svg class="art" viewBox="0 0 400 220" fill="none">
          <defs>
            <pattern
              id="dots"
              width="17"
              height="17"
              patternUnits="userSpaceOnUse"
            >
              <circle cx="2" cy="2" r="1" fill="#c7dacf" />
            </pattern>
          </defs>
          <rect width="400" height="220" fill="url(#dots)" />
          <g stroke="#78a68e" stroke-width="1.8" stroke-dasharray="5 4">
            <path
              d="M65 128l95 55 170-98M65 128l164-95 103 59M125 159l135-78 69 39"
            />
          </g>
          <g
            v-for="([x, y], i) in [
              [83, 109],
              [201, 112],
              [316, 74],
            ]"
            :transform="'translate(' + x + ' ' + y + ')'"
            stroke="#256c51"
            stroke-width="1.7"
            stroke-linejoin="round"
          >
            <path d="M-47 13L0 40 47 13 47 23 0 51 -47 23Z" fill="#d9eddd" />
            <path
              d="M-47 -7L0 20 47 -7 47 14 0 41 -47 14Z"
              :fill="i === 1 ? '#186347' : '#addec0'"
            />
            <path d="M0 20V41M0 42V50" />
            <path
              d="M-47 -7L0 -34 47 -7 0 20Z"
              :fill="i === 1 ? '#57b987' : '#f8fff3'"
            />
            <path
              v-if="i === 1"
              d="M-10 -16L15 -8 -7 3Z"
              fill="#fff"
              stroke="white"
            />
            <path
              v-else-if="i === 0"
              d="M-21 -5L-4 -15 5 -10 14 -13 24 -7 2 6Z"
              fill="#8cc9a7"
            />
            <path v-else d="M-14 -7L-2 0 16 -13" stroke-width="4" />
            <circle cx="-34" cy="11" r="2" fill="white" stroke="none" />
          </g>
        </svg>
      </div>
      <div v-if="active" class="tabs">
        <button
          v-for="t in ['Workflows', 'Environments', 'Runs']"
          :class="{ selected: t === tab }"
          @click="tab = t"
        >
          {{ t }}
        </button>
      </div>
      <template
        v-if="
          page === 'Overview' ||
          page === 'Run history' ||
          (active && tab === 'Runs')
        "
      >
        <div class="bar">
          <h3>{{ page === "Overview" ? "Recent runs" : "Runs" }}</h3>
          <button
            v-if="page === 'Overview'"
            class="plain"
            @click="go('Run history')"
          >
            View all <ChevronRight /></button
          ><input
            v-else
            v-model="query"
            placeholder="Search runs, branch or SHA"
          />
        </div>
        <div class="box">
          <div class="row labels">
            <span>Workflow</span><span>Status</span><span>Duration</span
            ><span>Started</span>
          </div>
          <button class="row" v-for="r in history" @click="show(r.id)">
            <span
              ><b>{{ r.name }}</b
              ><small>#{{ r.id }} · {{ r.project }} · {{ r.trigger }}</small
              ><small v-if="r.branch || r.subject" class="git-title">{{
                [r.branch, r.subject].filter(Boolean).join(" · ")
              }}</small>
              <code v-if="r.commit || r.expected" class="git-sha">{{
                r.commit || "Expected " + r.expected
              }}</code></span
            ><span
              ><em :class="tone(r.status)">{{ r.status }}</em></span
            ><span>{{ duration(r) }}</span
            ><span>{{
              new Date(r.created * 1000).toLocaleString("en-GB", {
                day: "numeric",
                month: "short",
                hour: "2-digit",
                minute: "2-digit",
              })
            }}</span>
          </button>
          <div v-if="!history.length" class="empty">
            <History /><b>{{ query ? "No matching runs" : "No runs yet" }}</b>
            <p>
              {{
                query
                  ? "Try a different search."
                  : "Your workflow runs will appear here."
              }}
            </p>
          </div>
        </div>
      </template>
      <template v-else-if="active && tab === 'Workflows'"
        ><div v-for="w in workflows" class="box block">
          <div class="bar">
            <FileCode2 />
            <div>
              <h3>{{ w.name }}</h3>
              <small>{{ w.file }} · {{ w.count || 0 }} steps</small>
            </div>
            <div class="spacer" />
            <button @click="setup(active, w)">
              {{ w.needsSetup ? "Review workflow" : "Edit workflow" }}
            </button>
            <button
              v-if="w.scripted"
              :disabled="!!w.error || w.needsSetup || busy"
              @click="act('preview', { key: w.id })"
              title="Run local build steps and package only. Skip publish."
            >
              Build only</button
            ><button
              class="primary"
              :disabled="!!w.error || w.needsSetup || busy"
              @click="act('queue', { key: w.id })"
            >
              <Play /> Run
            </button>
          </div>
          <p v-if="w.needsSetup && !w.error">
            Review and save this workflow to enable deployments.
          </p>
          <div v-else-if="!w.error" class="approval-row">
            <div>
              <strong>Require approval before deploy</strong>
              <small>{{
                w.requireApproval
                  ? "Each new deployment waits for you to approve it."
                  : "New deployments start automatically when triggered."
              }}</small>
            </div>
            <button
              type="button"
              role="switch"
              class="approval-switch"
              aria-label="Require approval before deploy"
              :aria-checked="w.requireApproval"
              :disabled="busy"
              @click="
                act('setApproval', { key: w.id, required: !w.requireApproval })
              "
            >
              <span>{{ w.requireApproval ? "On" : "Off" }}</span>
              <span class="track" aria-hidden="true"></span>
            </button>
          </div>
          <div v-if="gitTriggers.has(w.id)" class="bar">
            <button @click="edit('pollInterval', w)">
              <RefreshCw /> Check interval ·
              {{ intervalLabel(w.pollSeconds ?? gitTriggers.get(w.id)) }}
            </button>
            <small
              >{{ active.branch || "HEAD" }} ·
              {{ w.pollSeconds == null ? "From YAML" : "Local setting" }}</small
            >
          </div>
          <p v-if="w.error" class="bad">{{ w.error }}</p>
          <details>
            <summary>Workflow YAML</summary>
            <pre>{{ w.raw }}</pre>
          </details>
        </div>
        <div class="box empty" v-if="!workflows.length">
          <FileCode2 /><b>No workflows found</b>
          <p>Open Settings to create a workflow from a template.</p>
        </div></template
      >
      <template v-else-if="current"
        ><div class="actions runbar">
          <em :class="tone(current.status)">{{ current.status }}</em><code>{{
            current.environment
          }}</code
          ><span>{{ duration(current) }}</span>
          <div class="spacer" />
          <button v-if="current.hash" @click="act('snapshot', { id: runId })">
            Snapshot
          </button>
          <button
            v-if="current.status === 'Awaiting Approval'"
            class="primary"
            @click="act('approve', { id: runId })"
          >
            Approve
          </button>
          <button
            v-if="current.status === 'Waiting for Runtime'"
            @click="act('resume', { id: runId })"
          >
            Resume
          </button>
          <button
            v-if="current.status === 'Rollback Available'"
            @click="act('rollback', { id: runId })"
          >
            Rollback
          </button>
          <button
            v-if="
              [...running, 'Waiting for Runtime', 'Awaiting Approval'].includes(
                current.status,
              )
            "
            @click="act('cancel', { id: runId })"
          >
            Cancel
          </button>
          <button
            v-else-if="current.hash && current.trigger !== 'Build only'"
            @click="act('redeploy', { id: runId })"
          >
            <RefreshCw /> Redeploy as New
          </button>
        </div>
        <section
          class="box git-info"
          v-if="
            current.commit ||
            current.expected ||
            current.branch ||
            gitCommands.length
          "
        >
          <div>
            <b>Git</b> {{ current.branch }}
            <span v-if="current.old">
              · Snapshot from run #{{ current.old }}</span
            >
          </div>
          <div v-if="current.subject">{{ current.subject }}</div>
          <div class="git-ref" v-if="current.commit || current.expected">
            {{ current.commit ? "Commit" : "Expected commit" }}
            <code class="git-sha">{{
              current.commit || current.expected
            }}</code>
            <button @click="copyCommit(current.commit || current.expected)">
              Copy SHA
            </button>
          </div>
          <details v-if="gitCommands.length">
            <summary>Git commands ({{ gitCommands.length }})</summary>
            <code v-for="line in gitCommands" :key="line.id">{{
              line.line
            }}</code>
          </details>
        </section>
        <div class="box step-list" v-if="steps.length">
          <button
            v-for="step in steps"
            :key="step.name"
            @click="chosen = chosen === step.name ? '' : step.name"
            :class="{ picked: chosen === step.name }"
          >
            <CircleCheck v-if="step.status === 'Success'" /><Activity v-else />
            {{ step.name }}<span class="spacer" /><small
              >{{ step.status }} · {{ step.seconds }}s</small
            >
          </button>
        </div>
        <div class="box log">
          <div class="bar">
            <select v-model="chosen">
              <option value="">All steps</option>
              <option v-for="g in groups">{{ g }}</option></select
            ><input placeholder="Filter logs" v-model="filter" /><select
              v-model="level"
            >
              <option>All</option>
              <option>Error</option>
              <option>Warning</option></select
            ><label><input type="checkbox" v-model="auto" /> Follow</label
            ><button @click="download"><Download /> Export</button>
          </div>
          <div class="console" ref="terminal">
            <div v-for="l in visible" :key="l.id">
              <time>{{ new Date(l.t).toLocaleTimeString("en-GB") }}</time>
              <strong>{{ l.step }}</strong> {{ l.line }}
            </div>
            <span v-if="!visible.length">No output</span>
          </div>
        </div></template
      >
      <template v-else-if="kind">
        <div class="bar">
          <h3>
            {{ active ? "Environments" : page }} ({{ collection.length }})
          </h3>
          <input v-model="query" placeholder="Search by name" />
        </div>
        <div class="box">
          <div class="entry" v-for="v in collection">
            <button
              class="plain title"
              @click="
                v.kind === 'project' ? go('Project', v.id) : edit(v.kind, v)
              "
            >
              <component
                :is="
                  v.kind === 'project'
                    ? FolderGit2
                    : v.kind === 'runtime'
                      ? Box
                      : v.kind === 'server'
                        ? Server
                        : v.kind === 'env'
                          ? Globe
                          : KeyRound
                "
              /><span
                ><b>{{ v.name }} {{ v.version }}</b
                ><small>{{ v.path || v.host || v.scope }}</small></span
              ></button
            ><em>{{
              (v.kind === "project" ? v.source : "") ||
              (v.savedPassword ? "Encrypted password" : "") ||
              byId(v.server).replace("—", "") ||
              v.kind
            }}</em
            ><button
              v-if="v.kind === 'server'"
              @click="act('test', { key: v.id })"
            >
              Test SSH</button
            ><button class="plain" title="Edit" @click="edit(v.kind, v)">
              <Settings2 /></button
            ><button class="plain" title="Remove" @click="edit('remove', v)">
              <Trash2 />
            </button>
          </div>
          <div v-if="!collection.length" class="empty">
            <Box /><b>No items to show</b>
            <p>
              {{
                query
                  ? "Try a different search."
                  : "Use Add " + names[kind] + " to get started."
              }}
            </p>
          </div>
        </div></template
      >
    </section>
  </main>

  <Setup
    v-if="setupOpen"
    :project="editingProject"
    :existing="editingWorkflow"
    :items="state.items"
    @close="setupOpen = false"
    @done="configured"
    @server="edit('server')"
    @download="
      (n: string) => {
        edit('download');
        form.name = n;
      }
    "
  />
  <div v-if="modal" class="overlay" @mousedown.self="!busy && (modal = '')">
    <form class="box dialog" @submit.prevent="submit">
      <div class="bar">
        <h2>
          {{
            (
              {
                remove: "Remove " + form.name + "?",
                pollInterval: "Git check interval",
                detect: "Detected runtimes",
                download: "Download runtime",
                snapshot: "Snapshot YAML",
              } as Row
            )[modal] || (form.id ? "Edit " : "Add ") + names[modal]
          }}
        </h2>
        <button
          type="button"
          class="plain"
          aria-label="Close"
          @click="modal = ''"
        >
          <X />
        </button>
      </div>
      <pre v-if="modal === 'snapshot'">{{ snapshot }}</pre>
      <template v-else-if="modal === 'detect'"
        ><button
          type="button"
          class="bar"
          v-for="x in found"
          @click="edit('runtime', x)"
        >
          {{ x.name }} {{ x.version }} <small>{{ x.path }}</small><Plus />
        </button>
        <p v-if="!found.length">No runtimes found on PATH.</p></template
      >
      <p v-else-if="modal === 'remove'">
        This removes the saved configuration. Source files stay on disk.
      </p>
      <template v-else-if="modal === 'pollInterval'">
        <p>{{ form.name }} · {{ active?.branch || "HEAD" }}</p>
        <label
          >Check interval
          <select v-model="form.choice">
            <option value="yaml">
              Follow YAML ({{ intervalLabel(gitTriggers.get(form.id) ?? 60) }})
            </option>
            <option v-for="n in presets" :key="n" :value="String(n)">
              {{ intervalLabel(n) }}
            </option>
            <option value="custom">Custom</option>
          </select>
        </label>
        <label v-if="form.choice === 'custom'"
          >Seconds (1–86400)
          <input
            type="number"
            v-model.number="form.seconds"
            required
            min="1"
            max="86400"
            step="1"
          />
        </label>
        <p>
          This runner checks for new commits while it is online. Saving here
          keeps your workflow file and approval setting unchanged.
        </p>
      </template>
      <template v-else>
        <label v-if="modal !== 'download'"
          >Name<input
            required
            v-model="form.name"
            :placeholder="modal === 'runtime' ? 'go, bun, php…' : ''"
        /></label>
        <template v-if="modal === 'server'"
          ><label>Host<input required v-model="form.host" /></label
          ><label>SSH port<input required v-model="form.port" /></label
          ><label>Username<input required v-model="form.user" /></label
          ><label
            >SSH password · encrypted on this device
            <input
              type="password"
              autocomplete="new-password"
              v-model="form.sessionPassword"
              :placeholder="
                form.savedPassword
                  ? 'Leave blank to keep saved password'
                  : 'Leave blank to use an SSH key'
              " /></label
          ><label v-if="form.savedPassword"
            ><input type="checkbox" v-model="form.forget" /> Remove saved
            password</label
          ><label v-for="k in ['key', 'known']"
            >{{ k === "key" ? "Private key path" : "Known hosts file" }}
            <div class="actions">
              <input v-model="form[k]" /><button type="button" @click="pick(k)">
                Browse
              </button>
            </div></label
          ></template
        >
        <template v-if="modal === 'env'"
          ><label
            >Server<select required v-model="form.server">
              <option v-for="v in items('server')" :value="v.id">
                {{ v.name }}
              </option>
            </select></label
          >
          <p v-if="!items('server').length">Add a server in Servers first.</p>
          <label
            >Deployment path<input
              required
              placeholder="/var/www/app"
              v-model="form.path" /></label
        ></template>
        <template v-if="modal === 'runtime' || modal === 'download'"
          ><label v-if="modal === 'download'"
            >Runtime<select v-model="form.name">
              <option>go</option>
              <option>bun</option>
              <option>php</option>
            </select></label
          ><label
            >Version<input required placeholder="1.24.3" v-model="form.version"
          /></label>
          <label v-if="modal === 'download'"
            >Official SHA-256 checksum<input
              required
              minlength="64"
              maxlength="64"
              v-model="form.sha256" /></label
          ><template v-else
            ><label
              >Executable
              <div class="actions">
                <input required v-model="form.path" /><button
                  type="button"
                  @click="pick('path')"
                >
                  Browse
                </button>
              </div></label
            ><label
              ><input type="checkbox" v-model="form.default" /> Global
              default</label
            ></template
          ></template
        >
        <template v-if="['secret', 'variable'].includes(modal)"
          ><label
            >Value<input
              :type="modal === 'secret' ? 'password' : 'text'"
              autocomplete="off"
              v-model="form.value"
              required
          /></label>
          <label
            >Scope<select v-model="form.scope">
              <option>global</option>
              <option>project</option>
              <option>environment</option>
            </select></label
          >
          <template v-if="form.scope === 'global'"
            ><label
              ><input type="checkbox" v-model="form.all" /> All projects</label
            ><template v-if="!form.all"
              ><label v-for="p in projects"
                ><input type="checkbox" :value="p.id" v-model="form.allowed" />
                {{ p.name }}</label
              ></template
            ></template
          >
          <template v-else
            ><label
              >Project<select required v-model="form.project">
                <option v-for="p in projects" :value="p.id">
                  {{ p.name }}
                </option>
              </select></label
            ><label v-if="form.scope === 'environment'"
              >Environment<select required v-model="form.environment">
                <option
                  v-for="e in items('env').filter(
                    (x) => x.project === form.project,
                  )"
                >
                  {{ e.name }}
                </option>
              </select></label
            ></template
          ></template
        >
      </template>
      <p v-if="error" class="bad">{{ error }}</p>
      <div class="actions end" v-if="!['detect', 'snapshot'].includes(modal)">
        <button type="button" @click="modal = ''">Cancel</button
        ><button class="primary" :disabled="busy">
          {{
            busy
              ? "Working…"
              : modal === "download"
                ? "Download"
                : modal === "remove"
                  ? "Remove"
                  : "Save"
          }}
        </button>
      </div>
    </form>
  </div>
</template>
