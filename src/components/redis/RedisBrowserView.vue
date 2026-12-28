<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { EditorState, Compartment } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search'
import { json as jsonLang } from '@codemirror/lang-json'
import { oneDark } from '@codemirror/theme-one-dark'
import {
  Search,
  RefreshCw,
  Plus,
  Trash2,
  KeyRound,
  Copy,
  Save,
  Sparkles,
  Clock,
  Terminal,
} from '@lucide/vue'
import { api } from '../../api/bridge'
import { useConnectionStore } from '../../stores/connections'
import { useWorkspaceStore, type WorkspaceTab } from '../../stores/workspace'
import type { RedisKeyDetail, RedisKeySummary } from '../../types/db'
import RedisKeyTreeNode, { type RedisTreeNode } from './RedisKeyTreeNode.vue'

const props = defineProps<{ tab: WorkspaceTab }>()
const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const dbIndex = ref(props.tab.redisDb ?? 0)
const pattern = ref('*')
const cursor = ref('0')
const finished = ref(false)
const keys = ref<RedisKeySummary[]>([])
const scanning = ref(false)
const treeMode = ref(true)
const expandedPrefixes = ref<Record<string, boolean>>({})
const selectedKeys = ref<Record<string, boolean>>({})

const activeKey = ref<string | null>(null)
const detail = ref<RedisKeyDetail | null>(null)
const loadingDetail = ref(false)
const stringDraft = ref('')
const ttlDraft = ref(-1)

const stringEditorHost = ref<HTMLElement | null>(null)
let cmView: EditorView | null = null
const cmThemeComp = new Compartment()
const cmLangComp = new Compartment()
const cmReadOnlyComp = new Compartment()

// 新建 Key 表单弹窗
const createOpen = ref(false)
const createForm = reactive({
  key: '',
  keyType: 'string',
  field: '',
  score: 1,
  value: '',
  ttl: -1,
})

// 集合新增条
const newEntryArg1 = ref('')
const newEntryArg2 = ref('')
const newEntryScore = ref(0)

const conn = computed(() => connStore.getConn(props.tab.connId))
const isReadOnly = computed(() => Boolean(conn.value?.readOnly))
const checkedKeyList = computed(() =>
  Object.entries(selectedKeys.value)
    .filter(([, v]) => v)
    .map(([k]) => k),
)

function looksLikeJson(txt: string): boolean {
  const t = txt.trim()
  return (t.startsWith('{') && t.endsWith('}')) || (t.startsWith('[') && t.endsWith(']'))
}

function destroyStringEditor() {
  cmView?.destroy()
  cmView = null
}

function mountStringEditor(host: HTMLElement) {
  destroyStringEditor()
  const initial = stringDraft.value
  cmView = new EditorView({
    parent: host,
    state: EditorState.create({
      doc: initial,
      extensions: [
        history(),
        highlightSelectionMatches(),
        keymap.of([...searchKeymap, ...defaultKeymap, ...historyKeymap]),
        cmLangComp.of(looksLikeJson(initial) ? jsonLang() : []),
        cmReadOnlyComp.of(EditorState.readOnly.of(isReadOnly.value)),
        cmThemeComp.of(wsStore.theme === 'dark' ? oneDark : []),
        EditorView.lineWrapping,
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            stringDraft.value = update.state.doc.toString()
          }
        }),
        EditorView.theme({
          '&': { height: '100%', fontSize: '12.5px' },
          '.cm-scroller': { fontFamily: '"JetBrains Mono", "Cascadia Code", Consolas, monospace' },
        }),
      ],
    }),
  })
}

watch(
  () => [stringEditorHost.value, detail.value?.key, detail.value?.keyType] as const,
  ([host, , keyType]) => {
    if (!host || keyType !== 'string') {
      destroyStringEditor()
      return
    }
    if (!cmView) {
      mountStringEditor(host)
    } else if (cmView.state.doc.toString() !== stringDraft.value) {
      cmView.dispatch({
        changes: { from: 0, to: cmView.state.doc.length, insert: stringDraft.value },
        effects: cmLangComp.reconfigure(looksLikeJson(stringDraft.value) ? jsonLang() : []),
      })
    }
  },
  { flush: 'post' },
)

