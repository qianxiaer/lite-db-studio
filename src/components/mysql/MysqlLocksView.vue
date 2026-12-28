<script setup lang="ts">
import { computed, markRaw, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ShieldAlert,
  RefreshCw,
  AlertTriangle,
  Lock,
  Activity,
  Table2,
  Square,
  PowerOff,
  Copy,
  Eye,
  Loader2,
  CheckCircle2,
} from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { MysqlLockSnapshot } from '../../types/db'
import CellInspectorDrawer from '../CellInspectorDrawer.vue'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

type SubTab = 'waits' | 'open' | 'trx' | 'procs'

const loading = ref(false)
const errorMsg = ref('')
const scopeAll = ref(false)
const autoRefreshMs = ref(0)
const hideIdleSleep = ref(true)
const subTab = ref<SubTab>('waits')
const userPickedSubTab = ref(false)
const snapshot = shallowRef<MysqlLockSnapshot | null>(null)
const inspectSql = ref<{ title: string; rawText: string; rowJson: string } | null>(null)

let requestSeq = 0
let refreshTimer: ReturnType<typeof setInterval> | null = null

const conn = computed(() => connStore.getConn(props.tab.connId))
const dbName = computed(() => props.tab.database || '')
const isReadOnly = computed(() => Boolean(conn.value?.readOnly))
const lockWaitingProcCount = computed(
  () => snapshot.value?.processes.filter((p) => p.isLockWaiting).length ?? 0,
)
const nameLockedCount = computed(
  () => snapshot.value?.openTables.filter((t) => t.nameLocked > 0).length ?? 0,
)
const hasRealLock = computed(() => {
  const s = snapshot.value
  if (!s) return false
  return s.lockWaits.length > 0 || lockWaitingProcCount.value > 0 || nameLockedCount.value > 0
})

const activeTrxThreadIds = computed(() => {
  const set = new Set<number>()
  for (const t of snapshot.value?.activeTrx ?? []) {
    if (t.threadId > 0) set.add(t.threadId)
  }
  return set
})

const visibleProcesses = computed(() => {
  const list = snapshot.value?.processes ?? []
  if (!hideIdleSleep.value) return list
  const trxSet = activeTrxThreadIds.value
  return list.filter(
    (p) =>
      !(
        p.command.toLowerCase() === 'sleep' &&
        !p.info &&
        !p.isLockWaiting &&
        !trxSet.has(p.id)
      ),
  )
})

const hiddenSleepCount = computed(
  () => (snapshot.value?.processes.length ?? 0) - visibleProcesses.value.length,
)

function pickDefaultSubTab(s: MysqlLockSnapshot) {
  if (userPickedSubTab.value) return
  if (s.lockWaits.length > 0) subTab.value = 'waits'
  else if (s.processes.some((p) => p.isLockWaiting)) subTab.value = 'procs'
  else if (s.activeTrx.some((t) => t.trxState === 'LOCK WAIT' || t.tablesLocked > 0 || t.rowsLocked > 0)) {
    subTab.value = 'trx'
  } else if (s.openTables.some((t) => t.nameLocked > 0)) subTab.value = 'open'
  else if (s.activeTrx.length > 0) subTab.value = 'trx'
  else subTab.value = 'procs'
}

async function loadSnapshot() {
  const seq = ++requestSeq
  loading.value = true
  errorMsg.value = ''
  try {
    const res = await api.inspectMysqlLocks(props.tab.connId, dbName.value, scopeAll.value)
    if (seq !== requestSeq) return
    snapshot.value = markRaw(res)
    pickDefaultSubTab(res)
  } catch (e) {
    if (seq !== requestSeq) return
    errorMsg.value = String(e)
  } finally {
    if (seq === requestSeq) {
      loading.value = false
    }
  }
}

function selectSubTab(next: SubTab) {
  userPickedSubTab.value = true
  subTab.value = next
}

