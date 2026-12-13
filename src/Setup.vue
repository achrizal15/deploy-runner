<script setup lang="ts">
import { ref, computed, onMounted, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { X, FolderOpen, Check, ArrowUp, RefreshCw } from "lucide-vue-next";
import { parse, parseDocument } from "yaml";
import Editor from "./Editor.vue";
import { tools, workflow } from "./templates";
type Row = Record<string, any>;
const props = defineProps<{ items: Row[]; project?: Row; existing?: Row }>();
const emit = defineEmits(["close", "done", "server", "download"]);
const p = ref<Row>({
  ...props.project,
  kind: "project",
  source: props.project?.source || "Local Folder",
});
const api = (op: string, data: Row = {}) =>
  invoke<any>("api", { a: { op, ...data } });
const info = ref<Row>(),
  kind = ref("Custom"),
  file = ref("production.yml"),
  raw = ref(""),
  original = ref<string | null>(null),
  status = ref(""),
  error = ref(""),
  busy = ref(false),
  res = ref<Row>({}),
  manual = ref(false),
  server = ref(""),
  path = ref(""),
  folder = ref(""),
  dirs = ref<string[]>([]),
  verified = ref(""),
  loaded = ref(""),
  scanning = ref(false);
const spec = computed(() => {
  try {
    return parse(raw.value, { maxAliasCount: 20 }) || {};
  } catch {
    return {};
  }
});
const servers = computed(() => props.items.filter((x) => x.kind === "server"));
const env = computed(() =>
  props.items.find(
    (x) =>
      x.kind === "env" &&
      x.project === p.value.id &&
      x.name === spec.value.environment,
  ),
);
const dest = computed(
  () =>
    spec.value.steps?.find?.((x: any) =>
      x?.with?.destination?.startsWith?.("/"),
    )?.with.destination,
);
const target = computed(() => server.value + "@" + path.value);
const unchangedTarget = computed(
  () => env.value?.server === server.value && env.value?.path === path.value,
);
const dirty = computed(
  () => original.value !== null && raw.value !== original.value,
);
function toggleGit(event: Event) {
  const d = parseDocument(raw.value);
  if (d.errors.length) {
    error.value = d.errors[0].message;
    return;
  }
  if ((event.target as HTMLInputElement).checked)
    d.setIn(["on", "git"], { branches: [p.value.branch], interval: "30s" });
  else d.deleteIn(["on", "git"]);
  raw.value = d.toString({ lineWidth: 0 });
}
let seq = 0;
async function resolve() {
  const n = ++seq;
  scanning.value = true;
  try {
    const out = await api("resolve", {
      path: p.value.path,
      versions: p.value.versions,
      raw: raw.value,
      tools: original.value === null ? tools[kind.value] : [],
    });
    if (n === seq) res.value = out;
  } catch (e) {
    if (n === seq) res.value = { problem: String(e) };
  } finally {
    if (n === seq) scanning.value = false;
  }
}
async function task(fn: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  status.value = "";
  try {
    await fn();
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
function select() {
  const entry = info.value?.files.find((x: Row) => x.file === file.value);
  original.value = entry?.raw ?? null;
  raw.value = original.value ?? workflow(kind.value, info.value!, p.value.name);
  const branch = spec.value.on?.git?.branches?.[0];
  if (!p.value.id && !entry && info.value?.remote) p.value.localYaml = true;
  if (!p.value.id && branch && info.value?.remote) {
    p.value.branch = branch;
    p.value.source = "Git Remote";
    p.value.localYaml = true;
  }
  server.value = env.value?.server || "";
  path.value = env.value?.path || dest.value || "/var/www/" + p.value.name;
  manual.value = false;
  verified.value = "";
  folder.value = "";
  resolve();
}
let timer: number;
function scheduleScan() {
  clearTimeout(timer);
  timer = window.setTimeout(() => {
    if (busy.value) scheduleScan();
    else scan();
  }, 250);
}
function scan() {
  if (!p.value.path || p.value.path === loaded.value) return;
  return task(async () => {
    const pathNow = p.value.path;
    const x = await api("inspect", { path: pathNow });
    if (pathNow !== p.value.path) return;
    const old = props.items.find(
      (i) =>
        i.kind === "project" &&
        i.path.toLowerCase().replaceAll("\\", "/") ===
          p.value.path.toLowerCase().replaceAll("\\", "/"),
    );
    if (old && !p.value.id) p.value = { ...old };
    info.value = x;
    loaded.value = p.value.path;
    if (!p.value.id) {
      p.value.name = p.value.name || x.name;
      p.value.remote = x.remote;
      p.value.branch = x.branch;
      p.value.source = x.remote
        ? "Git Remote"
        : x.git && x.files.length
          ? "Git Local"
          : "Local Folder";
    }
    kind.value = x.template;
    file.value = props.existing?.file || x.files[0]?.file || "production.yml";
    select();
  });
}
onMounted(scan);
async function pick() {
  const dir = await open({ directory: true });
  if (dir) {
    p.value.path = dir;
    await scan();
  }
}
function browse(dir: string, check = false) {
  return task(async () => {
    status.value = "Checking SSH access…";
    const before = target.value;
    if (check) verified.value = "";
    const children = await api("browse", { key: server.value, path: dir });
    if (target.value !== before) return;
    if (check) {
      if (dest.value && path.value !== dest.value)
        throw Error("Workflow requires " + dest.value);
      verified.value = before;
      status.value =
        "SSH connected · Folder readable" +
        (children.includes("releases") ? " · Releases found" : "");
    } else {
      folder.value = dir;
      dirs.value = children;
    }
  });
}
function save(run = false) {
  return task(async () => {
    if (!info.value) {
      throw Error("Select a folder and wait for detection");
    }
    if (loaded.value !== p.value.path)
      throw Error("Scan the selected folder first");
    const write =
      original.value === null ||
      dirty.value ||
      server.value ||
      manual.value ||
      run;
    if (write) await api("validate", { raw: raw.value });
    if (!res.value.selected || dirty.value) await resolve();
    if (
      server.value &&
      (run || !unchangedTarget.value) &&
      target.value !== verified.value
    )
      throw Error("Test the selected server and folder before saving");
    if (run && spec.value.environment && !server.value)
      throw Error("Choose a server");
    if (
      run &&
      p.value.source !== "Local Folder" &&
      (original.value === null || dirty.value) &&
      !(
        p.value.source === "Git Remote" &&
        p.value.localYaml &&
        original.value === null
      )
    )
      throw Error(
        "Save and commit the workflow to the selected branch before running.",
      );

    const id = await api("save", { item: p.value });
    p.value.id = id;
    for (const item of res.value.selected || [])
      if (
        !item.id &&
        !props.items.some((i) => i.kind === "runtime" && i.path === item.path)
      )
        await api("save", { item });
    let rid;
    if (write) {
      const key = await api("writeWorkflow", {
        project: id,
        file: file.value,
        original: original.value,
        raw: raw.value,
        server: server.value,
        path: path.value,
        manual: manual.value || run,
      });
      original.value = raw.value;
      if (run) rid = await api("queue", { key });
    }
    emit("done", id, rid);
  });
}
watch(
  () => servers.value.length,
  (n, old) => {
    if (n > old) server.value = servers.value.at(-1)?.id || "";
  },
);
watch(server, () => {
  folder.value = "";
  verified.value = "";
  status.value = "";
});
watch(path, () => {
  verified.value = "";
  status.value = "";
});
</script>
<template>
  <div class="overlay">
    <form class="box dialog setup" @submit.prevent="save()">
      <div class="bar">
        <h2>Smart Setup</h2>
        <button
          type="button"
          class="plain"
          aria-label="Close"
          @click="emit('close')"
        >
          <X />
        </button>
      </div>
      <label
        >Project folder
        <div class="actions">
          <input
            :readonly="!!p.id"
            v-model="p.path"
            placeholder="C:\projects\my-app"
            @change="scan"
            @input="scheduleScan"
            @keydown.enter.prevent="scan"
          /><button v-if="!p.id" type="button" @click="pick">
            <FolderOpen /> Browse
          </button>
        </div></label
      >
      <label
        >Name<input v-model="p.name" placeholder="Auto detect from folder"
      /></label>
      <template v-if="info">
        <div class="strip">
          <strong>{{ info.template }}</strong
          ><span>{{ info.git ? "Git detected" : "Local files" }}</span
          ><span>{{
            info.files.length
              ? info.files.length +
                " workflow" +
                (info.files.length > 1 ? "s" : "")
              : "New workflow"
          }}</span>
        </div>
        <div class="pair">
          <label
            >Source<select v-model="p.source">
              <option>Local Folder</option>
              <option>Git Local</option>
              <option>Git Remote</option>
            </select></label
          >
          <label v-if="p.source !== 'Local Folder'"
            >Branch<input v-model="p.branch" placeholder="HEAD"
          /></label>
        </div>
        <details>
          <summary>Advanced settings</summary>
          <label v-if="p.source === 'Git Remote'"
            >Repository URL<input v-model="p.remote"
          /></label>
          <label v-if="p.source === 'Git Remote'"
            >Git SSH key path<input v-model="p.gitKey"
          /></label>
          <label v-if="p.source === 'Git Remote'"
            ><input type="checkbox" v-model="p.localYaml" /> Use local YAML if
            absent from branch (manual approval only)</label
          >
          <label
            >Runtime defaults<input
              v-model="p.versions"
              placeholder="go=1.26,bun=1.2"
              @change="resolve"
          /></label>
        </details>
        <label v-if="info.files.length"
          >Existing workflow<select v-model="file" @change="select">
            <option v-for="x in info.files">{{ x.file }}</option>
          </select></label
        >
        <label v-else
          >Template<select v-model="kind" @change="select">
            <option v-for="(_, k) in tools">{{ k }}</option>
          </select></label
        >
        <div class="bar">
          <h3>Runtimes</h3>
          <button type="button" @click="resolve"><RefreshCw /> Detect</button>
        </div>
        <p v-if="scanning">Checking installed tools…</p>
        <p v-else-if="res.problem" class="bad">{{ res.problem }}</p>

        <div v-for="r in res.selected" class="runtime" :title="r.path">
          <Check /> {{ r.name }} {{ r.version }} <small>{{ r.path }}</small>
        </div>
        <p v-if="res.selected && !Object.keys(res.requirements).length">
          No runtime requirements detected.
        </p>
        <p v-for="m in res.missing" class="bad">
          Missing {{ m }}
          <button
            v-if="['go', 'php', 'bun'].includes(m.split(' ')[0])"
            type="button"
            @click="emit('download', m.split(' ')[0])"
          >
            Download
          </button>
        </p>
        <template v-if="spec.environment">
          <div class="bar">
            <h3>Destination · {{ spec.environment }}</h3>
            <button type="button" @click="emit('server')">Add Server</button>
          </div>
          <label
            >Server<select v-model="server">
              <option value="">Configure later</option>
              <option v-for="x in servers" :value="x.id">
                {{ x.name }} · {{ x.host }}
              </option>
            </select></label
          >
          <template v-if="server">
            <label
              >Deployment path
              <div class="actions">
                <input v-model="path" /><button
                  type="button"
                  @click="browse(path.slice(0, path.lastIndexOf('/')) || '/')"
                >
                  <FolderOpen /> Browse server
                </button>
              </div></label
            >
            <button type="button" class="plain" @click="browse('/')">
              Browse from root
            </button>
            <div v-if="folder" class="folders">
              <div class="bar">
                <button
                  type="button"
                  @click="
                    browse(folder.slice(0, folder.lastIndexOf('/')) || '/')
                  "
                >
                  <ArrowUp /> {{ folder }}</button
                ><button
                  type="button"
                  @click="
                    path = folder;
                    folder = '';
                  "
                >
                  Use folder
                </button>
              </div>
              <button
                type="button"
                class="plain"
                v-for="d in dirs"
                @click="browse((folder === '/' ? '' : folder) + '/' + d)"
              >
                <FolderOpen />{{ d }}
              </button>
            </div>
            <button type="button" @click="browse(path, true)">
              Test connection &amp; folder
            </button>
            <p v-if="verified === target">{{ status || "Folder verified" }}</p>
          </template></template
        >
        <label v-if="original === null && p.source === 'Git Remote' && p.branch"
          ><input
            type="checkbox"
            :checked="!!spec.on?.git"
            @change="toggleGit"
          />
          Watch pushes to {{ p.branch }} · every 30 seconds</label
        >
        <p v-if="original === null">
          Review the template before deployment. Add your service restart and
          health check if required.
        </p>
        <Editor v-model="raw" />
        <p v-if="p.source !== 'Local Folder'">
          Git uses the workflow in the selected commit. Commit changes to an
          existing workflow before deploying.
        </p>
        <label
          ><input type="checkbox" v-model="manual" /> Enable with Manual
          Approval</label
        >
        <p v-if="dirty">
          This will update {{ file }} on disk. Review your changes before
          saving.
        </p>
      </template>
      <footer>
        <p v-if="error" class="bad">{{ error }}</p>
        <div class="actions end">
          <button type="button" @click="emit('close')">Cancel</button
          ><button :disabled="busy || !info" :class="{ primary: !server }">
            {{ busy ? "Checking…" : "Save" }}
          </button>
          <button
            type="button"
            v-if="server"
            class="primary"
            :disabled="busy || verified !== target"
            @click="save(true)"
          >
            Save &amp; request approval
          </button>
        </div>
      </footer>
    </form>
  </div>
</template>
<style scoped>
.setup {
  width: min(730px, 95vw);
  padding: 22px 28px 0;
}
.strip,
.runtime,
.pair {
  display: flex;
  gap: 14px;
  align-items: center;
}
.pair label {
  flex: 1;
}
.strip {
  background: #edf7f0;
  color: var(--ink);
  padding: 12px;
  border-radius: 9px;
  font-size: 13px;
}
.runtime {
  padding: 7px 0;
  color: var(--ink);
}
small {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}
details {
  margin: 6px 0 20px;
}
summary {
  cursor: pointer;
  color: var(--ink);
}
.folders {
  max-height: 200px;
  padding: 12px;
  border: 1px solid var(--line);
  overflow: auto;
  border-radius: 8px;
  margin-bottom: 10px;
}
.folders .plain {
  display: flex;
}
footer {
  background: white;
  position: sticky;
  bottom: 0;
  padding: 10px 0 16px;
  border-top: 1px solid var(--line);
  margin-top: 18px;
}
.end {
  margin: 0;
}
h2 {
  margin: 0;
}
</style>
