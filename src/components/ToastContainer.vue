<script setup lang="ts">
import { CheckCircle2, AlertTriangle, AlertCircle, Info, X } from '@lucide/vue'
import { useConnectionStore } from '../stores/connections'

const connStore = useConnectionStore()
</script>

<template>
  <div class="fixed bottom-4 right-4 z-50 flex flex-col gap-2 w-[340px] max-w-[90vw] pointer-events-none">
    <div
      v-for="t in connStore.toasts"
      :key="t.id"
      class="pointer-events-auto flex items-start gap-2.5 p-3 rounded-xl border shadow-lg bg-[var(--bg-surface)]"
      :class="{
        'border-emerald-500/40': t.kind === 'success',
        'border-amber-500/40': t.kind === 'warning',
        'border-rose-500/40': t.kind === 'error',
        'border-[var(--border-strong)]': t.kind === 'info',
      }"
    >
      <CheckCircle2 v-if="t.kind === 'success'" class="w-4 h-4 text-emerald-500 shrink-0 mt-0.5" />
      <AlertTriangle v-else-if="t.kind === 'warning'" class="w-4 h-4 text-amber-500 shrink-0 mt-0.5" />
      <AlertCircle v-else-if="t.kind === 'error'" class="w-4 h-4 text-rose-500 shrink-0 mt-0.5" />
      <Info v-else class="w-4 h-4 text-[var(--brand)] shrink-0 mt-0.5" />

      <div class="flex-1 min-w-0">
        <div class="text-[12.5px] font-medium">{{ t.title }}</div>
        <div v-if="t.detail" class="text-[11.5px] text-[var(--text-secondary)] break-all mt-0.5">
          {{ t.detail }}
        </div>
      </div>

      <button
        type="button"
        class="p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] cursor-pointer"
        @click="connStore.dismissToast(t.id)"
      >
        <X class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
</template>
