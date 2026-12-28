<script setup lang="ts">
import { computed, markRaw, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { EditorState, Compartment } from '@codemirror/state'
import { EditorView, keymap, lineNumbers, highlightActiveLine, highlightActiveLineGutter } from '@codemirror/view'
import { defaultKeymap } from '@codemirror/commands'
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search'
import { sql as sqlLang, MySQL } from '@codemirror/lang-sql'
import { oneDark } from '@codemirror/theme-one-dark'
import { Copy, RefreshCw, Terminal, Play, AlertTriangle, Code2, Loader2 } from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { MysqlRoutineDetail } from '../../types/db'
import { quoteSqlIdent } from '../../utils/sql'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const editorHost = ref<HTMLElement | null>(null)
const loading = ref(false)
const errorMsg = ref('')
const detail = shallowRef<MysqlRoutineDetail | null>(null)

let view: EditorView | null = null
const themeCompartment = new Compartment()

const routineType = computed<'PROCEDURE' | 'FUNCTION'>(() =>
  props.tab.routineType === 'FUNCTION' ? 'FUNCTION' : 'PROCEDURE',
)

const isFunction = computed(() => routineType.value === 'FUNCTION')

async function load() {
  if (!props.tab.database || !props.tab.routineName) return
  loading.value = true
  errorMsg.value = ''
  try {
    detail.value = markRaw(
      await api.getMysqlRoutineDetail(
        props.tab.connId,
        props.tab.database,
        props.tab.routineName,
        routineType.value,
      ),
    )
    syncEditorDoc()
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    loading.value = false
  }
}

function syncEditorDoc() {
  if (!view) return
  const nextText =
    detail.value?.createSql ||
    '-- 未获取到源码，可能受当前账号权限限制（需要 SHOW_ROUTINE 或 SELECT ON mysql.proc）'
  const current = view.state.doc.toString()
  if (current !== nextText) {
    view.dispatch({
      changes: { from: 0, to: current.length, insert: nextText },
    })
  }
}

onMounted(() => {
  if (editorHost.value) {
    view = new EditorView({
      parent: editorHost.value,
      state: EditorState.create({
        doc: '-- 正在读取源码...',
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          lineNumbers(),
          highlightActiveLineGutter(),
          highlightActiveLine(),
          highlightSelectionMatches(),
          keymap.of([...searchKeymap, ...defaultKeymap]),
          sqlLang({ dialect: MySQL, upperCaseKeywords: true }),
          themeCompartment.of(wsStore.theme === 'dark' ? oneDark : []),
          EditorView.theme({
            '&': { height: '100%', fontSize: '13px' },
            '.cm-scroller': {
              fontFamily: '"JetBrains Mono", "Cascadia Code", Consolas, monospace',
            },
            '.cm-gutters': {
              backgroundColor: 'transparent',
              borderRight: '1px solid var(--border-subtle)',
              color: 'var(--text-muted)',
            },
          }),
        ],
      }),
    })
  }
  load()
})

watch(
  () => [props.tab.connId, props.tab.database, props.tab.routineName, props.tab.routineType],
  () => {
    load()
  },
)

watch(
  () => wsStore.theme,
  (t) => {
    if (!view) return
    view.dispatch({
      effects: themeCompartment.reconfigure(t === 'dark' ? oneDark : []),
    })
  },
)

onBeforeUnmount(() => {
  view?.destroy()
  view = null
})

async function copySource() {
  const txt = detail.value?.createSql
  if (!txt) return
  await navigator.clipboard.writeText(txt)
  connStore.notify('success', '已复制源码')
}

function openInSqlWindow() {
  if (!props.tab.database || !props.tab.routineName) return
  const src = detail.value?.createSql || ''
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${props.tab.routineName}`,
    connId: props.tab.connId,
    database: props.tab.database,
    initialSql: src,
  })
}

function openCallSql() {
  if (!props.tab.database || !props.tab.routineName) return
  const fullName = `${quoteSqlIdent(props.tab.database)}.${quoteSqlIdent(props.tab.routineName)}`
  const callSql = isFunction.value ? `SELECT ${fullName}();` : `CALL ${fullName}();`
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${props.tab.routineName}`,
    connId: props.tab.connId,
    database: props.tab.database,
    initialSql: callSql,
  })
}
</script>

