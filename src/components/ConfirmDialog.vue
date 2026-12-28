<script setup lang="ts">
import { ref, watch } from 'vue'
import { AlertTriangle, Loader2 } from '@lucide/vue'
import { useWorkspaceStore } from '../stores/workspace'

const wsStore = useWorkspaceStore()
const dialogRef = ref<HTMLDialogElement | null>(null)
const running = ref(false)

watch(
  () => wsStore.confirmReq,
  (req) => {
    const dlg = dialogRef.value
    if (!dlg) return
    if (req) {
      if (!dlg.open) dlg.showModal()
    } else if (dlg.open) {
      dlg.close()
    }
  },
)

function closeModal() {
  if (running.value) return
  wsStore.clearConfirm()
}

async function handleConfirm() {
  const req = wsStore.confirmReq
  if (!req || running.value) return
  running.value = true
  try {
    await req.onConfirm()
    wsStore.clearConfirm()
  } finally {
    running.value = false
  }
}
</script>

<template>
  <dialog
    ref="dialogRef"
    aria-labelledby="confirm-dlg-title"
    class="w-[460px]"
    @cancel.prevent="closeModal"
  >
    <div v-if="wsStore.confirmReq" class="p-5 space-y-4">
      <div class="flex items-start gap-3">
        <div
          class="w-9 h-9 rounded-full shrink-0 flex items-center justify-center bg-[var(--env-prod-soft)] text-[var(--env-prod)]"
        >
          <AlertTriangle class="w-5 h-5" />
        </div>
        <div class="min-w-0 space-y-1">
          <div class="flex items-center gap-2 flex-wrap">
            <h1 id="confirm-dlg-title" class="text-[15px] font-semibold m-0">
              {{ wsStore.confirmReq.title }}
            </h1>
            <span
              v-if="wsStore.confirmReq.dangerEnv"
              class="px-1.5 py-0.5 rounded text-[10.5px] font-semibold bg-[var(--env-prod)] text-white"
            >
              生产环境
            </span>
          </div>
          <p v-if="wsStore.confirmReq.connName" class="text-[12px] text-[var(--text-muted)] m-0">
            目标连接：{{ wsStore.confirmReq.connName }}
          </p>
        </div>
      </div>

      <p class="text-[13px] text-[var(--text-secondary)] m-0 leading-relaxed">
        {{ wsStore.confirmReq.description }}
      </p>

      <pre
        v-if="wsStore.confirmReq.detailCode"
        class="mono text-[12px] p-3 rounded-lg bg-[var(--bg-app)] border border-[var(--border-subtle)] overflow-x-auto max-h-40 whitespace-pre-wrap break-all m-0"
      >{{ wsStore.confirmReq.detailCode }}</pre>

      <!-- 危险确认默认将焦点落在「取消」安全动作上 -->
      <div class="flex items-center justify-end gap-2 pt-2">
        <button type="button" autofocus class="btn" :disabled="running" @click="closeModal">
          取消
        </button>
        <button type="button" class="btn btn-danger" :disabled="running" @click="handleConfirm">
          <Loader2 v-if="running" class="w-3.5 h-3.5 animate-spin" />
          <span>{{ wsStore.confirmReq.confirmLabel || '确认执行' }}</span>
        </button>
      </div>
    </div>
  </dialog>
</template>