watch(stringDraft, (val) => {
  if (!cmView) return
  if (cmView.state.doc.toString() !== val) {
    cmView.dispatch({
      changes: { from: 0, to: cmView.state.doc.length, insert: val },
      effects: cmLangComp.reconfigure(looksLikeJson(val) ? jsonLang() : []),
    })
  }
})

watch(
  () => wsStore.theme,
  (t) => {
    if (!cmView) return
    cmView.dispatch({
      effects: cmThemeComp.reconfigure(t === 'dark' ? oneDark : []),
    })
  },
)

watch(isReadOnly, (ro) => {
  if (!cmView) return
  cmView.dispatch({
    effects: cmReadOnlyComp.reconfigure(EditorState.readOnly.of(ro)),
  })
})

onBeforeUnmount(() => {
  destroyStringEditor()
})

// 多级 `:` 前缀树构建
const keyTreeNodes = computed<RedisTreeNode[]>(() => {
  interface MutableNode {
    id: string
    label: string
    childrenMap: Map<string, MutableNode>
    keys: RedisKeySummary[]
    totalCount: number
  }

  const rootMap = new Map<string, MutableNode>()
  const rootLeafKeys: RedisKeySummary[] = []

  for (const item of keys.value) {
    const parts = item.key.split(':')
    if (parts.length <= 1) {
      rootLeafKeys.push(item)
      continue
    }
    const dirParts = parts.slice(0, -1)
    let curMap = rootMap
    let pathAcc = ''
    let targetNode: MutableNode | null = null

    for (const seg of dirParts) {
      const label = seg || '(空段)'
      pathAcc = pathAcc ? `${pathAcc}:${label}` : label
      let node = curMap.get(label)
      if (!node) {
        node = {
          id: pathAcc,
          label,
          childrenMap: new Map(),
          keys: [],
          totalCount: 0,
        }
        curMap.set(label, node)
      }
      node.totalCount += 1
      targetNode = node
      curMap = node.childrenMap
    }
    if (targetNode) {
      targetNode.keys.push(item)
    }
  }

  function toTreeNode(m: MutableNode): RedisTreeNode {
    const children = Array.from(m.childrenMap.values())
      .sort((a, b) => a.label.localeCompare(b.label))
      .map(toTreeNode)
    return {
      id: m.id,
      label: m.label,
      children,
      keys: m.keys,
      totalCount: m.totalCount,
    }
  }

  const nodes = Array.from(rootMap.values())
    .sort((a, b) => a.label.localeCompare(b.label))
    .map(toTreeNode)

  if (rootLeafKeys.length > 0) {
    nodes.push({
      id: '__root_leaf__',
      label: '(根级 Key)',
      children: [],
      keys: rootLeafKeys,
      totalCount: rootLeafKeys.length,
    })
  }
  return nodes
})

function togglePrefix(id: string) {
  const depth = id === '__root_leaf__' ? 0 : id.split(':').length - 1
  const cur = expandedPrefixes.value[id] ?? depth === 0
  expandedPrefixes.value[id] = !cur
}

function toggleSelectKey(key: string, checked: boolean) {
  if (checked) {
    selectedKeys.value[key] = true
  } else {
    delete selectedKeys.value[key]
  }
}

async function runScan(reset: boolean) {
  scanning.value = true
  try {
    if (reset) {
      cursor.value = '0'
      keys.value = []
      selectedKeys.value = {}
    }
    const res = await api.scanRedisKeys({
      connId: props.tab.connId,
      db: dbIndex.value,
      pattern: pattern.value.trim() || '*',
      cursor: cursor.value,
      count: 150,
    })
    cursor.value = res.cursor
    finished.value = res.finished
    const map = new Map<string, RedisKeySummary>()
    for (const k of keys.value) map.set(k.key, k)
    for (const k of res.keys) map.set(k.key, k)
    keys.value = Array.from(map.values()).sort((a, b) => a.key.localeCompare(b.key))
  } catch (e) {
    connStore.notify('error', 'SCAN 扫描失败', String(e))
  } finally {
    scanning.value = false
  }
}

