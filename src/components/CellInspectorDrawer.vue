<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Copy, X, Braces } from '@lucide/vue'
import { useConnectionStore } from '../stores/connections'

const props = defineProps<{
  title: string
  rawText: string
  rowJson?: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const connStore = useConnectionStore()
const formatAsJson = ref(true)

const parsedPrettyJson = computed<string | null>(() => {
  const trimmed = props.rawText.trim()
  if (
    (trimmed.startsWith('{') && trimmed.endsWith('}')) ||
    (trimmed.startsWith('[') && trimmed.endsWith(']'))
  ) {
    try {
      return JSON.stringify(JSON.parse(trimmed), null, 2)
    } catch {
      return null
    }
  }
  return null
})

watch(
  () => props.rawText,
  () => {
    formatAsJson.value = parsedPrettyJson.value !== null
  },
  { immediate: true },
)

const displayText = computed(() =>
  formatAsJson.value && parsedPrettyJson.value !== null ? parsedPrettyJson.value : props.rawText,
)

async function copyCell() {
  await navigator.clipboard.writeText(displayText.value)
  connStore.notify('success', '已复制字段值')
}

async function copyRowJson() {
  if (!props.rowJson) return
  await navigator.clipboard.writeText(props.rowJson)
  connStore.notify('success', '已复制整行 JSON')
}
</script>

<template>
  <div class="border-t border-[var(--border-strong)] bg-[var(--bg-surface)] p-3 space-y-2 max-h-60 flex flex-col shrink-0">
    <div class="flex items-center justify-between gap-2">
      <span class="mono text-[12px] font-semibold truncate-line">{{ title }}</span>
      <div class="flex items-center gap-1.5 shrink-0">
        <button
          v-if="parsedPrettyJson !== null"
          type="button"
          class="btn btn-sm"
          :class="formatAsJson ? 'btn-primary' : ''"
          @click="formatAsJson = !formatAsJson"
        >
          <Braces class="w-3 h-3" />
          <span>{{ formatAsJson ? 'JSON 视图' : '原始文本' }}</span>
        </button>
        <button type="button" class="btn btn-sm" @click="copyCell">
          <Copy class="w-3 h-3" />
          <span>复制字段</span>
        </button>
        <button v-if="rowJson" type="button" class="btn btn-sm" @click="copyRowJson">
          <Copy class="w-3 h-3" />
          <span>复制整行 JSON</span>
        </button>
        <button type="button" class="btn btn-sm px-1.5" aria-label="关闭详情" @click="emit('close')">
          <X class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
    <pre class="mono text-[12px] p-2.5 rounded-lg bg-[var(--bg-app)] border border-[var(--border-subtle)] overflow-auto scroller m-0 whitespace-pre-wrap break-all">{{ displayText }}</pre>
  </div>
</template>
