<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import {
  Search,
  RefreshCw,
  Terminal,
  Table2,
  Eye,
  Wrench,
  Loader2,
  Database,
  Code2,
  Play,
  ShieldAlert,
} from '@lucide/vue'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { MysqlRoutineMeta, MysqlTableMeta } from '../../types/db'
import { quoteSqlIdent } from '../../utils/sql'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const keyword = ref('')
const kindFilter = ref<'all' | 'table' | 'view' | 'routine'>('all')
const selectedKey = ref<string | null>(null)
const listScrollRef = ref<HTMLElement | null>(null)
const listScrollTop = ref(0)
const listViewportHeight = ref(480)

const DB_ROW_HEIGHT = 38
const DB_OVERSCAN = 12

const conn = computed(() => connStore.getConn(props.tab.connId))
const dbName = computed(() => props.tab.database || '')
const rt = computed(() => connStore.runtime[props.tab.connId])
const allTables = computed<MysqlTableMeta[]>(() =>
  dbName.value ? (rt.value?.tablesByDb[dbName.value] ?? []) : [],
)
const allRoutines = computed<MysqlRoutineMeta[]>(() =>
  dbName.value ? (rt.value?.routinesByDb[dbName.value] ?? []) : [],
)
const loadingTables = computed(() =>
  dbName.value ? Boolean(rt.value?.loadingTablesByDb[dbName.value]) : false,
)
const loadingRoutines = computed(() =>
  dbName.value ? Boolean(rt.value?.loadingRoutinesByDb[dbName.value]) : false,
)
const loading = computed(() => loadingTables.value || loadingRoutines.value)
const errorMsg = computed(() =>
  dbName.value ? (rt.value?.tableErrorByDb[dbName.value] ?? '') : '',
)

function isView(tbl: MysqlTableMeta): boolean {
  return tbl.tableType.toUpperCase().includes('VIEW')
}

interface UnifiedDbItem {
  key: string
  kind: 'table' | 'view' | 'procedure' | 'function'
  name: string
  badge: string
  comment: string
  rawTable?: MysqlTableMeta
  rawRoutine?: MysqlRoutineMeta
}

const baseTableCount = computed(() => allTables.value.filter((t) => !isView(t)).length)
const viewCount = computed(() => allTables.value.filter((t) => isView(t)).length)
const routineCount = computed(() => allRoutines.value.length)

const allItems = computed<UnifiedDbItem[]>(() => {
  const tableItems: UnifiedDbItem[] = allTables.value.map((tbl) => {
    const view = isView(tbl)
    return {
      key: `${view ? 'view' : 'table'}:${tbl.name}`,
      kind: view ? 'view' : 'table',
      name: tbl.name,
      badge: view ? 'VIEW' : 'TABLE',
      comment: tbl.comment,
      rawTable: tbl,
    }
  })
  const routineItems: UnifiedDbItem[] = allRoutines.value.map((r) => {
    const isFunc = r.routineType.toUpperCase() === 'FUNCTION'
    const extra = r.comment || (r.definer ? `Definer: ${r.definer}` : '')
    return {
      key: `${isFunc ? 'function' : 'procedure'}:${r.name}`,
      kind: isFunc ? 'function' : 'procedure',
      name: r.name,
      badge: isFunc ? 'FUNC' : 'PROC',
      comment: extra,
      rawRoutine: r,
    }
  })
  return [...tableItems, ...routineItems]
})

const filteredItems = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return allItems.value.filter((item) => {
    if (kindFilter.value === 'table' && item.kind !== 'table') return false
    if (kindFilter.value === 'view' && item.kind !== 'view') return false
    if (kindFilter.value === 'routine' && item.kind !== 'procedure' && item.kind !== 'function') {
      return false
    }
    if (!kw) return true
    return (
      item.name.toLowerCase().includes(kw) ||
      item.comment.toLowerCase().includes(kw)
    )
  })
})

const virtualDbWindow = computed(() => {
  const rows = filteredItems.value
  const total = rows.length
  if (total <= 100) {
    return {
      topPad: 0,
      bottomPad: 0,
      items: rows.map((item, idx) => ({ idx, item })),
    }
  }
  const viewH = Math.max(240, listViewportHeight.value)
  const start = Math.max(0, Math.floor(listScrollTop.value / DB_ROW_HEIGHT) - DB_OVERSCAN)
  const visibleCount = Math.ceil(viewH / DB_ROW_HEIGHT) + DB_OVERSCAN * 2
  const end = Math.min(total, start + visibleCount)
  const items: Array<{ idx: number; item: UnifiedDbItem }> = []
  for (let i = start; i < end; i++) {
    items.push({ idx: i, item: rows[i] })
  }
  return {
    topPad: start * DB_ROW_HEIGHT,
    bottomPad: (total - end) * DB_ROW_HEIGHT,
    items,
  }
})