async function openKey(key: string) {
  activeKey.value = key
  loadingDetail.value = true
  try {
    const res = await api.getRedisKeyDetail(props.tab.connId, dbIndex.value, key)
    detail.value = res
    stringDraft.value = res.stringValue ?? ''
    ttlDraft.value = res.ttl
  } catch (e) {
    connStore.notify('error', `读取 Key ${key} 失败`, String(e))
  } finally {
    loadingDetail.value = false
  }
}

function handleWriteError(e: unknown, retryWithProdForce: () => Promise<void>) {
  const msg = String(e)
  if (msg.includes('CONFIRM_PROD:')) {
    const opDesc = msg.split('CONFIRM_PROD:')[1] || '写入操作'
    wsStore.requestConfirm({
      title: '【生产环境】Redis 写入确认',
      description: `即将对生产环境 Redis (db${dbIndex.value}) 执行：${opDesc}`,
      confirmLabel: '确认写入生产 Redis',
      dangerEnv: true,
      connName: conn.value?.name,
      onConfirm: retryWithProdForce,
    })
    return
  }
  connStore.notify('error', '操作失败', msg)
}

async function saveStringValue(forceProd = false) {
  if (!detail.value || isReadOnly.value) return
  try {
    await api.setRedisString({
      connId: props.tab.connId,
      db: dbIndex.value,
      key: detail.value.key,
      value: stringDraft.value,
      forceProd,
    })
    connStore.notify('success', '已保存 String 值')
    await openKey(detail.value.key)
  } catch (e) {
    handleWriteError(e, () => saveStringValue(true))
  }
}

function formatStringJson() {
  try {
    stringDraft.value = JSON.stringify(JSON.parse(stringDraft.value), null, 2)
  } catch {
    connStore.notify('warning', '当前内容不是合法 JSON')
  }
}

async function saveTtl(newTtl: number, forceProd = false) {
  if (!detail.value || isReadOnly.value) return
  try {
    await api.updateRedisTTL({
      connId: props.tab.connId,
      db: dbIndex.value,
      key: detail.value.key,
      ttl: newTtl,
      forceProd,
    })
    connStore.notify('success', newTtl < 0 ? '已设为永不过期' : `已更新 TTL 为 ${newTtl}s`)
    await openKey(detail.value.key)
  } catch (e) {
    handleWriteError(e, () => saveTtl(newTtl, true))
  }
}

async function deleteKeys(targetKeys: string[], forceProd = false) {
  if (!targetKeys.length || isReadOnly.value) return
  const run = async (force: boolean) => {
    try {
      const cnt = await api.deleteRedisKeys({
        connId: props.tab.connId,
        db: dbIndex.value,
        keys: targetKeys,
        forceProd: force,
      })
      connStore.notify('success', `已删除 ${cnt} 个 Key`)
      if (activeKey.value && targetKeys.includes(activeKey.value)) {
        activeKey.value = null
        detail.value = null
      }
      await runScan(true)
    } catch (e) {
      handleWriteError(e, () => run(true))
    }
  }

  if (!forceProd) {
    wsStore.requestConfirm({
      title: `删除 ${targetKeys.length} 个 Redis Key？`,
      description: `确认从 db${dbIndex.value} 中永久删除以下 Key 吗？`,
      detailCode: targetKeys.slice(0, 15).join('\n') + (targetKeys.length > 15 ? '\n...' : ''),
      confirmLabel: '确认删除',
      dangerEnv: conn.value?.env === 'prod',
      connName: conn.value?.name,
      onConfirm: () => run(conn.value?.env === 'prod'),
    })
  } else {
    await run(true)
  }
}

async function mutateCollection(op: string, arg1: string, arg2?: string, score?: number, forceProd = false) {
  if (!detail.value || !arg1.trim() || isReadOnly.value) return
  try {
    await api.mutateRedisCollection({
      connId: props.tab.connId,
      db: dbIndex.value,
      key: detail.value.key,
      op,
      arg1,
      arg2,
      score,
      forceProd,
    })
    newEntryArg1.value = ''
    newEntryArg2.value = ''
    await openKey(detail.value.key)
  } catch (e) {
    handleWriteError(e, () => mutateCollection(op, arg1, arg2, score, true))
  }
}

