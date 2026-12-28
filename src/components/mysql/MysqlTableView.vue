<script setup lang="ts">
import { computed, markRaw, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  RefreshCw,
  Download,
  ChevronLeft,
  ChevronRight,
  Save,
  RotateCcw,
  Eye,
  ArrowUp,
  ArrowDown,
  Calculator,
  Square,
  FileCode2,
  Loader2,
  AlertCircle,
} from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { MysqlQueryResult } from '../../types/db'
import { buildInsertSql, quoteSqlIdent, toSqlLiteral } from '../../utils/sql'
import CellInspectorDrawer from '../CellInspectorDrawer.vue'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const isView = computed(() => {
  if (props.tab.isView) return true
  if (!props.tab.database || !props.tab.table) return false
  const list = connStore.runtime[props.tab.connId]?.tablesByDb[props.tab.database] ?? []
  const meta = list.find((t) => t.name === props.tab.table)
  return Boolean(meta && meta.tableType.toUpperCase().includes('VIEW'))
})

const whereClause = ref('')
const orderBy = ref('')
const page = ref(1)
const pageSize = ref(isView.value ? 50 : 100)
const loading = ref(false)
const cancelling = ref(false)
const activeQueryId = ref<string | null>(null)
const elapsedLiveMs = ref(0)
const lastTimedOut = ref(false)
const countingExact = ref(false)
const errorMsg = ref('')
const result = shallowRef<MysqlQueryResult | null>(null)

let requestSeq = 0
let elapsedTimer: ReturnType<typeof setInterval> | null = null
let queryStartAt = 0

// 单元格编辑暂存：key = `${rowIdx}\0${colIdx}`
const EDIT_KEY_SEP = '\0'
const pendingEdits = ref<Record<string, string | null>>({})
const editingCell = ref<{
  rowIdx: number
  colIdx: number
  colName: string
  value: string
  initialValue: string
  origWasNull: boolean
} | null>(null)

const selectedCell = ref<{ rowIdx: number; colIdx: number } | null>(null)
const inspectCell = ref<{ title: string; rawText: string; rowJson: string } | null>(null)
const sqlPreviewOpen = ref(false)
const columnWidths = ref<Record<string, number>>({})
let justResizedCol = false
let resizingCol: { name: string; startX: number; startW: number } | null = null

const conn = computed(() => connStore.getConn(props.tab.connId))
const hasPrimaryKey = computed(() => (result.value?.primaryKeys.length ?? 0) > 0)
const editCount = computed(() => Object.keys(pendingEdits.value).length)

watch(
  editCount,
  (cnt) => {
    wsStore.setTabDirty(props.tab.id, cnt > 0)
  },
  { immediate: true },
)