function restartAutoTimer() {
  if (refreshTimer !== null) {
    clearInterval(refreshTimer)
    refreshTimer = null
  }
  if (autoRefreshMs.value > 0) {
    refreshTimer = setInterval(() => {
      if (wsStore.activeTabId === props.tab.id && !loading.value) {
        void loadSnapshot()
      }
    }, autoRefreshMs.value)
  }
}

watch(autoRefreshMs, restartAutoTimer)

watch([() => props.tab.connId, () => props.tab.database, scopeAll], () => {
  userPickedSubTab.value = false
  void loadSnapshot()
})

onMounted(() => {
  void loadSnapshot()
  restartAutoTimer()
})

onBeforeUnmount(() => {
  if (refreshTimer !== null) {
    clearInterval(refreshTimer)
    refreshTimer = null
  }
})

function inspectText(title: string, sqlText: string, obj: unknown) {
  inspectSql.value = {
    title,
    rawText: sqlText || '(无当前执行 SQL，可能处于 Sleep 空闲未提交状态)',
    rowJson: JSON.stringify(obj, null, 2),
  }
}

async function copyKillSql(threadId: number, killConnection: boolean) {
  if (!threadId) return
  const cmd = killConnection ? `KILL ${threadId};` : `KILL QUERY ${threadId};`
  await navigator.clipboard.writeText(cmd)
  connStore.notify('success', `已复制 ${cmd}`)
}

function requestKillSession(threadId: number, killConnection: boolean, sqlPreview?: string) {
  if (!threadId || !conn.value) return
  if (isReadOnly.value) {
    connStore.notify('warning', '只读保护中', '请先在顶部解除只读保护后再执行终止线程操作')
    return
  }
  const cmd = killConnection ? `KILL ${threadId}` : `KILL QUERY ${threadId}`
  wsStore.requestConfirm({
    title: killConnection
      ? `确认断开线程 ${threadId} 的整个会话？`
      : `确认停止线程 ${threadId} 当前正在执行的查询？`,
    description: killConnection
      ? 'KILL 将立即断开该客户端连接并回滚其未提交事务，大事务回滚可能需要数秒。'
      : 'KILL QUERY 仅中止该线程当前正在执行的 SQL 语句，保留连接本身。',
    detailCode: sqlPreview ? `${cmd};\n-- 关联 SQL:\n${sqlPreview}` : `${cmd};`,
    confirmLabel: killConnection ? '确认断开会话 (KILL)' : '确认停止查询 (KILL QUERY)',
    dangerEnv: conn.value.env === 'prod',
    connName: conn.value.name,
    onConfirm: async () => {
      try {
        await api.killMysqlSession(
          props.tab.connId,
          threadId,
          killConnection,
          dbName.value || undefined,
        )
        connStore.notify('success', `已执行 ${cmd}`)
        await loadSnapshot()
      } catch (e) {
        connStore.notify('error', `执行 ${cmd} 失败`, String(e))
      }
    },
  })
}
</script>

