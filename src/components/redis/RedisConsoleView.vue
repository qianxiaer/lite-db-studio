<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { Send, Trash2 } from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const dbIndex = ref(props.tab.redisDb ?? 0)
const cmdInput = ref(props.tab.initialCommand ?? '')
const cmdHistory = ref<string[]>([])
const histCursor = ref(-1)
const running = ref(false)
const logContainerRef = ref<HTMLElement | null>(null)
const logs = ref<{ db: number; cmd: string; output: string; elapsedMs?: number; isErr?: boolean }[]>([])

const conn = computed(() => connStore.getConn(props.tab.connId))

async function scrollLogsToBottom() {
  await nextTick()
  if (logContainerRef.value) {
    logContainerRef.value.scrollTop = logContainerRef.value.scrollHeight
  }
}

async function runCmd(raw?: string, forceDangerous = false) {
  const command = (raw ?? cmdInput.value).trim()
  if (!command) return

  if (!raw) {
    cmdHistory.value.unshift(command)
    histCursor.value = -1
    cmdInput.value = ''
  }

  const targetDb = dbIndex.value
  running.value = true
  try {
    const res = await api.executeRedisCommand({
      connId: props.tab.connId,
      db: targetDb,
      rawCommand: command,
      forceDangerous,
    })

    if (res.requiresConfirm && !forceDangerous) {
      running.value = false
      wsStore.requestConfirm({
        title: '高危 Redis 命令确认',
        description: res.dangerReason || '该命令可能影响生产性能或删除数据',
        detailCode: command,
        confirmLabel: '确认强制执行',
        dangerEnv: conn.value?.env === 'prod',
        connName: conn.value?.name,
        onConfirm: async () => {
          await runCmd(command, true)
        },
      })
      return
    }

    logs.value.push({ db: targetDb, cmd: command, output: res.output, elapsedMs: res.elapsedMs })
    await scrollLogsToBottom()
  } catch (e) {
    logs.value.push({ db: targetDb, cmd: command, output: String(e), isErr: true })
    await scrollLogsToBottom()
  } finally {
    running.value = false
  }
}

function historyUp() {
  if (cmdHistory.value.length === 0) return
  histCursor.value = Math.min(histCursor.value + 1, cmdHistory.value.length - 1)
  cmdInput.value = cmdHistory.value[histCursor.value]
}

function historyDown() {
  if (histCursor.value <= 0) {
    histCursor.value = -1
    cmdInput.value = ''
    return
  }
  histCursor.value -= 1
  cmdInput.value = cmdHistory.value[histCursor.value]
}
</script>

<template>
  <div class="flex flex-col h-full min-h-0 bg-[var(--bg-app)]">
    <div class="flex items-center justify-between px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="flex items-center gap-2 text-[12px]">
        <span class="font-medium">Redis Command Console</span>
        <select v-model.number="dbIndex" class="field-input py-0.5 px-2 w-20 mono text-[12px]">
          <option v-for="i in 16" :key="i - 1" :value="i - 1">db{{ i - 1 }}</option>
        </select>
      </div>
      <button type="button" class="btn btn-sm" @click="logs = []">
        <Trash2 class="w-3.5 h-3.5" />
        <span>清屏</span>
      </button>
    </div>

    <div ref="logContainerRef" class="flex-1 overflow-y-auto scroller p-4 space-y-3 mono text-[12.5px]">
      <div v-if="logs.length === 0" class="text-[var(--text-muted)]">
        输入原生 Redis 命令并按 Enter 执行，例如：PING、INFO server、GET my_key（支持 ↑/↓ 翻历史命令）
      </div>

      <div v-for="(entry, i) in logs" :key="i" class="space-y-1">
        <div class="flex items-center justify-between text-[var(--brand)]">
          <span>db{{ entry.db }}&gt; {{ entry.cmd }}</span>
          <span v-if="entry.elapsedMs !== undefined" class="text-[11px] text-[var(--text-muted)] tabular-nums">
            {{ entry.elapsedMs }} ms
          </span>
        </div>
        <pre
          class="m-0 whitespace-pre-wrap break-all pl-3 border-l-2"
          :class="entry.isErr ? 'text-[var(--danger)] border-rose-500/50' : 'text-[var(--text-primary)] border-[var(--border-strong)]'"
        >{{ entry.output }}</pre>
      </div>
    </div>

    <form
      class="flex items-center gap-2 p-3 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)]"
      @submit.prevent="runCmd()"
    >
      <span class="mono text-[12.5px] font-semibold text-[var(--brand)]">db{{ dbIndex }}&gt;</span>
      <input
        v-model="cmdInput"
        type="text"
        placeholder="输入 Redis 命令..."
        class="field-input mono flex-1"
        @keydown.up.prevent="historyUp"
        @keydown.down.prevent="historyDown"
      />
      <button type="submit" class="btn btn-primary btn-sm" :disabled="running">
        <Send class="w-3.5 h-3.5" />
        <span>执行</span>
      </button>
    </form>
  </div>
</template>
