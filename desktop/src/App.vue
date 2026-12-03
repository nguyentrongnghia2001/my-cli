<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from "vue";
import { useWorkspace } from "./composables/useWorkspace";
import { listenToAppCloseRequested } from "./lib/tauri";
import EmptyState from "./components/EmptyState.vue";
import WorkspaceView from "./components/WorkspaceView.vue";
import ConfirmModal from "./components/ConfirmModal.vue";

const { state, restoreSavedSessions, shutdownForAppExit } = useWorkspace();

const isExitConfirmOpen = ref(false);
let unlistenCloseRequested: (() => void) | null = null;

const activeTerminalCount = computed(() =>
  state.sessions.reduce(
    (sum, session) =>
      sum + session.panes.filter((p) => p.status === "running" || p.status === "starting").length,
    0
  )
);

async function confirmAppExit() {
  isExitConfirmOpen.value = false;
  await shutdownForAppExit();
}

function cancelAppExit() {
  isExitConfirmOpen.value = false;
}

onMounted(async () => {
  try {
    unlistenCloseRequested = await listenToAppCloseRequested(() => {
      isExitConfirmOpen.value = true;
    });
  } catch (err) {
    console.debug("App close listener skipped:", err);
  }

  if (!state.root) {
    await restoreSavedSessions();
  }
});

onUnmounted(() => {
  if (unlistenCloseRequested) {
    unlistenCloseRequested();
    unlistenCloseRequested = null;
  }
});
</script>

<template>
  <div class="app-container">
    <WorkspaceView v-if="state.root" />
    <EmptyState v-else />

    <ConfirmModal
      :is-open="isExitConfirmOpen"
      title="Thoát ứng dụng wsedit?"
      :message="`Hiện còn ${activeTerminalCount} terminal đang chạy. Thoát ứng dụng sẽ kết thúc toàn bộ các tiến trình này.`"
      confirm-text="Thoát & Dọn dẹp"
      cancel-text="Ở lại"
      :is-danger="true"
      @confirm="confirmAppExit"
      @cancel="cancelAppExit"
    />
  </div>
</template>

<style>
.app-container {
  width: 100vw;
  height: 100vh;
  overflow: hidden;
}
</style>