const currentSort = computed(() => {
  const raw = orderBy.value.trim()
  const m = raw.match(/^`?([^`\s]+)`?\s+(ASC|DESC)$/i)
  if (!m) return null
  return { col: m[1], dir: m[2].toUpperCase() as 'ASC' | 'DESC' }
})

function editKey(rowIdx: number, colIdx: number): string {
  return `${rowIdx}${EDIT_KEY_SEP}${colIdx}`
}

function makeQueryId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID()
  }
  return `tbl-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`
}

function stopElapsedTimer() {
  if (elapsedTimer !== null) {
    clearInterval(elapsedTimer)
    elapsedTimer = null
  }
}

function startElapsedTimer() {
  stopElapsedTimer()
  queryStartAt = Date.now()
  elapsedLiveMs.value = 0
  elapsedTimer = setInterval(() => {
    elapsedLiveMs.value = Date.now() - queryStartAt
  }, 100)
}

async function cancelLoad(silent = false) {
  const qid = activeQueryId.value
  if (!qid) return
  cancelling.value = true
  try {
    await api.cancelMysqlQuery(qid)
    if (!silent) {
      connStore.notify('info', '已发送停止查询指令，等待连接释放')
    }
  } catch (e) {
    if (!silent) {
      connStore.notify('warning', '停止查询失败', String(e))
    }
  } finally {
    cancelling.value = false
  }
}

function openViewDefinition() {
  if (!props.tab.database || !props.tab.table) return
  wsStore.openOrFocusTab({
    kind: 'mysql-structure',
    title: `${isView.value ? '视图' : '结构'} · ${props.tab.table}`,
    connId: props.tab.connId,
    database: props.tab.database,
    table: props.tab.table,
    isView: isView.value,
  })
}

async function loadData(overrideTimeoutSecs?: number) {
  if (!props.tab.database || !props.tab.table) return
  if (activeQueryId.value) {
    void cancelLoad(true)
  }

  const seq = ++requestSeq
  const qid = makeQueryId()
  activeQueryId.value = qid
  loading.value = true
  cancelling.value = false
  lastTimedOut.value = false
  errorMsg.value = ''
  pendingEdits.value = {}
  editingCell.value = null
  selectedCell.value = null
  startElapsedTimer()

  try {
    const res = await api.queryTableData({
      connId: props.tab.connId,
      database: props.tab.database,
      table: props.tab.table,
      whereClause: whereClause.value.trim() || undefined,
      orderBy: orderBy.value.trim() || undefined,
      page: page.value,
      pageSize: pageSize.value,
      isView: isView.value,
      queryId: qid,
      timeoutSecs: overrideTimeoutSecs,
    })
    if (seq !== requestSeq) return
    result.value = markRaw(res)
  } catch (e) {
    if (seq !== requestSeq) return
    const msg = String(e)
    errorMsg.value = msg
    lastTimedOut.value = msg.includes('超时')
  } finally {
    if (seq === requestSeq) {
      stopElapsedTimer()
      loading.value = false
      activeQueryId.value = null
    }
  }
}

async function loadExactCount() {
  if (!props.tab.database || !props.tab.table || !result.value) return
  countingExact.value = true
  try {
    const cnt = await api.countTableRows({
      connId: props.tab.connId,
      database: props.tab.database,
      table: props.tab.table,
      whereClause: whereClause.value.trim() || undefined,
    })
    if (result.value) {
      result.value = markRaw({
        ...result.value,
        totalCount: cnt,
        totalIsApprox: false,
      })
    }
  } catch (e) {
    connStore.notify('error', '精确统计失败', String(e))
  } finally {
    countingExact.value = false
  }
}

onMounted(() => loadData())
watch(() => [props.tab.connId, props.tab.database, props.tab.table], () => {
  page.value = 1
  pageSize.value = isView.value ? 50 : 100
  loadData()
})

function toggleSort(colName: string) {
  if (justResizedCol) {
    justResizedCol = false
    return
  }
  const cur = currentSort.value
  if (!cur || cur.col !== colName) {
    orderBy.value = `${quoteIdent(colName)} ASC`
  } else if (cur.dir === 'ASC') {
    orderBy.value = `${quoteIdent(colName)} DESC`
  } else {
    orderBy.value = ''
  }
  page.value = 1
  loadData()
}

function startColResize(colName: string, e: PointerEvent) {
  e.stopPropagation()
  e.preventDefault()
  resizingCol = {
    name: colName,
    startX: e.clientX,
    startW: columnWidths.value[colName] ?? 170,
  }
  window.addEventListener('pointermove', onColResizeMove)
  window.addEventListener('pointerup', stopColResize)
}

function onColResizeMove(e: PointerEvent) {
  if (!resizingCol) return
  const nextW = Math.min(600, Math.max(70, resizingCol.startW + (e.clientX - resizingCol.startX)))
  columnWidths.value[resizingCol.name] = nextW
  justResizedCol = true
}

function stopColResize() {
  resizingCol = null
  window.removeEventListener('pointermove', onColResizeMove)
  window.removeEventListener('pointerup', stopColResize)
}

onBeforeUnmount(() => {
  wsStore.setTabDirty(props.tab.id, false)
  stopColResize()
  stopElapsedTimer()
  if (activeQueryId.value) {
    void api.cancelMysqlQuery(activeQueryId.value).catch(() => {})
    activeQueryId.value = null
  }
})

function formatCellText(val: unknown): string {
  if (val === null || val === undefined) return 'NULL'
  return String(val)
}

function buildRowJson(rowIdx: number): string {
  if (!result.value) return '{}'
  const obj: Record<string, unknown> = {}
  const row = result.value.rows[rowIdx]
  result.value.columns.forEach((col, cIdx) => {
    obj[col.name] = displayCellValue(rowIdx, cIdx, row[cIdx])
  })
  return JSON.stringify(obj, null, 2)
}

function openCellInspector(rowIdx: number, colIdx: number) {
  if (!result.value) return
  const col = result.value.columns[colIdx]
  const val = displayCellValue(rowIdx, colIdx, result.value.rows[rowIdx][colIdx])
  const raw = val === null || val === undefined ? 'NULL' : String(val)
  inspectCell.value = {
    title: `字段详情：${col.name}（第 ${(page.value - 1) * pageSize.value + rowIdx + 1} 行）`,
    rawText: raw,
    rowJson: buildRowJson(rowIdx),
  }
}

function startEditCell(rowIdx: number, colIdx: number, colName: string, origVal: unknown) {
  if (!conn.value || conn.value.readOnly || !hasPrimaryKey.value) return
  const key = editKey(rowIdx, colIdx)
  const existing = key in pendingEdits.value ? pendingEdits.value[key] : origVal
  const initialValue = existing === null || existing === undefined ? '' : String(existing)
  editingCell.value = {
    rowIdx,
    colIdx,
    colName,
    value: initialValue,
    initialValue,
    origWasNull: origVal === null || origVal === undefined,
  }
}

function setEditCellNull() {
  if (!editingCell.value || !result.value) return
  const { rowIdx, colIdx, origWasNull } = editingCell.value
  const key = editKey(rowIdx, colIdx)
  if (origWasNull) {
    delete pendingEdits.value[key]
  } else {
    pendingEdits.value[key] = null
  }
  editingCell.value = null
}

function commitEditCell() {
  if (!editingCell.value || !result.value) return
  const { rowIdx, colIdx, value, initialValue, origWasNull } = editingCell.value
  const orig = result.value.rows[rowIdx][colIdx]
  const key = editKey(rowIdx, colIdx)

  if (origWasNull && value === initialValue && !(key in pendingEdits.value)) {
    // 原为 NULL 且未修改任何字符，保持 NULL 不变
    editingCell.value = null
    return
  }

  const origStr = orig === null || orig === undefined ? null : String(orig)
  if (origStr !== null && value === origStr) {
    delete pendingEdits.value[key]
  } else {
    pendingEdits.value[key] = value
  }
  editingCell.value = null
}

const sqlLiteral = toSqlLiteral
const quoteIdent = quoteSqlIdent

const generatedUpdateStatements = computed<string[]>(() => {
  if (!result.value || !props.tab.database || !props.tab.table || !hasPrimaryKey.value) return []
  const byRow: Record<number, Record<number, string | null>> = {}
  for (const [k, val] of Object.entries(pendingEdits.value)) {
    const [rStr, cStr] = k.split(EDIT_KEY_SEP)
    const rIdx = Number(rStr)
    const cIdx = Number(cStr)
    if (!byRow[rIdx]) byRow[rIdx] = {}
    byRow[rIdx][cIdx] = val
  }

  const colIndexMap: Record<string, number> = {}
  result.value.columns.forEach((c, i) => {
    colIndexMap[c.name] = i
  })

  const fullTbl = `${quoteIdent(props.tab.database)}.${quoteIdent(props.tab.table)}`
  const stmts: string[] = []
  for (const [rIdxStr, changes] of Object.entries(byRow)) {
    const row = result.value.rows[Number(rIdxStr)]
    const sets = Object.entries(changes)
      .map(([cIdxStr, v]) => {
        const colName = result.value!.columns[Number(cIdxStr)].name
        return `${quoteIdent(colName)} = ${sqlLiteral(v)}`
      })
      .join(', ')
    const wheres = result.value.primaryKeys
      .map((pk) => {
        const idx = colIndexMap[pk]
        return `${quoteIdent(pk)} = ${sqlLiteral(row[idx])}`
      })
      .join(' AND ')
    stmts.push(`UPDATE ${fullTbl} SET ${sets} WHERE ${wheres} LIMIT 1;`)
  }
  return stmts
})

const generatedUpdateSql = computed(() => generatedUpdateStatements.value.join('\n'))

async function submitEdits() {
  const stmts = generatedUpdateStatements.value
  if (stmts.length === 0 || !conn.value) return
  const run = async (force: boolean) => {
    for (const stmt of stmts) {
      const res = await api.executeMysqlSql({
        connId: props.tab.connId,
        database: props.tab.database,
        sql: stmt,
        forceDangerous: force,
      })
      if (res.requiresConfirm && !force) {
        wsStore.requestConfirm({
          title: '确认提交表数据修改？',
          description: res.dangerReason || '即将更新数据库记录',
          detailCode: generatedUpdateSql.value,
          confirmLabel: '确认提交更新',
          dangerEnv: conn.value?.env === 'prod',
          connName: conn.value?.name,
          onConfirm: async () => {
            await run(true)
          },
        })
        return
      }
    }
    connStore.notify('success', '表数据更新成功')
    sqlPreviewOpen.value = false
    await loadData()
  }

  try {
    await run(false)
  } catch (e) {
    connStore.notify('error', '提交修改失败', String(e))
  }
}

function exportCsv() {
  if (!result.value || !props.tab.table) return
  const headers = result.value.columns.map((c) => `"${c.name.replace(/"/g, '""')}"`).join(',')
  const lines = result.value.rows.map((row) =>
    row
      .map((v) => {
        if (v === null || v === undefined) return ''
        return `"${String(v).replace(/"/g, '""')}"`
      })
      .join(','),
  )
  const blob = new Blob(['\uFEFF' + [headers, ...lines].join('\n')], {
    type: 'text/csv;charset=utf-8',
  })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `${props.tab.table}_page${page.value}.csv`
  a.click()
  URL.revokeObjectURL(url)
}