<template>
  <div class="flex flex-col h-full min-h-0 bg-[var(--bg-app)]">
    <!-- 顶部控制栏 -->
    <div class="px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] flex flex-wrap items-center justify-between gap-2 shrink-0">
      <div class="flex items-center gap-2.5 min-w-0">
        <ShieldAlert class="w-4 h-4 text-rose-400 shrink-0" />
        <span class="font-semibold text-[13px] truncate-line">
          锁表排查 · <span class="mono">{{ scopeAll ? '整个实例' : (dbName || '当前实例') }}</span>
        </span>
        <span
          v-if="snapshot?.serverVersion"
          class="px-1.5 py-0.5 rounded bg-[var(--bg-elevated)] text-[11px] mono text-[var(--text-muted)] shrink-0"
        >
          MySQL {{ snapshot.serverVersion }}
        </span>
        <span v-if="snapshot" class="text-[11.5px] text-[var(--text-muted)] tabular-nums shrink-0">
          采集耗时 {{ snapshot.elapsedMs }} ms
        </span>
      </div>

      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <div class="inline-flex rounded-lg border border-[var(--border-subtle)] p-0.5 bg-[var(--bg-app)] text-[11.5px]">
          <button
            type="button"
            class="px-2 py-0.5 rounded-md cursor-pointer transition-colors"
            :class="!scopeAll ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium' : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'"
            @click="scopeAll = false"
          >
            仅当前库（含关联阻塞）
          </button>
          <button
            type="button"
            class="px-2 py-0.5 rounded-md cursor-pointer transition-colors"
            :class="scopeAll ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium' : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'"
            @click="scopeAll = true"
          >
            整个实例
          </button>
        </div>

        <select
          v-model.number="autoRefreshMs"
          class="field-input py-1 px-2 w-28 text-[11.5px]"
          title="自动刷新频率"
        >
          <option :value="0">自动刷新：关</option>
          <option :value="5000">每 5 秒刷新</option>
          <option :value="10000">每 10 秒刷新</option>
        </select>

        <button type="button" class="btn btn-primary btn-sm" :disabled="loading" @click="loadSnapshot">
          <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
          <span>刷新</span>
        </button>
      </div>
    </div>

    <!-- 权限降级告警 -->
    <div
      v-if="snapshot?.warnings.length"
      class="mx-4 mt-3 px-3 py-2 rounded-lg border border-amber-500/40 bg-amber-500/10 text-amber-400 text-[12px] space-y-0.5 shrink-0"
    >
      <div v-for="(w, i) in snapshot.warnings" :key="i" class="flex items-start gap-1.5">
        <AlertTriangle class="w-3.5 h-3.5 shrink-0 mt-0.5" />
        <span class="break-all">{{ w }}</span>
      </div>
    </div>

    <!-- 报错栏 -->
    <div
      v-if="errorMsg"
      class="mx-4 mt-3 p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] text-[12.5px] flex items-center justify-between gap-2 shrink-0"
    >
      <span class="break-all">{{ errorMsg }}</span>
      <button type="button" class="btn btn-sm shrink-0" @click="loadSnapshot">重试</button>
    </div>

    <!-- 主内容 -->
    <div class="flex-1 min-h-0 flex flex-col p-3 gap-3 overflow-hidden">
      <div
        v-if="loading && !snapshot"
        class="flex-1 flex items-center justify-center gap-2 text-[12.5px] text-[var(--text-muted)]"
      >
        <Loader2 class="w-4 h-4 animate-spin text-[var(--brand)]" />
        <span>正在采集锁等待、占用表与活跃事务信息...</span>
      </div>

      <template v-else-if="snapshot">
        <!-- 4 格摘要卡片 -->
        <div class="grid grid-cols-2 lg:grid-cols-4 gap-2.5 shrink-0">
          <button
            type="button"
            class="text-left p-3 rounded-xl border transition-colors cursor-pointer bg-[var(--bg-surface)]"
            :class="[
              snapshot.lockWaits.length > 0 ? 'border-rose-500/50' : 'border-[var(--border-subtle)]',
              subTab === 'waits' ? 'ring-1 ring-[var(--brand)]' : 'hover:border-[var(--border-strong)]',
            ]"
            @click="selectSubTab('waits')"
          >
            <div class="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
              <span>锁等待阻塞链</span>
              <Lock class="w-3.5 h-3.5" :class="snapshot.lockWaits.length > 0 ? 'text-rose-400' : ''" />
            </div>
            <div
              class="mt-1 text-[20px] font-semibold tabular-nums"
              :class="snapshot.lockWaits.length > 0 ? 'text-rose-400' : 'text-[var(--text-primary)]'"
            >
              {{ snapshot.lockWaits.length }}
            </div>
          </button>

          <button
            type="button"
            class="text-left p-3 rounded-xl border transition-colors cursor-pointer bg-[var(--bg-surface)]"
            :class="[
              nameLockedCount > 0 ? 'border-amber-500/50' : 'border-[var(--border-subtle)]',
              subTab === 'open' ? 'ring-1 ring-[var(--brand)]' : 'hover:border-[var(--border-strong)]',
            ]"
            @click="selectSubTab('open')"
          >
            <div class="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
              <span>当前占用表 (In_use)</span>
              <Table2 class="w-3.5 h-3.5" :class="nameLockedCount > 0 ? 'text-amber-500' : ''" />
            </div>
            <div
              class="mt-1 text-[20px] font-semibold tabular-nums"
              :class="nameLockedCount > 0 ? 'text-amber-500' : 'text-[var(--text-primary)]'"
            >
              {{ snapshot.openTables.length }}
            </div>
          </button>

          <button
            type="button"
            class="text-left p-3 rounded-xl border transition-colors cursor-pointer bg-[var(--bg-surface)]"
            :class="[
              snapshot.activeTrx.length > 0 ? 'border-sky-500/40' : 'border-[var(--border-subtle)]',
              subTab === 'trx' ? 'ring-1 ring-[var(--brand)]' : 'hover:border-[var(--border-strong)]',
            ]"
            @click="selectSubTab('trx')"
          >
            <div class="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
              <span>活跃 InnoDB 事务</span>
              <Activity class="w-3.5 h-3.5" :class="snapshot.activeTrx.length > 0 ? 'text-sky-400' : ''" />
            </div>
            <div class="mt-1 text-[20px] font-semibold tabular-nums">
              {{ snapshot.activeTrx.length }}
            </div>
          </button>

          <button
            type="button"
            class="text-left p-3 rounded-xl border transition-colors cursor-pointer bg-[var(--bg-surface)]"
            :class="[
              lockWaitingProcCount > 0 ? 'border-rose-500/50' : 'border-[var(--border-subtle)]',
              subTab === 'procs' ? 'ring-1 ring-[var(--brand)]' : 'hover:border-[var(--border-strong)]',
            ]"
            @click="selectSubTab('procs')"
          >
            <div class="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
              <span>等锁会话 / 总会话</span>
              <ShieldAlert class="w-3.5 h-3.5" :class="lockWaitingProcCount > 0 ? 'text-rose-400' : ''" />
            </div>
            <div class="mt-1 text-[20px] font-semibold tabular-nums">
              <span :class="lockWaitingProcCount > 0 ? 'text-rose-400' : ''">{{ lockWaitingProcCount }}</span>
              <span class="text-[13px] text-[var(--text-muted)] font-normal"> / {{ snapshot.processes.length }}</span>
            </div>
          </button>
        </div>

        <!-- 状态提示条 -->
        <div
          v-if="!hasRealLock"
          class="px-3 py-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 text-emerald-500 text-[12px] flex items-center gap-2 shrink-0"
        >
          <CheckCircle2 class="w-4 h-4 shrink-0" />
          <span>
            {{
              snapshot.openTables.length > 0 || snapshot.activeTrx.length > 0
                ? '未检测到锁阻塞或 MDL 等锁；当前仅存在正常执行中的 SQL/事务（In_use 代表正被读写，不等于锁死）。'
                : '当前范围未检测到明显表级锁、InnoDB 锁等待或 MDL 阻塞。'
            }}
          </span>
        </div>

        <!-- 子标签切换栏 -->
        <div class="flex flex-wrap items-center justify-between gap-2 shrink-0">
          <div class="flex items-center gap-1 text-[12px]">
            <button
              v-for="item in [
                { id: 'waits', label: `阻塞链 (${snapshot.lockWaits.length})` },
                { id: 'open', label: `占用表 (${snapshot.openTables.length})` },
                { id: 'trx', label: `活跃事务 (${snapshot.activeTrx.length})` },
                { id: 'procs', label: `会话列表 (${visibleProcesses.length})` },
              ]"
              :key="item.id"
              type="button"
              class="px-2.5 py-1 rounded-md cursor-pointer transition-colors"
              :class="
                subTab === item.id
                  ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium'
                  : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
              "
              @click="selectSubTab(item.id as SubTab)"
            >
              {{ item.label }}
            </button>
          </div>
          <div class="flex items-center gap-3 text-[11.5px]">
            <label
              v-if="subTab === 'procs'"
              class="inline-flex items-center gap-1.5 text-[var(--text-secondary)] cursor-pointer select-none"
            >
              <input v-model="hideIdleSleep" type="checkbox" class="accent-[var(--brand)]" />
              <span>
                隐藏普通 Sleep 连接
                <template v-if="hiddenSleepCount > 0">（已隐藏 {{ hiddenSleepCount }}）</template>
              </span>
            </label>
            <span v-if="isReadOnly" class="text-emerald-500">
              只读保护中：可复制 KILL 语句；若需直接终止线程请先在顶部解锁只读
            </span>
          </div>
        </div>

        <!-- 详情列表区 -->
        <div class="flex-1 min-h-0 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-auto scroller">
          <!-- 1. 阻塞链 -->
          <template v-if="subTab === 'waits'">
            <div v-if="snapshot.lockWaits.length === 0" class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)] p-8">
              当前暂无 InnoDB 行锁/间隙锁等待阻塞记录
            </div>
            <table v-else class="data-grid">
              <thead>
                <tr>
                  <th class="w-20">等待(s)</th>
                  <th class="w-24">阻塞线程</th>
                  <th class="w-60">阻塞者 SQL</th>
                  <th class="w-24">被阻塞线程</th>
                  <th class="w-60">等待者 SQL</th>
                  <th class="w-44">锁表 / 锁模式</th>
                  <th class="w-52 text-right">操作（针对阻塞者）</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="(w, i) in snapshot.lockWaits" :key="i">
                  <td class="mono tabular-nums font-semibold text-rose-400">{{ w.waitSeconds }}s</td>
                  <td class="mono tabular-nums font-semibold text-rose-400">#{{ w.blockingThreadId }}</td>
                  <td
                    class="mono text-[12px] cursor-pointer hover:underline"
                    :title="w.blockingQuery || '空闲未提交事务 (Sleep)'"
                    @click="inspectText(`阻塞者线程 #${w.blockingThreadId} SQL`, w.blockingQuery, w)"
                  >
                    {{ w.blockingQuery || '(Sleep 未提交事务)' }}
                  </td>
                  <td class="mono tabular-nums">#{{ w.waitingThreadId }}</td>
                  <td
                    class="mono text-[12px] cursor-pointer hover:underline"
                    :title="w.waitingQuery"
                    @click="inspectText(`等待者线程 #${w.waitingThreadId} SQL`, w.waitingQuery, w)"
                  >
                    {{ w.waitingQuery || '—' }}
                  </td>
                  <td class="mono text-[11.5px]" :title="`${w.lockSchema}.${w.lockTable} ${w.lockMode} ${w.lockData}`">
                    {{ w.lockSchema ? `${w.lockSchema}.${w.lockTable}` : w.lockTable }}
                    <span class="text-[var(--text-muted)]">({{ w.lockMode || w.lockType }})</span>
                  </td>
                  <td class="text-right">
                    <div class="inline-flex items-center justify-end gap-1">
                      <button
                        type="button"
                        class="btn btn-sm py-0.5 px-1.5 text-[11px]"
                        title="复制 KILL 语句"
                        @click="copyKillSql(w.blockingThreadId, true)"
                      >
                        <Copy class="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        class="btn btn-sm py-0.5 px-2 text-[11px]"
                        :disabled="isReadOnly || !w.blockingThreadId"
                        :title="isReadOnly ? '只读保护中，请先解锁只读' : '中止阻塞者当前 SQL (KILL QUERY)'"
                        @click="requestKillSession(w.blockingThreadId, false, w.blockingQuery)"
                      >
                        <Square class="w-3 h-3" />
                        <span>停查询</span>
                      </button>
                      <button
                        type="button"
                        class="btn btn-danger btn-sm py-0.5 px-2 text-[11px]"
                        :disabled="isReadOnly || !w.blockingThreadId"
                        :title="isReadOnly ? '只读保护中，请先解锁只读' : '断开阻塞者会话并回滚事务 (KILL)'"
                        @click="requestKillSession(w.blockingThreadId, true, w.blockingQuery)"
                      >
                        <PowerOff class="w-3 h-3" />
                        <span>断开</span>
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </template>

          <!-- 2. SHOW OPEN TABLES -->
          <template v-else-if="subTab === 'open'">
            <div v-if="snapshot.openTables.length === 0" class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)] p-8">
              当前没有 In_use &gt; 0 的正在打开/占用表记录
            </div>
            <table v-else class="data-grid">
              <thead>
                <tr>
                  <th class="w-14 text-center">#</th>
                  <th class="w-56">数据库</th>
                  <th>表名</th>
                  <th class="w-28 text-right">In_use</th>
                  <th class="w-28 text-right">Name_locked</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="(t, i) in snapshot.openTables" :key="`${t.database}.${t.table}.${i}`">
                  <td class="text-center mono tabular-nums text-[11px] text-[var(--text-muted)]">{{ i + 1 }}</td>
                  <td class="mono">{{ t.database }}</td>
                  <td class="mono font-medium">{{ t.table }}</td>
                  <td class="mono tabular-nums text-right text-amber-500 font-semibold">{{ t.inUse }}</td>
                  <td class="mono tabular-nums text-right" :class="t.nameLocked > 0 ? 'text-rose-400 font-semibold' : 'text-[var(--text-muted)]'">
                    {{ t.nameLocked }}
                  </td>
                </tr>
              </tbody>
            </table>
          </template>

          <!-- 3. 活跃事务 -->
          <template v-else-if="subTab === 'trx'">
            <div v-if="snapshot.activeTrx.length === 0" class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)] p-8">
              当前暂无活跃 InnoDB 事务（INNODB_TRX 为空）
            </div>
            <table v-else class="data-grid">
              <thead>
                <tr>
                  <th class="w-24">线程 ID</th>
                  <th class="w-28">状态</th>
                  <th class="w-20">持续(s)</th>
                  <th class="w-36">所属库</th>
                  <th class="w-36">锁表/行/改</th>
                  <th>当前 SQL</th>
                  <th class="w-40 text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="t in snapshot.activeTrx" :key="t.trxId">
                  <td class="mono tabular-nums font-medium">#{{ t.threadId }}</td>
                  <td>
                    <span
                      class="px-1.5 py-0.5 rounded text-[10.5px] font-medium"
                      :class="t.trxState === 'LOCK WAIT' ? 'bg-rose-500/15 text-rose-400' : 'bg-sky-500/15 text-sky-400'"
                    >
                      {{ t.trxState }}
                    </span>
                  </td>
                  <td class="mono tabular-nums" :class="t.durationSecs >= 10 ? 'text-amber-500 font-semibold' : ''">
                    {{ t.durationSecs }}s
                  </td>
                  <td class="mono text-[12px]">{{ t.db || '—' }}</td>
                  <td class="mono tabular-nums text-[11.5px] text-[var(--text-secondary)]">
                    {{ t.tablesLocked }} / {{ t.rowsLocked }} / {{ t.rowsModified }}
                  </td>
                  <td
                    class="mono text-[12px] cursor-pointer hover:underline"
                    :title="t.query || 'Sleep 未提交事务'"
                    @click="inspectText(`事务 ${t.trxId} (线程 #${t.threadId}) SQL`, t.query, t)"
                  >
                    {{ t.query || '(Sleep 未提交事务)' }}
                  </td>
                  <td class="text-right">
                    <div class="inline-flex items-center justify-end gap-1">
                      <button
                        type="button"
                        class="btn btn-sm py-0.5 px-1.5 text-[11px]"
                        title="复制 KILL 语句"
                        @click="copyKillSql(t.threadId, true)"
                      >
                        <Copy class="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        class="btn btn-danger btn-sm py-0.5 px-2 text-[11px]"
                        :disabled="isReadOnly || !t.threadId"
                        :title="isReadOnly ? '只读保护中，请先解锁只读' : '断开该事务会话 (KILL)'"
                        @click="requestKillSession(t.threadId, true, t.query)"
                      >
                        <PowerOff class="w-3 h-3" />
                        <span>断开会话</span>
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </template>

          <!-- 4. 会话列表 SHOW FULL PROCESSLIST -->
          <template v-else>
            <div v-if="visibleProcesses.length === 0" class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)] p-8">
              {{
                snapshot.processes.length > 0 && hideIdleSleep
                  ? `当前仅有 ${snapshot.processes.length} 条普通 Sleep 空闲连接（已自动隐藏，可取消右上勾选查看）`
                  : '当前范围内无可见活跃会话'
              }}
            </div>
            <table v-else class="data-grid">
              <thead>
                <tr>
                  <th class="w-24">线程 ID</th>
                  <th class="w-40">用户 / 来源</th>
                  <th class="w-36">库</th>
                  <th class="w-20">耗时(s)</th>
                  <th class="w-52">状态 (State)</th>
                  <th>SQL (Info)</th>
                  <th class="w-52 text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="p in visibleProcesses"
                  :key="p.id"
                  :class="p.isLockWaiting ? 'bg-rose-500/8' : ''"
                >
                  <td class="mono tabular-nums font-medium">#{{ p.id }}</td>
                  <td class="mono text-[11.5px]" :title="`${p.user}@${p.host}`">{{ p.user }}@{{ p.host }}</td>
                  <td class="mono text-[12px]">{{ p.db || '—' }}</td>
                  <td class="mono tabular-nums" :class="p.timeSecs >= 5 ? 'text-amber-500 font-semibold' : ''">
                    {{ p.timeSecs }}s
                  </td>
                  <td
                    class="text-[12px]"
                    :class="p.isLockWaiting ? 'text-rose-400 font-medium' : 'text-[var(--text-secondary)]'"
                    :title="p.state || p.command"
                  >
                    {{ p.state || p.command }}
                  </td>
                  <td class="mono text-[12px]">
                    <div class="flex items-center justify-between gap-1 min-w-0">
                      <span class="truncate-line" :title="p.info">{{ p.info || '—' }}</span>
                      <button
                        v-if="p.info"
                        type="button"
                        class="p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] shrink-0 cursor-pointer"
                        title="查看完整 SQL"
                        @click="inspectText(`线程 #${p.id} SQL`, p.info, p)"
                      >
                        <Eye class="w-3 h-3" />
                      </button>
                    </div>
                  </td>
                  <td class="text-right">
                    <div class="inline-flex items-center justify-end gap-1">
                      <button
                        type="button"
                        class="btn btn-sm py-0.5 px-1.5 text-[11px]"
                        title="复制 KILL QUERY 语句"
                        @click="copyKillSql(p.id, false)"
                      >
                        <Copy class="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        class="btn btn-sm py-0.5 px-2 text-[11px]"
                        :disabled="isReadOnly"
                        :title="isReadOnly ? '只读保护中，请先解锁只读' : '中止当前 SQL (KILL QUERY)'"
                        @click="requestKillSession(p.id, false, p.info)"
                      >
                        <Square class="w-3 h-3" />
                        <span>停查询</span>
                      </button>
                      <button
                        type="button"
                        class="btn btn-danger btn-sm py-0.5 px-2 text-[11px]"
                        :disabled="isReadOnly"
                        :title="isReadOnly ? '只读保护中，请先解锁只读' : '断开整条连接 (KILL)'"
                        @click="requestKillSession(p.id, true, p.info)"
                      >
                        <PowerOff class="w-3 h-3" />
                        <span>断开</span>
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </template>
        </div>
      </template>
    </div>

    <CellInspectorDrawer
      v-if="inspectSql"
      :title="inspectSql.title"
      :raw-text="inspectSql.rawText"
      :row-json="inspectSql.rowJson"
      @close="inspectSql = null"
    />
  </div>
</template>
