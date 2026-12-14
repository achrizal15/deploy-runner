<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { Download, ShieldCheck, Activity } from "lucide-vue-next";
const props = defineProps<{ state: Record<string, any>; show: boolean }>();
const creds = computed(() =>
  props.state.items.filter(
    (v: any) =>
      v.kind === "secret" ||
      v.kind === "server" ||
      (v.kind === "project" && v.gitKey),
  ),
);
const allow = ref<string[]>([]),
  review = ref(false),
  confirm = ref(false),
  busy = ref(""),
  message = ref(""),
  failure = ref(""),
  version = ref(""),
  checking = ref(false);
async function check(silent = false) {
  if (checking.value || busy.value) return;
  checking.value = true;
  if (!silent) {
    failure.value = "";
    message.value = "";
  }
  try {
    const m = await invoke<any>("api", { a: { op: "checkUpdate" } });
    version.value = m?.version || "";
    if (!version.value && !silent) message.value = "You are up to date.";
  } catch (e) {
    if (!silent) failure.value = String(e);
  } finally {
    checking.value = false;
  }
}
const alertResult = ref("");
async function testNotification() {
  try {
    await invoke("api", { a: { op: "testNotification" } });
    alertResult.value = "Test sent. Check Windows Notification Center.";
  } catch (e) {
    alertResult.value = String(e);
  }
}
let timer: number;
onMounted(() => {
  check(true);
  timer = window.setInterval(() => check(true), 21600000);
});
onUnmounted(() => clearInterval(timer));
async function start(op: string) {
  if (busy.value) return;
  busy.value = op;
  failure.value = "";
  message.value = "";
  try {
    await invoke("api", {
      a: { op, allow: allow.value, confirm: confirm.value },
    });
  } catch (e) {
    failure.value = String(e);
    busy.value = "";
  }
}
</script>
<template>
  <div v-if="show || version || busy" class="box block">
    <div class="bar">
      <h3>Deploy Runner · v{{ state.version }}</h3>
      <button :disabled="!!busy || checking" @click="check(false)">
        {{ checking ? "Checking…" : "Check for updates" }}
      </button>
    </div>
    <p v-if="message">{{ message }}</p>
    <div v-if="version" class="bar">
      <strong>Version {{ version }} available</strong>
      <button
        class="primary"
        :disabled="!!busy || !state.online"
        @click="start('update')"
      >
        <Download /> Update &amp; restart
      </button>
    </div>
    <p v-if="version">
      Updates this app and any installed service after active deployments
      finish.
    </p>
    <p v-if="busy">
      Waiting for the runner to finish active work. Keep this window open.
      Approve Windows elevation if requested.
    </p>
    <p v-if="failure" class="bad">{{ failure }}</p>
  </div>
  <div v-if="show" class="box block">
    <div class="bar">
      <h3>Windows notifications</h3>
      <button @click="testNotification">Test notification</button>
    </div>
    <p>
      Closing the window keeps Deploy Runner in the system tray. Click a
      notification to review an approval or deployment result.
    </p>
    <p>
      To stop desktop notifications, right-click the tray icon and select Quit
      Deploy Runner.
    </p>
    <p v-if="alertResult">{{ alertResult }}</p>
  </div>
  <div v-if="show" class="box block">
    <div class="bar">
      <h3>Background Service</h3>
      <em><Activity /> {{ state.service ? "Installed" : "Desktop only" }}</em>
    </div>
    <p>
      {{
        state.service
          ? "The runner works independently of this window."
          : "Desktop mode runs until you quit or sign out. Enable the service to run without signing in. Requires administrator approval."
      }}
    </p>
    <code>{{ state.directory }}</code>
    <p v-if="state.serviceCheck">{{ state.serviceCheck }}</p>
    <template v-if="!state.service">
      <p v-if="!review">
        <button @click="review = true">
          <ShieldCheck /> Enable Background Service
        </button>
      </p>
      <template v-else
        ><h3>Review migration</h3>
        <p>
          Copy
          {{ state.items.filter((i: any) => i.kind === "project").length }}
          projects, workflows, environments, variables, runtimes, snapshots,
          history and logs. The desktop data stays on disk. Choose which
          credentials to copy to the service account.
        </p>
        <label v-for="v in creds" class="option"
          ><input type="checkbox" :value="v.id" v-model="allow" />
          {{ v.name }} ·
          {{
            v.kind === "project"
              ? "Git key"
              : v.kind === "secret"
                ? "Secret"
                : "SSH credentials and known hosts"
          }}</label
        >
        <p>
          Check service access after restart. If access checks fail, review the
          affected workflows before deploying.
        </p>
        <label class="option"
          ><input type="checkbox" v-model="confirm" /> I approve migration and
          the selected credentials.</label
        >
        <div class="actions end">
          <button :disabled="!!busy" @click="review = false">Cancel</button
          ><button
            class="primary"
            :disabled="!!busy || !confirm || !state.online"
            @click="start('migrate')"
          >
            Migrate &amp; restart
          </button>
        </div>
      </template></template
    >
  </div>
</template>
<style scoped>
.option {
  display: block;
  margin: 14px 0;
  font-size: 13px;
}
.bar {
  margin-top: 0;
}
em {
  display: flex;
  align-items: center;
  gap: 6px;
}
</style>