function displayCellValue(rowIdx: number, colIdx: number, origVal: unknown) {
  const key = editKey(rowIdx, colIdx)
  return key in pendingEdits.value ? pendingEdits.value[key] : origVal
}

function openTableCellContextMenu(e: MouseEvent, rIdx: number, cIdx: number) {
  if (!result.value) return
  selectedCell.value = { rowIdx: rIdx, colIdx: cIdx }
  const cols = result.value.columns
  const col = cols[cIdx]
  const row = result.value.rows[rIdx]
  const origVal = row[cIdx]
  const curVal = displayCellValue(rIdx, cIdx, origVal)
  const cellText = formatCellText(curVal)
  const canEdit = Boolean(conn.value && !conn.value.readOnly && hasPrimaryKey.value)

  const currentRowValues = cols.map((_, idx) => displayCellValue(rIdx, idx, row[idx]))
  const fullTable =
    props.tab.database && props.tab.table
      ? `${quoteIdent(props.tab.database)}.${quoteIdent(props.tab.table)}`
      : quoteIdent(props.tab.table || 'table')

  wsStore.openContextMenu(e, [
    {
      label: '查看大字段 / JSON',
      action: () => openCellInspector(rIdx, cIdx),
    },
    { divider: true },
    {
      label: '复制字段值',
      action: async () => {
        await navigator.clipboard.writeText(cellText)
        connStore.notify('success', '已复制字段值')
      },
    },
    {
      label: '复制整行 JSON',
      action: async () => {
        await navigator.clipboard.writeText(buildRowJson(rIdx))
        connStore.notify('success', '已复制整行 JSON')
      },
    },
    {
      label: '复制为 INSERT SQL',
      action: async () => {
        const sql = buildInsertSql(
          fullTable,
          cols.map((c) => c.name),
          currentRowValues,
        )
        await navigator.clipboard.writeText(sql)
        connStore.notify('success', '已复制 INSERT 语句')
      },
    },
    { divider: true },
    {
      label: '按此值筛选',
      action: () => {
        whereClause.value =
          curVal === null || curVal === undefined
            ? `${quoteIdent(col.name)} IS NULL`
            : `${quoteIdent(col.name)} = ${sqlLiteral(curVal)}`
        page.value = 1
        loadData()
      },
    },
    ...(canEdit
      ? [
          {
            label: '设为 NULL',
            disabled: curVal === null || curVal === undefined,
            action: () => {
              const k = editKey(rIdx, cIdx)
              if (origVal === null || origVal === undefined) {
                delete pendingEdits.value[k]
              } else {
                pendingEdits.value[k] = null
              }
            },
          },
        ]
      : []),
  ])
}
</script>