<template>
  <div class="flex flex-col h-full min-h-0 bg-[var(--bg-app)]">
    <!-- 顶部元信息与操作栏 -->
    <div class="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] flex flex-wrap items-center justify-between gap-2 shrink-0">
      <div class="min-w-0 space-y-0.5">
        <div class="flex items-center gap-2 min-w-0">
          <Code2
            class="w-4 h-4 shrink-0"
            :class="isFunction ? 'text-teal-500' : 'text-indigo-400'"
          />
          <span class="mono font-semibold text-[14px] truncate-line">
            {{ tab.database }}.{{ tab.routineName }}
          </span>
          <span
            class="px-1.5 py-0.5 rounded text-[10.5px] font-semibold shrink-0"
            :class="
              isFunction
                ? 'bg-teal-500/15 text-teal-400'
                : 'bg-indigo-500/15 text-indigo-400'
            "
          >
            {{ routineType }}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-x-4 gap-y-0.5 text-[11.5px] text-[var(--text-muted)]">
          <span v-if="detail?.definer">
            定义者：<span class="mono text-[var(--text-secondary)]">{{ detail.definer }}</span>
          </span>
          <span v-if="detail?.modified">
            修改时间：<span class="tabular-nums text-[var(--text-secondary)]">{{ detail.modified }}</span>
          </span>
          <span v-if="detail?.comment" class="truncate-line max-w-[420px]" :title="detail.comment">
            注释：{{ detail.comment }}
          </span>
        </div>
      </div>

      <div class="flex items-center gap-1.5 shrink-0">
        <button type="button" class="btn btn-sm" :disabled="loading" @click="load">
          <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
          <span>刷新</span>
        </button>
        <button
          type="button"
          class="btn btn-sm"
          :disabled="!detail?.createSql"
          @click="copySource"
        >
          <Copy class="w-3.5 h-3.5" />
          <span>复制源码</span>
        </button>
        <button
          type="button"
          class="btn btn-sm"
          :disabled="!detail?.createSql"
          @click="openInSqlWindow"
        >
          <Terminal class="w-3.5 h-3.5" />
          <span>在 SQL 窗口打开</span>
        </button>
        <button type="button" class="btn btn-primary btn-sm" @click="openCallSql">
          <Play class="w-3.5 h-3.5" />
          <span>生成调用 SQL</span>
        </button>
      </div>
    </div>

    <!-- 权限受限提示 -->
    <div
      v-if="detail?.partial"
      class="mx-4 mt-3 px-3 py-2 rounded-lg border border-amber-500/40 bg-amber-500/10 text-amber-400 text-[12px] flex items-center gap-2 shrink-0"
    >
      <AlertTriangle class="w-4 h-4 shrink-0" />
      <span>
        当前数据库账号缺少查看完整创建语句权限（需要 <code>SHOW_ROUTINE</code> 或 <code>SELECT ON mysql.proc</code>），已为您降级展示主体定义内容。
      </span>
    </div>

    <!-- 错误提示 -->
    <div
      v-if="errorMsg"
      class="mx-4 mt-3 p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] text-[12.5px] shrink-0"
    >
      {{ errorMsg }}
    </div>

    <!-- CodeMirror 源码区 -->
    <div class="flex-1 min-h-0 relative p-3">
      <div
        class="h-full rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden relative"
      >
        <div
          v-if="loading && !detail"
          class="absolute inset-0 z-10 flex items-center justify-center gap-2 bg-[var(--bg-surface)]/80 text-[12.5px] text-[var(--text-muted)]"
        >
          <Loader2 class="w-4 h-4 animate-spin text-[var(--brand)]" />
          <span>正在读取存储过程源码...</span>
        </div>
        <div ref="editorHost" class="h-full w-full" />
      </div>
    </div>
  </div>
</template>