function onListScroll(e: Event) {
  const el = e.target as HTMLElement | null
  if (!el) return
  listScrollTop.value = el.scrollTop
  listViewportHeight.value = el.clientHeight
}

watch([keyword, kindFilter, dbName], () => {
  listScrollTop.value = 0
  void nextTick(() => {
    const el = listScrollRef.value
    if (el) {
      el.scrollTop = 0
      listViewportHeight.value = el.clientHeight || 480
    }
  })
})

async function ensureLoaded(forceRefresh = false) {
  if (!dbName.value) return
  const tasks: Promise<unknown>[] = []
  if (forceRefresh || (!rt.value?.tablesByDb[dbName.value] && !loadingTables.value)) {
    tasks.push(connStore.loadMysqlTables(props.tab.connId, dbName.value))
  }
  if (forceRefresh || (!rt.value?.routinesByDb[dbName.value] && !loadingRoutines.value)) {
    tasks.push(connStore.loadMysqlRoutines(props.tab.connId, dbName.value))
  }
  await Promise.all(tasks)
}

onMounted(() => {
  ensureLoaded(false)
})

watch(
  () => [props.tab.connId, props.tab.database],
  () => {
    keyword.value = ''
    kindFilter.value = 'all'
    selectedKey.value = null
    ensureLoaded(false)
  },
)

function openTableData(tbl: MysqlTableMeta) {
  if (!dbName.value) return
  wsStore.openOrFocusTab({
    kind: 'mysql-table',
    title: tbl.name,
    connId: props.tab.connId,
    database: dbName.value,
    table: tbl.name,
    isView: isView(tbl),
  })
}

function openTableStructure(tbl: MysqlTableMeta) {
  if (!dbName.value) return
  const view = isView(tbl)
  wsStore.openOrFocusTab({
    kind: 'mysql-structure',
    title: `${view ? '视图' : '结构'} · ${tbl.name}`,
    connId: props.tab.connId,
    database: dbName.value,
    table: tbl.name,
    isView: view,
  })
}

function openSelectQuery(tbl: MysqlTableMeta) {
  if (!dbName.value) return
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${tbl.name}`,
    connId: props.tab.connId,
    database: dbName.value,
    initialSql: `SELECT * FROM ${quoteSqlIdent(dbName.value)}.${quoteSqlIdent(tbl.name)} LIMIT 100;`,
  })
}

function openRoutineSource(r: MysqlRoutineMeta) {
  if (!dbName.value) return
  const rType = r.routineType.toUpperCase() === 'FUNCTION' ? 'FUNCTION' : 'PROCEDURE'
  wsStore.openOrFocusTab({
    kind: 'mysql-routine',
    title: `${rType === 'FUNCTION' ? '函数' : '过程'} · ${r.name}`,
    connId: props.tab.connId,
    database: dbName.value,
    routineName: r.name,
    routineType: rType,
  })
}

function openRoutineCallSql(r: MysqlRoutineMeta) {
  if (!dbName.value) return
  const isFunc = r.routineType.toUpperCase() === 'FUNCTION'
  const fullName = `${quoteSqlIdent(dbName.value)}.${quoteSqlIdent(r.name)}`
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${r.name}`,
    connId: props.tab.connId,
    database: dbName.value,
    initialSql: isFunc ? `SELECT ${fullName}();` : `CALL ${fullName}();`,
  })
}

function handleRowDblClick(item: UnifiedDbItem) {
  if (item.rawTable) openTableData(item.rawTable)
  else if (item.rawRoutine) openRoutineSource(item.rawRoutine)
}

