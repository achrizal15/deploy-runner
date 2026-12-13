<script setup lang="ts">
import { ref, computed } from "vue";
import { parseDocument, isSeq, isMap } from "yaml";
import { GripVertical, Trash2, Plus, LockKeyhole } from "lucide-vue-next";
const raw = defineModel<string>({ required: true });
const yaml = ref(false),
  choice = ref("run"),
  group = ref(0),
  drag = ref(-1),
  issue = ref("");
const doc = computed(() =>
  parseDocument(raw.value, { keepSourceTokens: true }),
);
const groups = computed(() => {
  const d = doc.value;
  if (d.errors.length) return [];
  const jobs = d.get("jobs");
  const lists = isMap(jobs)
    ? jobs.items.map((j: any) => ({
        name: String(j.key),
        list: j.value?.get?.("steps"),
      }))
    : [{ name: "Steps", list: d.get("steps") }];
  return lists.filter((x) => isSeq(x.list) && x.list.items.every(isMap));
});
const list = computed<any>(() => groups.value[group.value]?.list);
const rows = computed<any[]>(() => list.value?.items || []);
const scripted = computed(
  () => doc.value.getIn(["deployment", "strategy"]) === "scripted",
);
const locked = (i: number) =>
  scripted.value &&
  group.value === groups.value.length - 1 &&
  i >= list.value.items.length - 2;
function change(fn: () => void) {
  try {
    fn();
    raw.value = doc.value.toString({ lineWidth: 0 });
    issue.value = "";
  } catch (e) {
    issue.value = String(e);
  }
}
function field(i: number, key: string, event: Event) {
  const value = (event.target as HTMLInputElement).value;
  change(() => list.value.items[i].setIn(key.split("."), value));
}
function move(i: number, j: number) {
  if (i < 0 || j < 0 || j >= list.value.items.length || locked(i) || locked(j))
    return;
  change(() => {
    const a = list.value.items;
    a.splice(j, 0, a.splice(i, 1)[0]);
  });
  drag.value = -1;
}
function add() {
  const k = scripted.value ? "run" : choice.value;
  const node = doc.value.createNode(
    k === "run"
      ? { name: "Command", run: 'Write-Output "Ready"' }
      : {
          name: k,
          uses: k,
          with:
            k === "http" ? { url: "https://example.com" } : { source: "dist" },
        },
  );
  const arr = list.value.items;
  change(() =>
    arr.splice(
      scripted.value && group.value === groups.value.length - 1
        ? Math.max(arr.length - 2, 0)
        : arr.length,
      0,
      node,
    ),
  );
}
</script>
<template>
  <div class="bar">
    <h3>Workflow</h3>
    <div class="actions">
      <button
        type="button"
        :class="{ selected: !yaml }"
        @click="
          yaml = false;
          group = 0;
        "
      >
        Visual
      </button>
      <button type="button" :class="{ selected: yaml }" @click="yaml = true">
        YAML
      </button>
    </div>
  </div>
  <p v-if="issue" class="bad">{{ issue }}</p>
  <template v-if="!yaml && list">
    <select aria-label="Job" v-if="groups.length > 1" v-model="group">
      <option v-for="(g, i) in groups" :value="i">{{ g.name }}</option>
    </select>
    <div
      v-for="(step, i) in rows"
      :key="i"
      class="step"
      :draggable="!locked(i)"
      @dragstart="drag = i"
      @dragover.prevent
      @drop.prevent="move(drag, i)"
      @dragend="drag = -1"
    >
      <div class="actions">
        <LockKeyhole v-if="locked(i)" /><GripVertical v-else />
        <strong>{{ i + 1 }}</strong>
        <input
          aria-label="Step name"
          :value="step.get('name')"
          placeholder="Step name"
          @change="field(i, 'name', $event)"
        />
        <em v-if="step.get('uses')">{{ step.get("uses") }}</em>
        <select
          v-else
          aria-label="Run on"
          :disabled="scripted"
          :value="step.get('runs-on') || 'local'"
          @change="field(i, 'runs-on', $event)"
        >
          <option value="local">Local</option>
          <option value="remote">Server</option>
        </select>
        <button
          type="button"
          title="Move up"
          :disabled="i === 0 || locked(i)"
          @click="move(i, i - 1)"
        >
          ↑
        </button>
        <button
          type="button"
          title="Move down"
          :disabled="i === list.items.length - 1 || locked(i + 1)"
          @click="move(i, i + 1)"
        >
          ↓
        </button>
        <button
          type="button"
          title="Delete step"
          :disabled="locked(i) || list.items.length === 1"
          @click="change(() => list.items.splice(i, 1))"
        >
          <Trash2 />
        </button>
      </div>
      <textarea
        v-if="!step.get('uses')"
        aria-label="Command"
        spellcheck="false"
        :value="step.get('run')"
        @change="field(i, 'run', $event)"
      />
      <template v-else>
        <label
          v-for="k in step.get('uses') === 'publish'
            ? ['destination', 'script']
            : step.get('uses') === 'http'
              ? ['url']
              : ['source']"
          >{{ k
          }}<input
            :value="step.getIn(['with', k])"
            @change="field(i, 'with.' + k, $event)"
        /></label>
      </template>
    </div>
    <div class="actions">
      <select v-if="!scripted" v-model="choice" aria-label="New step type">
        <option value="run">Command</option>
        <option value="sync">Sync</option>
        <option value="upload">Upload</option>
        <option value="http">HTTP check</option>
      </select>
      <button type="button" @click="add"><Plus /> Add step</button>
    </div>
    <p v-if="scripted">
      The activation script handles the release. Archive and publish stay last.
    </p>
  </template>
  <template v-else
    ><p v-if="!list">
      Use YAML for this workflow. {{ doc.errors[0]?.message }}
    </p>
    <textarea
      aria-label="Workflow YAML"
      class="source"
      spellcheck="false"
      v-model="raw"
    />
  </template>
</template>
<style scoped>
.step {
  padding: 10px 14px;
  margin: 10px 0;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: #f8faf8;
}
.step select {
  max-width: 106px;
}
.step button {
  padding: 8px;
}
.step label {
  margin: 8px 0;
}
textarea {
  margin-top: 9px;
  display: block;
  resize: vertical;
  min-height: 54px;
  width: 100%;
  font:
    12px/1.6 Consolas,
    monospace;
  padding: 9px;
  border-radius: 8px;
  border: 1px solid var(--line);
}
.source {
  height: 45vh;
  background: #152822;
  color: #dbf6de;
}
.selected {
  color: var(--ink);
  background: #e5f5ea;
}
</style>