<template>
  <div class="flex flex-col h-full min-h-0">
    <!-- 顶部过滤工具栏 -->
    <div class="flex flex-wrap items-center gap-2 px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <span
        v-if="isView"
        class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] font-semibold bg-amber-500/15 text-amber-500 shrink-0"
        title="当前为数据库视图（默认单次预览限 15 秒 / 50 条）"
      >
        <Eye class="w-3 h-3" />
        <span>VIEW</span>
      </span>

      <div class="flex items-center gap-1.5 flex-1 min-w-[200px]">
        <span class="mono text-[11px] font-semibold text-[var(--text-muted)] shrink-0">WHERE</span>
        <input
          v-model="whereClause"
          type="text"
          :placeholder="isView ? '建议填写过滤条件减少扫描行数，如：id > 100' : '例如：status = 1 AND id > 100'"
          class="field-input mono py-1 text-[12px]"
          @keydown.enter="page = 1; loadData()"
        />
      </div>

      <div class="flex items-center gap-1.5 w-[200px]">
        <span class="mono text-[11px] font-semibold text-[var(--text-muted)] shrink-0">ORDER</span>
        <input
          v-model="orderBy"
          type="text"
          placeholder="例如：id DESC"
          class="field-input mono py-1 text-[12px]"
          @keydown.enter="page = 1; loadData()"
        />
      </div>

      <button type="button" class="btn btn-primary btn-sm" :disabled="loading" @click="page = 1; loadData()">
        <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
        <span>查询</span>
      </button>

      <button
        v-if="loading"
        type="button"
        class="btn btn-danger btn-sm"
        :disabled="cancelling"
        @click="cancelLoad(false)"
      >
        <Square class="w-3 h-3" />
        <span>{{ cancelling ? '停止中' : '停止' }}</span>
      </button>

      <button
        v-if="isView"
        type="button"
        class="btn btn-sm"
        title="查看视图定义 SQL"
        @click="openViewDefinition"
      >
        <FileCode2 class="w-3.5 h-3.5 text-amber-500" />
        <span>视图定义</span>
      </button>

      <button type="button" class="btn btn-sm" :disabled="!result?.rows.length" title="导出当前页 CSV" @click="exportCsv">
        <Download class="w-3.5 h-3.5" />
        <span>导出</span>
      </button>
    </div>

    <!-- 翻页/刷新时保留旧表并显示顶部进度条 -->
    <div
      v-if="loading && result"
      class="px-3 py-1 border-b border-[var(--border-subtle)] bg-[var(--brand)]/10 text-[11.5px] flex items-center justify-between gap-2"
    >
      <span class="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
        <Loader2 class="w-3.5 h-3.5 animate-spin text-[var(--brand)]" />
        <span>正在刷新{{ isView ? '视图' : '' }}数据… 已耗时 {{ (elapsedLiveMs / 1000).toFixed(1) }} s</span>
      </span>
      <button type="button" class="btn btn-danger btn-sm py-0.5 px-2 text-[11px]" @click="cancelLoad(false)">
        <Square class="w-3 h-3" />
        <span>停止查询</span>
      </button>
    </div>

    <!-- 错误条 -->
    <div
      v-if="errorMsg"
      class="m-3 p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] text-[12.5px] flex flex-wrap items-center justify-between gap-2"
    >
      <span class="inline-flex items-start gap-2 min-w-0 flex-1 break-all">
        <AlertCircle class="w-4 h-4 shrink-0 mt-0.5" />
        <span>{{ errorMsg }}</span>
      </span>
      <div class="flex items-center gap-1.5 shrink-0">
        <button
          v-if="isView"
          type="button"
          class="btn btn-sm"
          @click="openViewDefinition"
        >
          <FileCode2 class="w-3.5 h-3.5 text-amber-500" />
          <span>查看视图定义 SQL</span>
        </button>
        <button
          v-if="lastTimedOut || isView"
          type="button"
          class="btn btn-sm"
          @click="loadData(60)"
        >
          <RefreshCw class="w-3.5 h-3.5" />
          <span>放宽超时重试 (60s)</span>
        </button>
      </div>
    </div>

    <!-- 数据表主体 -->
    <div class="flex-1 overflow-auto scroller relative bg-[var(--bg-app)]">
      <div
        v-if="loading && !result"
        class="h-full flex flex-col items-center justify-center gap-3 p-10 text-center"
      >
        <div class="flex items-center gap-2 text-[13px] text-[var(--text-secondary)]">
          <Loader2 class="w-4 h-4 animate-spin text-[var(--brand)]" />
          <span>正在读取{{ isView ? '视图' : '' }}数据…</span>
          <span class="mono tabular-nums text-[var(--text-muted)]">
            已耗时 {{ (elapsedLiveMs / 1000).toFixed(1) }} s
          </span>
        </div>
        <p v-if="isView" class="text-[11.5px] text-[var(--text-muted)] m-0 max-w-md">
          数仓/关联视图首次执行可能较慢（默认 15s 自动保护熔断）。可随时停止查询或先查看视图定义 SQL 添加 WHERE 过滤。
        </p>
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="btn btn-danger btn-sm"
            :disabled="cancelling"
            @click="cancelLoad(false)"
          >
            <Square class="w-3 h-3" />
            <span>{{ cancelling ? '停止中...' : '停止查询' }}</span>
          </button>
          <button
            v-if="isView"
            type="button"
            class="btn btn-sm"
            @click="openViewDefinition"
          >
            <FileCode2 class="w-3.5 h-3.5 text-amber-500" />
            <span>先查看视图定义 SQL</span>
          </button>
        </div>
      </div>

      <div v-else-if="result && result.rows.length === 0" class="p-12 text-center text-[var(--text-muted)]">
        当前条件下无数据记录
      </div>

      <table v-else-if="result" class="data-grid">
        <thead>
          <tr>
            <th class="w-12 text-center">#</th>
            <th
              v-for="col in result.columns"
              :key="col.name"
              class="select-none cursor-pointer group"
              :style="{ width: `${columnWidths[col.name] ?? 170}px` }"
              :title="`${col.name} (${col.typeName}) · 点击切换排序，右缘拖拽调宽`"
              @click="toggleSort(col.name)"
            >
              <div class="flex items-center justify-between gap-1 pr-1.5">
                <span class="truncate-line">{{ col.name }}</span>
                <div class="flex items-center gap-1 shrink-0">
                  <ArrowUp
                    v-if="currentSort?.col === col.name && currentSort.dir === 'ASC'"
                    class="w-3 h-3 text-[var(--brand)]"
                  />
                  <ArrowDown
                    v-else-if="currentSort?.col === col.name && currentSort.dir === 'DESC'"
                    class="w-3 h-3 text-[var(--brand)]"
                  />
                  <span
                    v-if="result.primaryKeys.includes(col.name)"
                    class="text-[10px] px-1 rounded bg-amber-500/20 text-amber-500"
                  >
                    PK
                  </span>
                </div>
              </div>
              <div
                class="absolute top-0 right-0 bottom-0 w-1.5 cursor-col-resize hover:bg-[var(--brand)]/50"
                @click.stop
                @pointerdown="startColResize(col.name, $event)"
              />
            </th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(row, rIdx) in result.rows" :key="rIdx">
            <td class="text-center text-[var(--text-muted)] tabular-nums mono text-[11px]">
              {{ (page - 1) * pageSize + rIdx + 1 }}
            </td>
            <td
              v-for="(col, cIdx) in result.columns"
              :key="col.name"
              class="group relative mono text-[12px] tabular-nums"
              :class="{
                'bg-amber-500/15': editKey(rIdx, cIdx) in pendingEdits,
                'outline-1 outline-[var(--brand)] -outline-offset-1':
                  selectedCell?.rowIdx === rIdx && selectedCell?.colIdx === cIdx,
              }"
              :title="formatCellText(displayCellValue(rIdx, cIdx, row[cIdx]))"
              @click.exact="selectedCell = { rowIdx: rIdx, colIdx: cIdx }"
              @click.alt="openCellInspector(rIdx, cIdx)"
              @dblclick="startEditCell(rIdx, cIdx, col.name, row[cIdx])"
              @contextmenu="openTableCellContextMenu($event, rIdx, cIdx)"
            >
              <div
                v-if="editingCell?.rowIdx === rIdx && editingCell?.colIdx === cIdx"
                class="flex items-center gap-1"
              >
                <input
                  v-model="editingCell.value"
                  type="text"
                  autofocus
                  class="field-input mono py-0.5 px-1 text-[12px] flex-1 min-w-0"
                  @blur="commitEditCell"
                  @keydown.enter="commitEditCell"
                  @keydown.esc="editingCell = null"
                />
                <button
                  type="button"
                  class="px-1 py-0.5 rounded text-[10px] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--brand)] shrink-0 cursor-pointer"
                  title="显式设为 NULL"
                  @mousedown.prevent="setEditCellNull"
                >
                  NULL
                </button>
              </div>
              <template v-else>
                <div class="flex items-center justify-between gap-1 min-w-0">
                  <span
                    v-if="displayCellValue(rIdx, cIdx, row[cIdx]) === null"
                    class="px-1.5 py-0.5 rounded text-[10.5px] bg-[var(--bg-elevated)] text-[var(--text-muted)] italic"
                  >
                    NULL
                  </span>
                  <span v-else class="truncate-line flex-1">
                    {{ formatCellText(displayCellValue(rIdx, cIdx, row[cIdx])) }}
                  </span>
                  <button
                    type="button"
                    class="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] shrink-0 cursor-pointer"
                    :class="selectedCell?.rowIdx === rIdx && selectedCell?.colIdx === cIdx ? 'opacity-80' : ''"
                    title="查看大字段 / JSON 详情"
                    @click.stop="openCellInspector(rIdx, cIdx)"
                  >
                    <Eye class="w-3 h-3" />
                  </button>
                </div>
              </template>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 待提交行内修改提示条 -->
    <div
      v-if="editCount > 0"
      class="flex items-center justify-between gap-3 px-3.5 py-2 border-t border-amber-500/40 bg-amber-500/10 text-[12px]"
    >
      <span>已修改 {{ editCount }} 个单元格（双击单元格继续编辑，支持设为 NULL）</span>
      <div class="flex items-center gap-2">
        <button type="button" class="btn btn-sm" @click="sqlPreviewOpen = !sqlPreviewOpen">
          <Eye class="w-3.5 h-3.5" />
          <span>{{ sqlPreviewOpen ? '隐藏 SQL' : '预览 SQL' }}</span>
        </button>
        <button type="button" class="btn btn-sm" @click="pendingEdits = {}">
          <RotateCcw class="w-3.5 h-3.5" />
          <span>放弃</span>
        </button>
        <button type="button" class="btn btn-primary btn-sm" @click="submitEdits">
          <Save class="w-3.5 h-3.5" />
          <span>提交修改</span>
        </button>
      </div>
    </div>

    <pre
      v-if="sqlPreviewOpen && editCount > 0"
      class="mono text-[11.5px] p-3 m-0 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] max-h-32 overflow-auto"
    >{{ generatedUpdateSql }}</pre>

    <!-- 单元格大文本查看抽屉 -->
    <CellInspectorDrawer
      v-if="inspectCell"
      :title="inspectCell.title"
      :raw-text="inspectCell.rawText"
      :row-json="inspectCell.rowJson"
      @close="inspectCell = null"
    />

    <!-- 底部分页与状态栏 -->
    <div class="flex items-center justify-between px-3 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[11.5px] text-[var(--text-secondary)] tabular-nums">
      <div class="flex items-center gap-3">
        <span>耗时 {{ result?.elapsedMs ?? 0 }} ms</span>
        <span v-if="result?.totalCount !== null && result?.totalCount !== undefined" class="inline-flex items-center gap-1.5">
          <span>{{ result.totalIsApprox ? `约 ${result.totalCount} 行` : `总计 ${result.totalCount} 行` }}</span>
          <button
            v-if="result.totalIsApprox"
            type="button"
            class="inline-flex items-center gap-0.5 text-[var(--brand)] hover:underline cursor-pointer"
            :disabled="countingExact"
            @click="loadExactCount"
          >
            <Calculator class="w-3 h-3" />
            <span>{{ countingExact ? '统计中...' : '精确统计' }}</span>
          </button>
        </span>
        <span v-else-if="result" class="inline-flex items-center gap-1.5">
          <span>本页 {{ result.rows.length }} 行</span>
          <button
            type="button"
            class="inline-flex items-center gap-0.5 text-[var(--brand)] hover:underline cursor-pointer"
            :disabled="countingExact"
            @click="loadExactCount"
          >
            <Calculator class="w-3 h-3" />
            <span>{{ countingExact ? '统计中...' : '精确统计' }}</span>
          </button>
        </span>
        <span v-if="isView" class="text-amber-500">视图（仅查看）</span>
        <span v-else-if="conn?.readOnly" class="text-emerald-500">只读模式（不可编辑）</span>
        <span v-else-if="!hasPrimaryKey && result" class="text-[var(--text-muted)]">无主键表（仅查看）</span>
        <span v-else-if="result" class="text-[var(--text-muted)]">双击编辑 · 悬停小眼睛查看大字段</span>
      </div>

      <div class="flex items-center gap-1.5">
        <select
          v-model.number="pageSize"
          class="field-input py-0.5 px-1.5 w-20 text-[11.5px]"
          @change="page = 1; loadData()"
        >
          <option :value="20">20/页</option>
          <option :value="50">50/页</option>
          <option :value="100">100/页</option>
          <option :value="300">300/页</option>
        </select>
        <button
          type="button"
          class="btn btn-sm px-1.5"
          :disabled="page <= 1 || loading"
          @click="page--; loadData()"
        >
          <ChevronLeft class="w-3.5 h-3.5" />
        </button>
        <span class="px-1.5">第 {{ page }} 页</span>
        <button
          type="button"
          class="btn btn-sm px-1.5"
          :disabled="
            !result ||
            (result.hasMore !== undefined ? !result.hasMore : result.rows.length < pageSize) ||
            loading
          "
          @click="page++; loadData()"
        >
          <ChevronRight class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  </div>
</template>