function openNewDbSql() {
  if (!dbName.value) return
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${dbName.value}`,
    connId: props.tab.connId,
    database: dbName.value,
  })
}

function openDbLocks() {
  if (!dbName.value) return
  wsStore.openOrFocusTab({
    kind: 'mysql-locks',
    title: `锁表 · ${dbName.value}`,
    connId: props.tab.connId,
    database: dbName.value,
  })
}

function openRowContextMenu(e: MouseEvent, item: UnifiedDbItem) {
  selectedKey.value = item.key
  if (item.rawTable) {
    const tbl = item.rawTable
    const view = isView(tbl)
    wsStore.openContextMenu(e, [
      {
        label: view ? '浏览视图数据' : '浏览表数据',
        action: () => openTableData(tbl),
      },
      {
        label: view ? '查看视图定义 SQL' : '查看表结构与 DDL',
        action: () => openTableStructure(tbl),
      },
      {
        label: '新建 SELECT * 查询',
        action: () => openSelectQuery(tbl),
      },
      { divider: true },
      {
        label: view ? '复制视图名' : '复制表名',
        action: async () => {
          await navigator.clipboard.writeText(`${dbName.value}.${tbl.name}`)
          connStore.notify('success', view ? '已复制视图名' : '已复制表名')
        },
      },
    ])
    return
  }

  if (item.rawRoutine) {
    const r = item.rawRoutine
    wsStore.openContextMenu(e, [
      {
        label: '查看定义源码',
        action: () => openRoutineSource(r),
      },
      {
        label: '生成调用 SQL',
        action: () => openRoutineCallSql(r),
      },
      { divider: true },
      {
        label: '复制对象名',
        action: async () => {
          await navigator.clipboard.writeText(`${dbName.value}.${r.name}`)
          connStore.notify('success', '已复制对象名')
        },
      },
    ])
  }
}
</script>

<template>
  <div class="flex flex-col h-full min-h-0">
    <!-- 顶部工具栏 -->
    <div class="h-9 px-3 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] shrink-0">
      <div class="flex items-center gap-2 min-w-0 flex-1">
        <div class="inline-flex items-center gap-1.5 text-[12px] font-medium shrink-0">
          <Database class="w-3.5 h-3.5 text-[var(--brand)]" />
          <span class="mono">{{ dbName }}</span>
        </div>

        <div class="relative w-64 max-w-full">
          <Search class="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            v-model="keyword"
            type="search"
            placeholder="搜索表、视图、存储过程或注释..."
            class="field-input pl-8 py-1 text-[12px]"
          />
        </div>

        <div class="flex items-center gap-1 text-[11.5px] shrink-0">
          <button
            v-for="opt in [
              { id: 'all', label: `全部 (${allItems.length})` },
              { id: 'table', label: `表 (${baseTableCount})` },
              { id: 'view', label: `视图 (${viewCount})` },
              { id: 'routine', label: `存储过程 (${routineCount})` },
            ]"
            :key="opt.id"
            type="button"
            class="px-2 py-0.5 rounded-md transition-colors cursor-pointer"
            :class="
              kindFilter === opt.id
                ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
            "
            @click="kindFilter = opt.id as 'all' | 'table' | 'view' | 'routine'"
          >
            {{ opt.label }}
          </button>
        </div>
      </div>

      <div class="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          class="btn btn-icon"
          :disabled="loading"
          title="刷新当前库表清单"
          aria-label="刷新当前库表清单"
          @click="ensureLoaded(true)"
        >
          <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
        </button>
        <button
          type="button"
          class="btn btn-sm"
          title="查询当前库锁表、阻塞链与活跃事务"
          @click="openDbLocks"
        >
          <ShieldAlert class="w-3.5 h-3.5 text-rose-400" />
          <span>锁表排查</span>
        </button>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          title="在此库新建 SQL 查询"
          @click="openNewDbSql"
        >
          <Terminal class="w-3.5 h-3.5" />
          <span>新建 SQL</span>
        </button>
      </div>
    </div>

    <!-- 主体列表区 -->
    <div ref="listScrollRef" class="flex-1 overflow-auto scroller bg-[var(--bg-app)]" @scroll="onListScroll">
      <div
        v-if="loading && allItems.length === 0"
        class="h-full flex items-center justify-center gap-2 text-[12.5px] text-[var(--text-muted)]"
      >
        <Loader2 class="w-4 h-4 animate-spin text-[var(--brand)]" />
        <span>正在读取 {{ dbName }} 对象清单...</span>
      </div>

      <div
        v-else-if="errorMsg"
        class="m-4 p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] flex items-center justify-between gap-3 text-[12.5px]"
      >
        <span class="break-all">{{ errorMsg }}</span>
        <button type="button" class="btn btn-sm shrink-0" @click="ensureLoaded(true)">
          重试
        </button>
      </div>

      <div
        v-else-if="allItems.length === 0"
        class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)]"
      >
        数据库 {{ dbName }} 暂无表、视图或存储过程
      </div>

      <div
        v-else-if="filteredItems.length === 0"
        class="h-full flex items-center justify-center text-[12.5px] text-[var(--text-muted)]"
      >
        {{ keyword ? `没有匹配「${keyword}」的对象` : '当前分类下暂无对象' }}
      </div>

      <table v-else class="data-grid">
        <thead>
          <tr>
            <th class="w-12 text-center">#</th>
            <th class="w-72">对象名称</th>
            <th class="w-24">类型</th>
            <th>注释 / 说明</th>
            <th class="w-48 text-right">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="virtualDbWindow.topPad > 0" aria-hidden="true">
            <td
              colspan="5"
              :style="{ height: `${virtualDbWindow.topPad}px`, padding: 0, border: 'none', background: 'transparent' }"
            />
          </tr>
          <tr
            v-for="{ idx, item } in virtualDbWindow.items"
            :key="item.key"
            class="cursor-pointer"
            :class="selectedKey === item.key ? 'bg-[var(--brand)]/10' : ''"
            @click="selectedKey = item.key"
            @dblclick="handleRowDblClick(item)"
            @contextmenu="openRowContextMenu($event, item)"
          >
            <td class="text-center text-[var(--text-muted)] tabular-nums mono text-[11px]">
              {{ idx + 1 }}
            </td>
            <td class="mono font-medium">
              <span class="inline-flex items-center gap-1.5 min-w-0">
                <Eye v-if="item.kind === 'view'" class="w-3.5 h-3.5 text-amber-500 shrink-0" />
                <Code2
                  v-else-if="item.kind === 'procedure'"
                  class="w-3.5 h-3.5 text-indigo-400 shrink-0"
                />
                <Code2
                  v-else-if="item.kind === 'function'"
                  class="w-3.5 h-3.5 text-teal-500 shrink-0"
                />
                <Table2 v-else class="w-3.5 h-3.5 text-[var(--brand)] shrink-0" />
                <span class="truncate-line" :title="item.name">{{ item.name }}</span>
              </span>
            </td>
            <td>
              <span
                class="px-1.5 py-0.5 rounded text-[10.5px] font-medium"
                :class="
                  item.kind === 'view'
                    ? 'bg-amber-500/15 text-amber-500'
                    : item.kind === 'procedure'
                      ? 'bg-indigo-500/15 text-indigo-400'
                      : item.kind === 'function'
                        ? 'bg-teal-500/15 text-teal-400'
                        : 'bg-[var(--bg-elevated)] text-[var(--text-secondary)]'
                "
              >
                {{ item.badge }}
              </span>
            </td>
            <td class="text-[var(--text-secondary)]" :title="item.comment">
              {{ item.comment || '—' }}
            </td>
            <td class="text-right" @click.stop>
              <div v-if="item.rawTable" class="inline-flex items-center justify-end gap-1">
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11px]"
                  :title="item.kind === 'view' ? '浏览视图数据' : '浏览表数据'"
                  @click="openTableData(item.rawTable)"
                >
                  数据
                </button>
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11px]"
                  :title="item.kind === 'view' ? '查看视图定义 SQL' : '查看表结构与 DDL'"
                  @click="openTableStructure(item.rawTable)"
                >
                  <Wrench class="w-3 h-3" />
                  <span>{{ item.kind === 'view' ? '定义' : '结构' }}</span>
                </button>
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-1.5 text-[11px]"
                  title="新建 SELECT * 查询"
                  @click="openSelectQuery(item.rawTable)"
                >
                  <Terminal class="w-3 h-3" />
                </button>
              </div>
              <div v-else-if="item.rawRoutine" class="inline-flex items-center justify-end gap-1">
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11px]"
                  title="查看定义源码"
                  @click="openRoutineSource(item.rawRoutine)"
                >
                  <Code2 class="w-3 h-3" />
                  <span>源码</span>
                </button>
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11px]"
                  title="打开调用 SQL 模板"
                  @click="openRoutineCallSql(item.rawRoutine)"
                >
                  <Play class="w-3 h-3" />
                  <span>调用 SQL</span>
                </button>
              </div>
            </td>
          </tr>
          <tr v-if="virtualDbWindow.bottomPad > 0" aria-hidden="true">
            <td
              colspan="5"
              :style="{ height: `${virtualDbWindow.bottomPad}px`, padding: 0, border: 'none', background: 'transparent' }"
            />
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 底部状态栏 -->
    <div class="flex items-center justify-between px-3 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[11.5px] text-[var(--text-secondary)] tabular-nums">
      <div class="flex items-center gap-3">
        <span>{{ conn?.name }} · {{ dbName }}</span>
        <span>
          表 {{ baseTableCount }} · 视图 {{ viewCount }} · 存储过程 {{ routineCount }}
          <template v-if="filteredItems.length !== allItems.length">
            （当前显示 {{ filteredItems.length }} 项）
          </template>
        </span>
      </div>
      <span class="text-[var(--text-muted)]">双击打开对象 · 右键更多操作</span>
    </div>
  </div>
</template>
