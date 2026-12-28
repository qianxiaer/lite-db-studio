<script setup lang="ts">
import { computed, markRaw, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { EditorState, Compartment } from '@codemirror/state'
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  highlightActiveLineGutter,
} from '@codemirror/view'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search'
import { sql as sqlLang, MySQL } from '@codemirror/lang-sql'
import { autocompletion } from '@codemirror/autocomplete'
import { oneDark } from '@codemirror/theme-one-dark'
import { format as formatSql } from 'sql-formatter'
import {
  Play,
  PlayCircle,
  Square,
  Sparkles,
  Download,
  CheckCircle2,
  AlertCircle,
  Eye,
} from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { MysqlQueryResult } from '../../types/db'
import {
  buildInsertSql,
  extractSqlStatementAtCursor,
  splitSqlStatements,
} from '../../utils/sql'
import CellInspectorDrawer from '../CellInspectorDrawer.vue'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const containerRef = ref<HTMLElement | null>(null)
const editorHost = ref<HTMLElement | null>(null)
const selectedDb = ref(props.tab.database || '')
const running = ref(false)
const cancelling = ref(false)
const activeQueryId = ref<string | null>(null)
const errorMsg = ref('')
const result = shallowRef<MysqlQueryResult | null>(null)
const batchSummary = ref('')
const editorHeightPct = ref(44)
const selectedCell = ref<{ rIdx: number; cIdx: number } | null>(null)
const inspectCell = ref<{ title: string; rawText: string; rowJson: string } | null>(null)
const columnWidths = ref<Record<string, number>>({})
const resultScrollRef = ref<HTMLElement | null>(null)
const resultScrollTop = ref(0)
const resultViewportHeight = ref(360)

const RESULT_ROW_HEIGHT = 32
const RESULT_OVERSCAN = 16

const virtualResultWindow = computed(() => {
  const rows = result.value?.rows ?? []
  const total = rows.length
  if (total <= 120) {
    return {
      topPad: 0,
      bottomPad: 0,
      items: rows.map((row, idx) => ({ idx, row })),
    }
  }
  const viewH = Math.max(200, resultViewportHeight.value)
  const start = Math.max(0, Math.floor(resultScrollTop.value / RESULT_ROW_HEIGHT) - RESULT_OVERSCAN)
  const visibleCount = Math.ceil(viewH / RESULT_ROW_HEIGHT) + RESULT_OVERSCAN * 2
  const end = Math.min(total, start + visibleCount)
  const items: Array<{ idx: number; row: MysqlQueryResult['rows'][number] }> = []
  for (let i = start; i < end; i++) {
    items.push({ idx: i, row: rows[i] })
  }
  return {
    topPad: start * RESULT_ROW_HEIGHT,
    bottomPad: (total - end) * RESULT_ROW_HEIGHT,
    items,
  }
})

function onResultScroll(e: Event) {
  const el = e.target as HTMLElement | null
  if (!el) return
  resultScrollTop.value = el.scrollTop
  resultViewportHeight.value = el.clientHeight
}

function resetResultScroll() {
  resultScrollTop.value = 0
  void nextTick(() => {
    const el = resultScrollRef.value
    if (el) {
      el.scrollTop = 0
      resultViewportHeight.value = el.clientHeight || 360
    }
  })
}

let view: EditorView | null = null
let draggingSplit = false
let resizingCol: { name: string; startX: number; startW: number } | null = null
const themeCompartment = new Compartment()
const schemaCompartment = new Compartment()

const conn = computed(() => connStore.getConn(props.tab.connId))
const databases = computed(() => connStore.runtime[props.tab.connId]?.databases ?? [])
const defaultColWidth = computed(() =>
  result.value && result.value.columns.length <= 4 ? 220 : 170,
)

function buildSchemaDict(): Record<string, string[]> {
  const rt = connStore.runtime[props.tab.connId]
  if (!rt || !selectedDb.value) return {}
  const tables = rt.tablesByDb[selectedDb.value] ?? []
  const colsMap = rt.columnsByDb[selectedDb.value] ?? {}
  const dict: Record<string, string[]> = {}
  for (const t of tables) {
    dict[t.name] = colsMap[t.name] ?? []
  }
  for (const [tbl, cols] of Object.entries(colsMap)) {
    if (!dict[tbl]) dict[tbl] = cols
  }
  return dict
}