async function submitCreateKey(forceProd = false) {
  if (isReadOnly.value) return
  if (!createForm.key.trim()) {
    connStore.notify('warning', '请填写 Key 名称')
    return
  }
  try {
    await api.createRedisKey({
      connId: props.tab.connId,
      db: dbIndex.value,
      key: createForm.key.trim(),
      keyType: createForm.keyType,
      value: createForm.value,
      field: createForm.field || undefined,
      score: createForm.score,
      ttl: createForm.ttl > 0 ? createForm.ttl : undefined,
      forceProd,
    })
    createOpen.value = false
    connStore.notify('success', `已创建 Key「${createForm.key.trim()}」`)
    await runScan(true)
    await openKey(createForm.key.trim())
  } catch (e) {
    handleWriteError(e, () => submitCreateKey(true))
  }
}

function openCli() {
  wsStore.openOrFocusTab({
    kind: 'redis-console',
    title: `CLI · ${conn.value?.name || 'Redis'} (db${dbIndex.value})`,
    connId: props.tab.connId,
    redisDb: dbIndex.value,
  })
}

async function copyActiveKey() {
  if (!detail.value) return
  await navigator.clipboard.writeText(detail.value.key)
  connStore.notify('success', '已复制 Key')
}

function typeColor(t: string) {
  switch (t) {
    case 'string':
      return 'text-sky-500 bg-sky-500/10'
    case 'hash':
      return 'text-violet-500 bg-violet-500/10'
    case 'list':
      return 'text-amber-500 bg-amber-500/10'
    case 'set':
      return 'text-emerald-500 bg-emerald-500/10'
    case 'zset':
      return 'text-rose-500 bg-rose-500/10'
    default:
      return 'text-[var(--text-muted)] bg-[var(--bg-elevated)]'
  }
}

onMounted(() => runScan(true))
watch(() => props.tab.redisDb, (v) => {
  if (typeof v === 'number') {
    dbIndex.value = v
    runScan(true)
  }
})
</script>

