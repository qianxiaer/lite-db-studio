<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { X, Trash2, CheckCircle2, XCircle, Copy, Search, Play } from '@lucide/vue'
import { api, isTauriRuntime } from '../api/bridge'
import { useConnectionStore } from '../stores/connections'
import { useWorkspaceStore } from '../stores/workspace'
import { ENV_SHORT_LABELS, type HistoryItem } from '../types/db'

const wsStore = useWorkspaceStore()
const connStore = useConnectionStore()
const dialogRef = ref<HTMLDialogElement | null>(null)
const items = ref<HistoryItem[]>([])
const loading = ref(false)
const keyword = ref('')
const dbTypeFilter = ref<'all' | 'mysql' | 'redis'>('all')

const filteredItems = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return items.value.filter((item) => {
    if (dbTypeFilter.value !== 'all' && item.dbType !== dbTypeFilter.value) return false
    if (!kw) return true
    return (
      item.connectionName.toLowerCase().includes(kw) ||
      item.target.toLowerCase().includes(kw) ||
      item.command.toLowerCase().includes(kw) ||
      (item.errorMessage?.toLowerCase().includes(kw) ?? false)
    )
  })
})

async function load() {
  if (!isTauriRuntime()) {
    items.value = []
    return
  }
  loading.value = true
  try {
    items.value = await api.listHistory()
  } catch (e) {
    connStore.notify('error', '读取历史记录失败', String(e))
  } finally {
    loading.value = false
  }
}

watch(
  () => wsStore.historyOpen,
  (open) => {
    const dlg = dialogRef.value
    if (!dlg) return
    if (open) {
      load()
      if (!dlg.open) dlg.showModal()
    } else if (dlg.open) {
      dlg.close()
    }
  },
)

async function handleClear() {
  await api.clearHistory()
  items.value = []
  connStore.notify('info', '已清空执行历史')
}

async function copyCmd(cmd: string) {
  await navigator.clipboard.writeText(cmd)
  connStore.notify('success', '已复制到剪贴板')
}

function openInWorkspace(item: HistoryItem) {
  const conn = connStore.getConn(item.connectionId)
  if (!conn) {
    connStore.notify('warning', '对应连接已删除，已为你复制命令')
    copyCmd(item.command)
    return
  }
  if (item.dbType === 'mysql') {
    wsStore.openOrFocusTab({
      kind: 'mysql-query',
      title: `SQL · ${item.target || conn.name}`,
      connId: conn.id,
      database: item.target || conn.database || undefined,
      initialSql: item.command,
    })
  } else {
    const m = item.target.match(/^db(\d+)$/)
    const db = m ? Number(m[1]) : conn.redisDb || 0
    wsStore.openOrFocusTab({
      kind: 'redis-console',
      title: `CLI · ${conn.name} (db${db})`,
      connId: conn.id,
      redisDb: db,
      initialCommand: item.command,
    })
  }
  wsStore.historyOpen = false
}
</script>

<template>
  <dialog
    ref="dialogRef"
    aria-labelledby="hist-dlg-title"
    class="w-[740px]"
    @cancel.prevent="wsStore.historyOpen = false"
  >
    <div class="flex items-center justify-between px-5 py-3.5 border-b border-[var(--border-subtle)]">
      <h1 id="hist-dlg-title" class="text-[15px] font-semibold m-0">SQL / Redis 执行历史（最近 200 条）</h1>
      <div class="flex items-center gap-2">
        <button
          v-if="items.length > 0"
          type="button"
          class="btn btn-sm text-[var(--danger)]"
          @click="handleClear"
        >
          <Trash2 class="w-3.5 h-3.5" />
          <span>清空</span>
        </button>
        <button
          type="button"
          class="btn btn-sm px-1.5"
          aria-label="关闭"
          @click="wsStore.historyOpen = false"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
    </div>

    <!-- 搜索与过滤栏 -->
    <div class="flex items-center gap-2 px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-elevated)]">
      <div class="relative flex-1 min-w-0">
        <Search class="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
        <input
          v-model="keyword"
          type="search"
          placeholder="搜索连接名、库名、SQL 或 Redis 命令..."
          class="field-input pl-8 py-1 text-[12px]"
        />
      </div>
      <div class="flex items-center gap-1 text-[11.5px] shrink-0">
        <button
          v-for="opt in [
            { id: 'all', label: '全部' },
            { id: 'mysql', label: 'MySQL' },
            { id: 'redis', label: 'Redis' },
          ]"
          :key="opt.id"
          type="button"
          class="px-2.5 py-1 rounded-md transition-colors cursor-pointer"
          :class="
            dbTypeFilter === opt.id
              ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium'
              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
          "
          @click="dbTypeFilter = opt.id as 'all' | 'mysql' | 'redis'"
        >
          {{ opt.label }}
        </button>
      </div>
    </div>

    <div class="p-4 max-h-[65vh] overflow-y-auto scroller space-y-2">
      <div v-if="loading" class="py-10 text-center text-[var(--text-muted)]">加载中...</div>
      <div v-else-if="filteredItems.length === 0" class="py-12 text-center text-[var(--text-muted)]">
        {{ items.length === 0 ? '暂无执行记录' : '没有匹配的执行记录' }}
      </div>

      <div
        v-for="item in filteredItems"
        :key="item.id"
        class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] space-y-1.5"
      >
        <div class="flex items-center justify-between gap-2 text-[11.5px]">
          <div class="flex items-center gap-2 min-w-0">
            <CheckCircle2 v-if="item.ok" class="w-3.5 h-3.5 text-emerald-500 shrink-0" />
            <XCircle v-else class="w-3.5 h-3.5 text-rose-500 shrink-0" />
            <span class="font-medium truncate-line">{{ item.connectionName }}</span>
            <span class="px-1.5 py-0 rounded bg-[var(--bg-elevated)] text-[var(--text-secondary)]">
              {{ ENV_SHORT_LABELS[item.env] }}
            </span>
            <span v-if="item.target" class="mono text-[var(--text-muted)]">{{ item.target }}</span>
          </div>
          <div class="flex items-center gap-1.5 text-[var(--text-muted)] tabular-nums shrink-0">
            <span>{{ item.elapsedMs }} ms</span>
            <span>{{ new Date(item.createdAt).toLocaleString() }}</span>
            <button
              v-if="connStore.getConn(item.connectionId)"
              type="button"
              class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--brand)] cursor-pointer"
              title="在查询/命令行窗口中打开"
              @click="openInWorkspace(item)"
            >
              <Play class="w-3 h-3" />
              <span>打开</span>
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-[var(--bg-hover)] cursor-pointer"
              title="复制命令"
              @click="copyCmd(item.command)"
            >
              <Copy class="w-3 h-3" />
            </button>
          </div>
        </div>

        <pre class="mono text-[12px] m-0 whitespace-pre-wrap break-all text-[var(--text-primary)]">{{ item.command }}</pre>
        <div v-if="item.errorMessage" class="text-[11.5px] text-rose-500 break-all">
          {{ item.errorMessage }}
        </div>
      </div>
    </div>
  </dialog>
</template>