function getSqlToExecute(): string {
  if (!view) return ''
  const sel = view.state.selection.main
  if (!sel.empty) {
    return view.state.sliceDoc(sel.from, sel.to).trim()
  }
  const full = view.state.doc.toString()
  return extractSqlStatementAtCursor(full, sel.head).trim()
}

function makeQueryId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID()
  }
  return `q-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`
}

async function runQuery(forceDangerous = false, explicitSql?: string) {
  const sqlText = explicitSql ?? getSqlToExecute()
  if (!sqlText) {
    connStore.notify('warning', '请先输入要执行的 SQL')
    return
  }

  const qid = makeQueryId()
  activeQueryId.value = qid
  running.value = true
  cancelling.value = false
  errorMsg.value = ''
  batchSummary.value = ''
  selectedCell.value = null

  try {
    const res = await api.executeMysqlSql({
      connId: props.tab.connId,
      database: selectedDb.value || undefined,
      sql: sqlText,
      forceDangerous,
      maxRows: 2000,
      queryId: qid,
    })

    if (res.requiresConfirm && !forceDangerous) {
      running.value = false
      activeQueryId.value = null
      wsStore.requestConfirm({
        title: '高危 SQL 执行确认',
        description: res.dangerReason || '该 SQL 可能修改或删除线上数据，请仔细核对！',
        detailCode: sqlText,
        confirmLabel: '确认强制执行',
        dangerEnv: conn.value?.env === 'prod',
        connName: conn.value?.name,
        onConfirm: async () => {
          await runQuery(true, sqlText)
        },
      })
      return
    }
    result.value = markRaw(res)
    resetResultScroll()
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    running.value = false
    cancelling.value = false
    activeQueryId.value = null
  }
}

async function runAllStatements(forceDangerous = false, startIndex = 0) {
  if (!view) return
  const stmts = splitSqlStatements(view.state.doc.toString()).map((s) => s.sql)
  if (stmts.length === 0) {
    connStore.notify('warning', '请先输入要执行的 SQL')
    return
  }
  if (stmts.length === 1) {
    await runQuery(forceDangerous, stmts[0])
    return
  }

  running.value = true
  cancelling.value = false
  errorMsg.value = ''
  batchSummary.value = ''
  selectedCell.value = null
  let lastRes: MysqlQueryResult | null = null
  let doneCount = startIndex

  try {
    for (let i = startIndex; i < stmts.length; i++) {
      const stmt = stmts[i]
      const qid = makeQueryId()
      activeQueryId.value = qid
      const res = await api.executeMysqlSql({
        connId: props.tab.connId,
        database: selectedDb.value || undefined,
        sql: stmt,
        forceDangerous,
        maxRows: 2000,
        queryId: qid,
      })

      if (res.requiresConfirm && !forceDangerous) {
        running.value = false
        activeQueryId.value = null
        wsStore.requestConfirm({
          title: `高危 SQL 确认（第 ${i + 1}/${stmts.length} 条）`,
          description: res.dangerReason || '该语句可能修改或删除线上数据，确认继续执行吗？',
          detailCode: stmt,
          confirmLabel: '确认并继续执行后续语句',
          dangerEnv: conn.value?.env === 'prod',
          connName: conn.value?.name,
          onConfirm: async () => {
            await runAllStatements(true, i)
          },
        })
        return
      }
      lastRes = res
      doneCount = i + 1
    }
    result.value = lastRes ? markRaw(lastRes) : null
    resetResultScroll()
    batchSummary.value = `已完成全部 ${doneCount} 条语句执行（以下展示最后一条结果）`
  } catch (e) {
    errorMsg.value = `第 ${doneCount + 1}/${stmts.length} 条执行失败：${String(e)}`
  } finally {
    running.value = false
    cancelling.value = false
    activeQueryId.value = null
  }
}