<template>
  <div class="flex h-full min-h-0">
    <!-- 左栏：Key SCAN 浏览器 -->
    <div class="w-[340px] shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-surface)] flex flex-col min-h-0">
      <div class="p-2.5 border-b border-[var(--border-subtle)] space-y-2">
        <div class="flex items-center gap-1.5">
          <select
            v-model.number="dbIndex"
            class="field-input py-1 px-2 w-20 mono text-[12px]"
            @change="runScan(true)"
          >
            <option v-for="i in 16" :key="i - 1" :value="i - 1">db{{ i - 1 }}</option>
          </select>

          <div class="relative flex-1 min-w-0">
            <Search class="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2 top-1/2 -translate-y-1/2" />
            <input
              v-model="pattern"
              type="text"
              placeholder="SCAN 匹配如 user:*"
              class="field-input mono pl-7 py-1 text-[12px]"
              @keydown.enter="runScan(true)"
            />
          </div>

          <button type="button" class="btn btn-sm px-2" :disabled="scanning" title="重新扫描" @click="runScan(true)">
            <RefreshCw class="w-3.5 h-3.5" :class="scanning ? 'animate-spin' : ''" />
          </button>
        </div>

        <div class="flex items-center justify-between text-[11.5px]">
          <div class="flex items-center gap-1.5">
            <button type="button" class="btn btn-sm" @click="treeMode = !treeMode">
              {{ treeMode ? '树形分组' : '平铺列表' }}
            </button>
            <button type="button" class="btn btn-sm" @click="openCli">
              <Terminal class="w-3 h-3" />
              <span>CLI</span>
            </button>
          </div>
          <div class="flex items-center gap-1.5">
            <button
              v-if="checkedKeyList.length > 0"
              type="button"
              class="btn btn-danger btn-sm"
              :disabled="isReadOnly"
              :title="isReadOnly ? '只读保护模式下禁止删除' : '批量删除选中 Key'"
              @click="deleteKeys(checkedKeyList)"
            >
              删 {{ checkedKeyList.length }}
            </button>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              :disabled="isReadOnly"
              :title="isReadOnly ? '只读保护模式下禁止新建' : '新建 Key'"
              @click="createOpen = !createOpen"
            >
              <Plus class="w-3.5 h-3.5" />
              <span>新建</span>
            </button>
          </div>
        </div>

        <!-- 快捷新建面板 -->
        <div v-if="createOpen && !isReadOnly" class="p-2.5 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-app)] space-y-2">
          <div class="grid grid-cols-3 gap-1.5">
            <input v-model="createForm.key" placeholder="Key 名称" class="field-input mono col-span-2 py-1 text-[12px]" />
            <select v-model="createForm.keyType" class="field-input py-1 text-[12px]">
              <option value="string">string</option>
              <option value="hash">hash</option>
              <option value="list">list</option>
              <option value="set">set</option>
              <option value="zset">zset</option>
            </select>
          </div>
          <div v-if="createForm.keyType === 'hash'" class="grid grid-cols-2 gap-1.5">
            <input v-model="createForm.field" placeholder="Field" class="field-input mono py-1 text-[12px]" />
            <input v-model="createForm.value" placeholder="Value" class="field-input mono py-1 text-[12px]" />
          </div>
          <div v-else-if="createForm.keyType === 'zset'" class="grid grid-cols-3 gap-1.5">
            <input v-model.number="createForm.score" type="number" placeholder="Score" class="field-input mono py-1 text-[12px]" />
            <input v-model="createForm.value" placeholder="Member" class="field-input mono col-span-2 py-1 text-[12px]" />
          </div>
          <input v-else v-model="createForm.value" placeholder="初始值" class="field-input mono py-1 text-[12px]" />
          <div class="flex items-center justify-between gap-2">
            <input v-model.number="createForm.ttl" type="number" placeholder="TTL 秒(-1永久)" class="field-input mono py-1 w-28 text-[11.5px]" />
            <div class="flex gap-1.5">
              <button type="button" class="btn btn-sm" @click="createOpen = false">取消</button>
              <button type="button" class="btn btn-primary btn-sm" @click="submitCreateKey(false)">保存</button>
            </div>
          </div>
        </div>
      </div>

      <!-- Key 列表 -->
      <div class="flex-1 overflow-y-auto scroller p-1.5 space-y-1">
        <div v-if="keys.length === 0 && !scanning" class="py-10 text-center text-[12px] text-[var(--text-muted)]">
          当前条件未扫描到 Key{{ !finished && cursor !== '0' ? '（可点击下方「SCAN 下一页」继续扫描）' : '' }}
        </div>

        <template v-if="treeMode">
          <RedisKeyTreeNode
            v-for="node in keyTreeNodes"
            :key="node.id"
            :node="node"
            :depth="0"
            :expanded-prefixes="expandedPrefixes"
            :selected-keys="selectedKeys"
            :active-key="activeKey"
            :type-color="typeColor"
            @toggle-prefix="togglePrefix"
            @open-key="openKey"
            @toggle-select="toggleSelectKey"
          />
        </template>

        <template v-else>
          <div
            v-for="item in keys"
            :key="item.key"
            class="flex items-center gap-1.5 px-2 py-1 rounded cursor-pointer text-[12px]"
            :class="activeKey === item.key ? 'bg-[var(--brand)]/15 text-[var(--brand)]' : 'hover:bg-[var(--bg-hover)]'"
            @click="openKey(item.key)"
          >
            <input v-model="selectedKeys[item.key]" type="checkbox" @click.stop />
            <span class="px-1 rounded text-[10px] font-semibold uppercase shrink-0" :class="typeColor(item.keyType)">
              {{ item.keyType.slice(0, 3) }}
            </span>
            <span class="mono truncate-line flex-1" :title="item.key">{{ item.key }}</span>
          </div>
        </template>
      </div>

      <div class="px-2.5 py-1.5 border-t border-[var(--border-subtle)] flex items-center justify-between text-[11.5px] text-[var(--text-muted)] tabular-nums">
        <span>已加载 {{ keys.length }} 个 Key</span>
        <button
          v-if="!finished && cursor !== '0'"
          type="button"
          class="text-[var(--brand)] hover:underline cursor-pointer"
          :disabled="scanning"
          @click="runScan(false)"
        >
          SCAN 下一页
        </button>
        <span v-else-if="finished">已全部扫描</span>
      </div>
    </div>

    <!-- 右栏：Key 详情编辑器 -->
    <div class="flex-1 min-w-0 flex flex-col bg-[var(--bg-app)]">
      <div v-if="!detail && !loadingDetail" class="flex-1 flex flex-col items-center justify-center text-[var(--text-muted)] gap-2">
        <KeyRound class="w-8 h-8 opacity-40" />
        <p class="text-[13px] m-0">在左侧点击任意 Key 查看或编辑内容</p>
      </div>

      <div v-else-if="loadingDetail" class="flex-1 flex items-center justify-center text-[var(--text-muted)]">
        正在加载 Key 详情...
      </div>

      <template v-else-if="detail">
        <!-- Key 元信息头部 -->
        <div class="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]">
          <div class="flex items-center gap-2 min-w-0">
            <span class="px-2 py-0.5 rounded text-[11px] font-semibold uppercase" :class="typeColor(detail.keyType)">
              {{ detail.keyType }}
            </span>
            <span class="mono font-semibold text-[13.5px] truncate-line" :title="detail.key">
              {{ detail.key }}
            </span>
            <button
              type="button"
              class="btn btn-sm px-1.5"
              title="复制 Key 名称"
              @click="copyActiveKey"
            >
              <Copy class="w-3 h-3" />
            </button>
          </div>

          <div class="flex items-center gap-2">
            <div class="flex items-center gap-1 text-[12px]">
              <Clock class="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span class="text-[var(--text-muted)]">TTL:</span>
              <input
                v-model.number="ttlDraft"
                type="number"
                :disabled="isReadOnly"
                class="field-input mono w-24 py-0.5 px-2 text-[12px] tabular-nums"
              />
              <button
                type="button"
                class="btn btn-sm"
                :disabled="isReadOnly"
                :title="isReadOnly ? '只读保护模式下不可修改 TTL' : '设置 TTL'"
                @click="saveTtl(ttlDraft)"
              >
                设 TTL
              </button>
              <button
                type="button"
                class="btn btn-sm"
                :disabled="isReadOnly"
                :title="isReadOnly ? '只读保护模式下不可修改 TTL' : '设为永不过期'"
                @click="saveTtl(-1)"
              >
                永不过期
              </button>
            </div>
            <button
              type="button"
              class="btn btn-danger btn-sm"
              :disabled="isReadOnly"
              :title="isReadOnly ? '只读保护模式下禁止删除' : '删除该 Key'"
              @click="deleteKeys([detail.key])"
            >
              <Trash2 class="w-3.5 h-3.5" />
              <span>删除</span>
            </button>
          </div>
        </div>

        <div
          v-if="detail.truncated"
          class="px-4 py-1.5 bg-amber-500/10 border-b border-amber-500/30 text-amber-500 text-[12px]"
        >
          大 Key 保护：当前共有 {{ detail.length }} 项，仅预览前 200 项避免界面卡顿。
        </div>

        <!-- String 视图（CodeMirror + JSON 高亮/查找） -->
        <div v-if="detail.keyType === 'string'" class="flex-1 p-4 flex flex-col gap-2 min-h-0">
          <div class="flex items-center justify-between text-[12px] text-[var(--text-muted)]">
            <span class="tabular-nums">大小：{{ detail.length }} 字节 · 耗时 {{ detail.elapsedMs }} ms（Ctrl+F 可搜索）</span>
            <div class="flex items-center gap-2">
              <button type="button" class="btn btn-sm" :disabled="isReadOnly" @click="formatStringJson">
                <Sparkles class="w-3.5 h-3.5" />
                <span>JSON 格式化</span>
              </button>
              <button type="button" class="btn btn-primary btn-sm" :disabled="isReadOnly" @click="saveStringValue(false)">
                <Save class="w-3.5 h-3.5" />
                <span>保存值</span>
              </button>
            </div>
          </div>
          <div
            ref="stringEditorHost"
            class="flex-1 min-h-0 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden"
          />
        </div>

        <!-- Hash 视图 -->
        <div v-else-if="detail.keyType === 'hash'" class="flex-1 p-4 flex flex-col gap-3 min-h-0">
          <div v-if="!isReadOnly" class="flex items-center gap-2">
            <input v-model="newEntryArg1" placeholder="Field" class="field-input mono w-56 py-1" />
            <input v-model="newEntryArg2" placeholder="Value" class="field-input mono flex-1 py-1" />
            <button type="button" class="btn btn-primary btn-sm" @click="mutateCollection('hset', newEntryArg1, newEntryArg2)">
              HSET 写入
            </button>
          </div>
          <div class="flex-1 overflow-auto scroller rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
            <table class="data-grid">
              <thead>
                <tr>
                  <th class="w-60">Field</th>
                  <th>Value</th>
                  <th v-if="!isReadOnly" class="w-20 text-center">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="entry in detail.hashEntries" :key="entry.field">
                  <td class="mono font-medium">{{ entry.field }}</td>
                  <td class="mono">{{ entry.value }}</td>
                  <td v-if="!isReadOnly" class="text-center">
                    <button
                      type="button"
                      class="text-[var(--danger)] hover:underline text-[11.5px] cursor-pointer"
                      @click="mutateCollection('hdel', entry.field)"
                    >
                      删除
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>

        <!-- List 视图 -->
        <div v-else-if="detail.keyType === 'list'" class="flex-1 p-4 flex flex-col gap-3 min-h-0">
          <div v-if="!isReadOnly" class="flex items-center gap-2">
            <input v-model="newEntryArg1" placeholder="新元素值" class="field-input mono flex-1 py-1" />
            <button type="button" class="btn btn-primary btn-sm" @click="mutateCollection('rpush', newEntryArg1)">
              RPUSH 追加
            </button>
          </div>
          <div class="flex-1 overflow-auto scroller rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
            <table class="data-grid">
              <thead>
                <tr>
                  <th class="w-20">Index</th>
                  <th>Element</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="(item, idx) in detail.listItems" :key="idx">
                  <td class="mono tabular-nums text-[var(--text-muted)]">{{ idx }}</td>
                  <td class="mono">{{ item }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>

        <!-- Set 视图 -->
        <div v-else-if="detail.keyType === 'set'" class="flex-1 p-4 flex flex-col gap-3 min-h-0">
          <div v-if="!isReadOnly" class="flex items-center gap-2">
            <input v-model="newEntryArg1" placeholder="Member" class="field-input mono flex-1 py-1" />
            <button type="button" class="btn btn-primary btn-sm" @click="mutateCollection('sadd', newEntryArg1)">
              SADD 添加
            </button>
          </div>
          <div class="flex-1 overflow-auto scroller rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
            <table class="data-grid">
              <thead>
                <tr>
                  <th>Member</th>
                  <th v-if="!isReadOnly" class="w-20 text-center">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="m in detail.setMembers" :key="m">
                  <td class="mono">{{ m }}</td>
                  <td v-if="!isReadOnly" class="text-center">
                    <button
                      type="button"
                      class="text-[var(--danger)] hover:underline text-[11.5px] cursor-pointer"
                      @click="mutateCollection('srem', m)"
                    >
                      移除
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>

        <!-- ZSet 视图 -->
        <div v-else-if="detail.keyType === 'zset'" class="flex-1 p-4 flex flex-col gap-3 min-h-0">
          <div v-if="!isReadOnly" class="flex items-center gap-2">
            <input v-model.number="newEntryScore" type="number" placeholder="Score" class="field-input mono w-32 py-1" />
            <input v-model="newEntryArg1" placeholder="Member" class="field-input mono flex-1 py-1" />
            <button type="button" class="btn btn-primary btn-sm" @click="mutateCollection('zadd', newEntryArg1, undefined, newEntryScore)">
              ZADD 添加
            </button>
          </div>
          <div class="flex-1 overflow-auto scroller rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
            <table class="data-grid">
              <thead>
                <tr>
                  <th class="w-32">Score</th>
                  <th>Member</th>
                  <th v-if="!isReadOnly" class="w-20 text-center">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="z in detail.zsetEntries" :key="z.member">
                  <td class="mono tabular-nums">{{ z.score }}</td>
                  <td class="mono">{{ z.member }}</td>
                  <td v-if="!isReadOnly" class="text-center">
                    <button
                      type="button"
                      class="text-[var(--danger)] hover:underline text-[11.5px] cursor-pointer"
                      @click="mutateCollection('zrem', z.member)"
                    >
                      移除
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </template>
    </div>
  </div>
</template>
