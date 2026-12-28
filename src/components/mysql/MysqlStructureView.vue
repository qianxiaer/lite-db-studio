<script setup lang="ts">
import { computed, markRaw, onMounted, ref, shallowRef, watch } from 'vue'
import { Copy, RefreshCw, KeyRound, Eye, Terminal, Sparkles } from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { TableStructure } from '../../types/db'
import { formatMysqlViewDdl } from '../../utils/sql'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const loading = ref(false)
const errorMsg = ref('')
const info = shallowRef<TableStructure | null>(null)
const formattedMode = ref(true)

const isView = computed(() => {
  if (props.tab.isView) return true
  const ddl = (info.value?.createDdl ?? '').trim().toUpperCase()
  return ddl.startsWith('CREATE') && ddl.includes(' VIEW ')
})

const displayDdl = computed(() => {
  const raw = info.value?.createDdl ?? ''
  if (!raw) return ''
  if (isView.value && formattedMode.value) {
    return formatMysqlViewDdl(raw)
  }
  return raw
})

async function load() {
  if (!props.tab.database || !props.tab.table) return
  loading.value = true
  errorMsg.value = ''
  try {
    info.value = markRaw(await api.getTableStructure(props.tab.connId, props.tab.database, props.tab.table))
  } catch (e) {
    errorMsg.value = String(e)
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(() => [props.tab.connId, props.tab.database, props.tab.table], load)

async function copyDdl() {
  if (!displayDdl.value) return
  await navigator.clipboard.writeText(displayDdl.value)
  connStore.notify('success', isView.value ? '视图定义已复制' : '建表 DDL 已复制')
}

function openDdlInSqlWindow() {
  if (!displayDdl.value || !props.tab.database || !props.tab.table) return
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${props.tab.table}`,
    connId: props.tab.connId,
    database: props.tab.database,
    initialSql: displayDdl.value,
  })
}
</script>

<template>
  <div class="h-full overflow-y-auto scroller p-4 space-y-5 bg-[var(--bg-app)]">
    <div class="flex items-center justify-between">
      <div>
        <div class="flex items-center gap-2">
          <Eye v-if="isView" class="w-4 h-4 text-amber-500 shrink-0" />
          <h2 class="text-[15px] font-semibold m-0 mono">
            {{ tab.database }}.{{ tab.table }}
          </h2>
          <span
            v-if="isView"
            class="px-1.5 py-0.5 rounded text-[10.5px] font-semibold bg-amber-500/15 text-amber-500"
          >
            VIEW
          </span>
        </div>
        <p class="text-[12px] text-[var(--text-muted)] m-0 mt-0.5">
          {{ isView ? '视图字段定义与视图查询 SQL' : '字段定义、索引信息与建表 DDL' }}
        </p>
      </div>
      <div class="flex items-center gap-1.5">
        <button
          v-if="info?.createDdl"
          type="button"
          class="btn btn-sm"
          @click="openDdlInSqlWindow"
        >
          <Terminal class="w-3.5 h-3.5" />
          <span>在 SQL 窗口打开</span>
        </button>
        <button type="button" class="btn btn-sm" :disabled="loading" @click="load">
          <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
          <span>刷新</span>
        </button>
      </div>
    </div>

    <div
      v-if="errorMsg"
      class="p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] text-[var(--env-prod)] text-[12.5px]"
    >
      {{ errorMsg }}
    </div>

    <template v-if="info">
      <!-- 字段列表 -->
      <section class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden">
        <div class="px-3.5 py-2 border-b border-[var(--border-subtle)] font-medium text-[12.5px]">
          字段列表（{{ info.columns.length }}）
        </div>
        <div class="overflow-x-auto scroller">
          <table class="data-grid">
            <thead>
              <tr>
                <th class="w-44">字段名</th>
                <th class="w-40">类型</th>
                <th class="w-20">允许空</th>
                <th class="w-20">键</th>
                <th class="w-32">默认值</th>
                <th class="w-36">扩展</th>
                <th>注释</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="col in info.columns" :key="col.name">
                <td class="mono font-medium">
                  <span class="inline-flex items-center gap-1">
                    <KeyRound v-if="col.key === 'PRI'" class="w-3 h-3 text-amber-500 shrink-0" />
                    {{ col.name }}
                  </span>
                </td>
                <td class="mono text-[12px]">{{ col.columnType }}</td>
                <td>{{ col.nullable ? 'YES' : 'NO' }}</td>
                <td class="mono text-[11.5px]">{{ col.key }}</td>
                <td class="mono text-[12px]">{{ col.defaultValue ?? 'NULL' }}</td>
                <td class="mono text-[11.5px] text-[var(--text-muted)]">{{ col.extra }}</td>
                <td>{{ col.comment }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- 索引列表（视图默认无索引则隐藏） -->
      <section
        v-if="!isView || info.indexes.length > 0"
        class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden"
      >
        <div class="px-3.5 py-2 border-b border-[var(--border-subtle)] font-medium text-[12.5px]">
          索引列表（{{ info.indexes.length }}）
        </div>
        <div class="overflow-x-auto scroller">
          <table class="data-grid">
            <thead>
              <tr>
                <th class="w-48">索引名</th>
                <th class="w-44">字段</th>
                <th class="w-24">唯一性</th>
                <th class="w-24">序号</th>
                <th>索引类型</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(idx, i) in info.indexes" :key="i">
                <td class="mono font-medium">{{ idx.indexName }}</td>
                <td class="mono">{{ idx.columnName }}</td>
                <td>{{ idx.nonUnique ? '普通' : '唯一' }}</td>
                <td class="tabular-nums">{{ idx.seqInIndex }}</td>
                <td class="mono">{{ idx.indexType }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- 建表 / 视图 DDL -->
      <section class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden">
        <div class="flex items-center justify-between px-3.5 py-2 border-b border-[var(--border-subtle)]">
          <span class="font-medium text-[12.5px]">{{ isView ? 'SHOW CREATE VIEW' : 'SHOW CREATE TABLE' }}</span>
          <div class="flex items-center gap-1.5">
            <button
              v-if="isView"
              type="button"
              class="btn btn-sm"
              @click="formattedMode = !formattedMode"
            >
              <Sparkles class="w-3.5 h-3.5" />
              <span>{{ formattedMode ? '查看原始单行' : '格式化展示' }}</span>
            </button>
            <button type="button" class="btn btn-sm" @click="copyDdl">
              <Copy class="w-3.5 h-3.5" />
              <span>{{ isView ? '复制视图定义' : '复制 DDL' }}</span>
            </button>
          </div>
        </div>
        <pre class="mono text-[12px] leading-relaxed p-3.5 m-0 overflow-x-auto whitespace-pre">{{ displayDdl }}</pre>
      </section>
    </template>
  </div>
</template>