async function cancelRunningQuery() {
  if (!activeQueryId.value || cancelling.value) return
  cancelling.value = true
  try {
    const ok = await api.cancelMysqlQuery(activeQueryId.value)
    connStore.notify(ok ? 'info' : 'warning', ok ? '已发送取消查询指令' : '当前查询已结束')
  } catch (e) {
    connStore.notify('error', '取消查询失败', String(e))
  }
}

function handleFormat() {
  if (!view) return
  const doc = view.state.doc.toString()
  try {
    const formatted = formatSql(doc, { language: 'mysql', keywordCase: 'upper' })
    view.dispatch({
      changes: { from: 0, to: doc.length, insert: formatted },
    })
  } catch (e) {
    connStore.notify('warning', 'SQL 格式化失败', String(e))
  }
}

function exportResultCsv() {
  if (!result.value || !result.value.columns.length) return
  const headers = result.value.columns.map((c) => `"${c.name.replace(/"/g, '""')}"`).join(',')
  const lines = result.value.rows.map((r) =>
    r.map((v) => (v === null || v === undefined ? '' : `"${String(v).replace(/"/g, '""')}"`)).join(','),
  )
  const blob = new Blob(['\uFEFF' + [headers, ...lines].join('\n')], {
    type: 'text/csv;charset=utf-8',
  })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = `query_result_${Date.now()}.csv`
  a.click()
  URL.revokeObjectURL(url)
}

function buildRowJson(rIdx: number): string {
  if (!result.value) return '{}'
  const row = result.value.rows[rIdx]
  const rowObj: Record<string, unknown> = {}
  result.value.columns.forEach((c, i) => {
    rowObj[c.name] = row[i]
  })
  return JSON.stringify(rowObj, null, 2)
}

function openCellInspector(rIdx: number, cIdx: number) {
  if (!result.value) return
  const col = result.value.columns[cIdx]
  const val = result.value.rows[rIdx][cIdx]
  inspectCell.value = {
    title: `字段详情：${col.name}（第 ${rIdx + 1} 行）`,
    rawText: val === null || val === undefined ? 'NULL' : String(val),
    rowJson: buildRowJson(rIdx),
  }
}

function openEditorContextMenu(e: MouseEvent) {
  if (!view) return
  const sel = view.state.selection.main
  const hasSelection = !sel.empty
  const docText = view.state.doc.toString()

  wsStore.openContextMenu(e, [
    {
      label: hasSelection ? '运行选中 SQL' : '运行当前语句',
      shortcut: 'Ctrl+Enter',
      disabled: running.value || !docText.trim(),
      action: () => runQuery(false),
    },
    {
      label: '执行全部语句',
      shortcut: 'Ctrl+Shift+Enter',
      disabled: running.value || !docText.trim(),
      action: () => runAllStatements(false),
    },
    { divider: true },
    {
      label: '格式化 SQL',
      disabled: running.value || !docText.trim(),
      action: () => handleFormat(),
    },
    {
      label: hasSelection ? '复制选中内容' : '复制全部 SQL',
      disabled: !docText.length,
      action: async () => {
        if (!view) return
        const txt = hasSelection
          ? view.state.sliceDoc(sel.from, sel.to)
          : view.state.doc.toString()
        await navigator.clipboard.writeText(txt)
        connStore.notify('success', '已复制到剪贴板')
      },
    },
    { divider: true },
    {
      label: '清空编辑器',
      danger: true,
      disabled: running.value || !docText.length,
      action: () => {
        if (!view) return
        view.dispatch({
          changes: { from: 0, to: view.state.doc.length, insert: '' },
        })
      },
    },
  ])
}

function openResultCellContextMenu(e: MouseEvent, rIdx: number, cIdx: number) {
  if (!result.value) return
  selectedCell.value = { rIdx, cIdx }
  const cols = result.value.columns
  const row = result.value.rows[rIdx]
  const val = row[cIdx]
  const cellText = val === null || val === undefined ? 'NULL' : String(val)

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
          '`table_name`',
          cols.map((c) => c.name),
          row,
        )
        await navigator.clipboard.writeText(sql)
        connStore.notify('success', '已复制 INSERT 语句')
      },
    },
  ])
}

function startColResize(colName: string, e: PointerEvent) {
  e.stopPropagation()
  e.preventDefault()
  resizingCol = {
    name: colName,
    startX: e.clientX,
    startW: columnWidths.value[colName] ?? defaultColWidth.value,
  }
  window.addEventListener('pointermove', onColResizeMove)
  window.addEventListener('pointerup', stopColResize)
}

function onColResizeMove(e: PointerEvent) {
  if (!resizingCol) return
  const nextW = Math.min(560, Math.max(80, resizingCol.startW + (e.clientX - resizingCol.startX)))
  columnWidths.value[resizingCol.name] = nextW
}

function stopColResize() {
  resizingCol = null
  window.removeEventListener('pointermove', onColResizeMove)
  window.removeEventListener('pointerup', stopColResize)
}

function startSplitResize(e: PointerEvent) {
  e.preventDefault()
  draggingSplit = true
  window.addEventListener('pointermove', onSplitMove)
  window.addEventListener('pointerup', stopSplitResize)
}

function onSplitMove(e: PointerEvent) {
  if (!draggingSplit || !containerRef.value) return
  const rect = containerRef.value.getBoundingClientRect()
  if (rect.height <= 0) return
  const pct = ((e.clientY - rect.top) / rect.height) * 100
  editorHeightPct.value = Math.min(75, Math.max(18, Math.round(pct)))
}

function stopSplitResize() {
  draggingSplit = false
  window.removeEventListener('pointermove', onSplitMove)
  window.removeEventListener('pointerup', stopSplitResize)
  if (resultScrollRef.value) {
    resultViewportHeight.value = resultScrollRef.value.clientHeight || 360
  }
}

onMounted(() => {
  if (selectedDb.value) {
    connStore.ensureDatabaseColumns(props.tab.connId, selectedDb.value)
  }
  if (!editorHost.value) return
  const initialDoc =
    props.tab.initialSql ||
    `-- Ctrl+Enter 执行当前（或选中）SQL；Ctrl+Shift+Enter 执行全部；Ctrl+F 查找\nSELECT NOW() AS server_time, VERSION() AS version;`

  view = new EditorView({
    parent: editorHost.value,
    state: EditorState.create({
      doc: initialDoc,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        history(),
        highlightSelectionMatches(),
        keymap.of([
          {
            key: 'Mod-Enter',
            run: () => {
              runQuery(false)
              return true
            },
          },
          {
            key: 'Mod-Shift-Enter',
            run: () => {
              runAllStatements(false)
              return true
            },
          },
          ...searchKeymap,
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        schemaCompartment.of(
          sqlLang({
            dialect: MySQL,
            schema: buildSchemaDict(),
            upperCaseKeywords: true,
          }),
        ),
        autocompletion(),
        themeCompartment.of(wsStore.theme === 'dark' ? oneDark : []),
        EditorView.theme({
          '&': { height: '100%', fontSize: '13px' },
          '.cm-scroller': { fontFamily: '"JetBrains Mono", "Cascadia Code", Consolas, monospace' },
          '.cm-gutters': {
            backgroundColor: 'transparent',
            borderRight: '1px solid var(--border-subtle)',
            color: 'var(--text-muted)',
          },
        }),
      ],
    }),
  })
})

watch(
  () => wsStore.theme,
  (t) => {
    if (!view) return
    view.dispatch({
      effects: themeCompartment.reconfigure(t === 'dark' ? oneDark : []),
    })
  },
)

watch(
  () => props.tab.database,
  (nextDb) => {
    const val = nextDb || ''
    if (val !== selectedDb.value) {
      selectedDb.value = val
    }
  },
)

watch(selectedDb, (db) => {
  if (db) {
    connStore.ensureDatabaseColumns(props.tab.connId, db)
  }
  if ((props.tab.database || '') !== db) {
    const connName = conn.value?.name || 'SQL'
    wsStore.updateTabDatabase(
      props.tab.id,
      db,
      db ? `SQL · ${db}` : `SQL · ${connName}`,
    )
  }
})

watch(
  () => [
    selectedDb.value,
    connStore.runtime[props.tab.connId]?.tablesByDb[selectedDb.value],
    connStore.runtime[props.tab.connId]?.columnsByDb[selectedDb.value],
  ],
  () => {
    if (!view) return
    view.dispatch({
      effects: schemaCompartment.reconfigure(
        sqlLang({
          dialect: MySQL,
          schema: buildSchemaDict(),
          upperCaseKeywords: true,
        }),
      ),
    })
  },
)

onBeforeUnmount(() => {
  stopSplitResize()
  stopColResize()
  view?.destroy()
  view = null
})
</script>

<template>
  <div class="flex flex-col h-full min-h-0">
    <!-- 精简查询工具栏 -->
    <div class="h-9 px-2.5 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] shrink-0">
      <div class="flex items-center gap-1.5 min-w-0">
        <button
          v-if="running"
          type="button"
          class="btn btn-danger btn-sm"
          :disabled="cancelling"
          title="停止正在执行的查询"
          @click="cancelRunningQuery"
        >
          <Square class="w-3 h-3" />
          <span>{{ cancelling ? '停止中' : '停止' }}</span>
        </button>
        <button
          v-else
          type="button"
          class="btn btn-primary btn-sm"
          title="运行当前光标或选中 SQL (Ctrl+Enter)"
          @click="runQuery(false)"
        >
          <Play class="w-3.5 h-3.5" />
          <span>运行</span>
        </button>

        <button
          type="button"
          class="btn btn-sm"
          :disabled="running"
          title="顺序执行编辑器内全部语句 (Ctrl+Shift+Enter)"
          @click="runAllStatements(false)"
        >
          <PlayCircle class="w-3.5 h-3.5" />
          <span>全部</span>
        </button>

        <button
          type="button"
          class="btn btn-icon"
          :disabled="running"
          title="格式化 SQL"
          aria-label="格式化 SQL"
          @click="handleFormat"
        >
          <Sparkles class="w-3.5 h-3.5" />
        </button>

        <select v-model="selectedDb" class="field-input py-1 px-2 w-44 text-[12px] mono">
          <option value="">（未指定默认库）</option>
          <option v-for="db in databases" :key="db" :value="db">{{ db }}</option>
        </select>
      </div>

      <div class="flex items-center gap-1.5 shrink-0">
        <button
          v-if="result?.isResultSet && result.rows.length"
          type="button"
          class="btn btn-sm"
          title="导出查询结果 CSV"
          @click="exportResultCsv"
        >
          <Download class="w-3.5 h-3.5" />
          <span>导出</span>
        </button>
      </div>
    </div>

    <!-- 主分割区域：编辑器 + 结果面板 -->
    <div ref="containerRef" class="flex-1 min-h-0 flex flex-col">
      <!-- 上半区：CodeMirror 编辑器 -->
      <div
        ref="editorHost"
        class="min-h-[120px] overflow-hidden bg-[var(--bg-surface)] shrink-0"
        :style="{ height: `${editorHeightPct}%` }"
        @contextmenu="openEditorContextMenu"
      />

      <!-- 可拖拽分割条 -->
      <div
        class="h-1.5 shrink-0 bg-[var(--border-subtle)] hover:bg-[var(--brand)] cursor-row-resize transition-colors"
        title="上下拖拽调整编辑器与结果区高度"
        @pointerdown="startSplitResize"
      />

      <!-- 下半区：执行结果 -->
      <div class="flex-1 min-h-0 flex flex-col bg-[var(--bg-app)]">
        <div
          v-if="batchSummary"
          class="px-3 py-1.5 border-b border-emerald-500/30 bg-emerald-500/10 text-emerald-500 text-[12px]"
        >
          {{ batchSummary }}
        </div>

        <div
          v-if="errorMsg"
          class="m-3 p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] flex items-start gap-2 text-[12.5px]"
        >
          <AlertCircle class="w-4 h-4 shrink-0 mt-0.5" />
          <pre class="mono m-0 whitespace-pre-wrap break-all">{{ errorMsg }}</pre>
        </div>

        <div
          v-else-if="!result"
          class="flex-1 flex items-center justify-center text-[12.5px] text-[var(--text-muted)]"
        >
          编写 SQL 后按 Ctrl+Enter 运行当前语句（支持右键菜单、Ctrl+Shift+Enter 执行全部）
        </div>

        <template v-else-if="result.isResultSet">
          <div ref="resultScrollRef" class="flex-1 overflow-auto scroller" @scroll="onResultScroll">
            <table class="data-grid">
              <thead>
                <tr>
                  <th class="w-12 text-center">#</th>
                  <th
                    v-for="col in result.columns"
                    :key="col.name"
                    class="select-none"
                    :style="{ width: `${columnWidths[col.name] ?? defaultColWidth}px` }"
                    :title="`${col.name} (${col.typeName}) · 右缘拖拽调宽`"
                  >
                    <span class="truncate-line block pr-1.5">{{ col.name }}</span>
                    <div
                      class="absolute top-0 right-0 bottom-0 w-1.5 cursor-col-resize hover:bg-[var(--brand)]/50"
                      @pointerdown="startColResize(col.name, $event)"
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                <tr v-if="virtualResultWindow.topPad > 0" aria-hidden="true">
                  <td
                    :colspan="result.columns.length + 1"
                    :style="{ height: `${virtualResultWindow.topPad}px`, padding: 0, border: 'none', background: 'transparent' }"
                  />
                </tr>
                <tr v-for="entry in virtualResultWindow.items" :key="entry.idx">
                  <td class="text-center text-[var(--text-muted)] tabular-nums mono text-[11px]">
                    {{ entry.idx + 1 }}
                  </td>
                  <td
                    v-for="(cell, cIdx) in entry.row"
                    :key="cIdx"
                    class="group mono text-[12px] tabular-nums"
                    :class="{
                      'outline-1 outline-[var(--brand)] -outline-offset-1':
                        selectedCell?.rIdx === entry.idx && selectedCell?.cIdx === cIdx,
                    }"
                    :title="cell === null ? 'NULL' : String(cell)"
                    @click="selectedCell = { rIdx: entry.idx, cIdx }"
                    @contextmenu="openResultCellContextMenu($event, entry.idx, cIdx)"
                  >
                    <div class="flex items-center justify-between gap-1 min-w-0">
                      <span
                        v-if="cell === null"
                        class="px-1.5 py-0.5 rounded text-[10.5px] bg-[var(--bg-elevated)] text-[var(--text-muted)] italic"
                      >
                        NULL
                      </span>
                      <span v-else class="truncate-line flex-1">{{ cell }}</span>
                      <button
                        type="button"
                        class="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] shrink-0 cursor-pointer"
                        title="查看大字段 / JSON 详情"
                        @click.stop="openCellInspector(entry.idx, cIdx)"
                      >
                        <Eye class="w-3 h-3" />
                      </button>
                    </div>
                  </td>
                </tr>
                <tr v-if="virtualResultWindow.bottomPad > 0" aria-hidden="true">
                  <td
                    :colspan="result.columns.length + 1"
                    :style="{ height: `${virtualResultWindow.bottomPad}px`, padding: 0, border: 'none', background: 'transparent' }"
                  />
                </tr>
              </tbody>
            </table>
          </div>

          <CellInspectorDrawer
            v-if="inspectCell"
            :title="inspectCell.title"
            :raw-text="inspectCell.rawText"
            :row-json="inspectCell.rowJson"
            @close="inspectCell = null"
          />

          <div class="px-3 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[11.5px] text-[var(--text-secondary)] flex items-center justify-between tabular-nums">
            <span>
              返回 {{ result.rows.length }} 行
              <template v-if="result.truncated">（已触发 2000 行上限截断保护）</template>
            </span>
            <span>耗时 {{ result.elapsedMs }} ms</span>
          </div>
        </template>

        <div v-else class="p-4 flex items-center gap-2.5 text-[13px]">
          <CheckCircle2 class="w-4 h-4 text-emerald-500 shrink-0" />
          <span>
            执行成功，影响行数 <strong class="tabular-nums">{{ result.affectedRows }}</strong>，耗时
            <strong class="tabular-nums">{{ result.elapsedMs }}</strong> ms
          </span>
        </div>
      </div>
    </div>
  </div>
</template>
