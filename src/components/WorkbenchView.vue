<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import {
  Plus,
  Search,
  Database,
  Layers,
  Star,
  Copy,
  Terminal,
  LayoutGrid,
  List,
  Pencil,
  MoreHorizontal,
  Lock,
  Loader2,
  FolderOpen,
  History,
  CheckCircle2,
  XCircle,
  Play,
  Plug,
} from '@lucide/vue'
import { api, isTauriRuntime } from '../api/bridge'
import { useConnectionStore } from '../stores/connections'
import { useWorkspaceStore } from '../stores/workspace'
import {
  ENV_SHORT_LABELS,
  type ConnectionDto,
  type EnvType,
  type HistoryItem,
} from '../types/db'

const props = defineProps<{
  active: boolean
}>()

const emit = defineEmits<{
  (e: 'create'): void
  (e: 'edit', conn: ConnectionDto): void
}>()

const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const keyword = ref('')
const filterKind = ref<'all' | 'fav' | 'online' | 'prod' | 'test'>('all')
const savedLayout = localStorage.getItem('litedb-wb-layout')
const layoutMode = ref<'grid' | 'list'>(savedLayout === 'list' ? 'list' : 'grid')
const recentHistory = ref<HistoryItem[]>([])

const MYSQL_SYSTEM_DBS = new Set([
  'information_schema',
  'mysql',
  'performance_schema',
  'sys',
])

function setLayoutMode(mode: 'grid' | 'list') {
  layoutMode.value = mode
  localStorage.setItem('litedb-wb-layout', mode)
}

async function loadRecentHistory() {
  if (!isTauriRuntime()) {
    recentHistory.value = []
    return
  }
  try {
    const list = await api.listHistory()
    recentHistory.value = list.slice(0, 5)
  } catch {
    // 静默忽略历史读取失败
  }
}

onMounted(loadRecentHistory)
watch(
  () => props.active,
  (isActive) => {
    if (isActive) loadRecentHistory()
  },
)

const totalCount = computed(() => connStore.connections.length)
const onlineCount = computed(
  () =>
    connStore.connections.filter(
      (c) => connStore.runtime[c.id]?.status === 'connected',
    ).length,
)
const prodCount = computed(
  () => connStore.connections.filter((c) => c.env === 'prod').length,
)

const filteredConnections = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  const list = connStore.connections.filter((c) => {
    if (filterKind.value === 'fav' && !connStore.isFavorite(c.id)) return false
    if (filterKind.value === 'online' && connStore.runtime[c.id]?.status !== 'connected') {
      return false
    }
    if (filterKind.value === 'prod' && c.env !== 'prod') return false
    if (filterKind.value === 'test' && c.env !== 'test') return false
    if (!kw) return true
    return (
      c.name.toLowerCase().includes(kw) ||
      c.host.toLowerCase().includes(kw) ||
      c.group.toLowerCase().includes(kw) ||
      c.database.toLowerCase().includes(kw)
    )
  })
  return [...list].sort((a, b) => {
    const aFav = connStore.isFavorite(a.id) ? 1 : 0
    const bFav = connStore.isFavorite(b.id) ? 1 : 0
    return bFav - aFav
  })
})

const hasGroups = computed(
  () =>
    filterKind.value !== 'fav' &&
    filteredConnections.value.some((c) => c.group.trim().length > 0),
)

const groupedSections = computed(() => {
  if (!hasGroups.value) {
    return [{ name: '', items: filteredConnections.value }]
  }
  const map = new Map<string, ConnectionDto[]>()
  for (const c of filteredConnections.value) {
    const g = c.group.trim() || '未分组'
    const arr = map.get(g)
    if (arr) arr.push(c)
    else map.set(g, [c])
  }
  return Array.from(map.entries()).map(([name, items]) => ({ name, items }))
})

function envBarColor(env: EnvType) {
  switch (env) {
    case 'prod':
      return 'bg-[var(--env-prod)]'
    case 'staging':
      return 'bg-[var(--env-staging)]'
    case 'test':
      return 'bg-[var(--env-test)]'
    case 'dev':
      return 'bg-[var(--env-dev)]'
    default:
      return 'bg-[var(--env-local)]'
  }
}

function envPillClass(env: EnvType) {
  switch (env) {
    case 'prod':
      return 'text-[var(--env-prod)] bg-[var(--env-prod-soft)]'
    case 'staging':
      return 'text-[var(--env-staging)] bg-[var(--env-staging-soft)]'
    case 'test':
      return 'text-[var(--env-test)] bg-[var(--env-test-soft)]'
    case 'dev':
      return 'text-[var(--env-dev)] bg-[var(--env-dev-soft)]'
    default:
      return 'text-[var(--env-local)] bg-[var(--env-local-soft)]'
  }
}

function mysqlUserDbs(connId: string): string[] {
  const all = connStore.runtime[connId]?.databases ?? []
  return all.filter((d) => !MYSQL_SYSTEM_DBS.has(d.toLowerCase()))
}

function redisActiveDbs(connId: string) {
  const all = connStore.runtime[connId]?.redisDbs ?? []
  const nonEmpty = all.filter((d) => d.keys > 0)
  return (nonEmpty.length > 0 ? nonEmpty : all).slice(0, 4)
}

async function ensureConnected(conn: ConnectionDto): Promise<boolean> {
  const rt = connStore.ensureRuntime(conn.id)
  if (rt.status === 'connected') {
    connStore.markRecent(conn.id)
    return true
  }
  await connStore.connectOrRefresh(conn.id)
  return connStore.runtime[conn.id]?.status === 'connected'
}

async function handlePrimaryAction(conn: ConnectionDto) {
  const rt = connStore.ensureRuntime(conn.id)
  if (rt.status !== 'connected') {
    await connStore.connectOrRefresh(conn.id)
    return
  }
  connStore.markRecent(conn.id)
  if (conn.dbType === 'mysql') {
    const userDbs = mysqlUserDbs(conn.id)
    const targetDb =
      (conn.database && rt.databases.includes(conn.database) ? conn.database : '') ||
      userDbs[0] ||
      rt.databases[0]
    if (targetDb) {
      openMysqlDb(conn, targetDb)
    } else {
      await openMysqlSql(conn)
    }
  } else {
    openRedisBrowser(conn, conn.redisDb || 0)
  }
}

function openMysqlDb(conn: ConnectionDto, db: string) {
  const rt = connStore.ensureRuntime(conn.id)
  rt.expanded = true
  rt.expandedDatabases[db] = true
  connStore.markRecent(conn.id)
  wsStore.openOrFocusTab({
    kind: 'mysql-database',
    title: db,
    connId: conn.id,
    database: db,
  })
}

async function openMysqlSql(conn: ConnectionDto) {
  if (!(await ensureConnected(conn))) return
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${conn.database || conn.name}`,
    connId: conn.id,
    database: conn.database || undefined,
  })
}

async function openRedisBrowser(conn: ConnectionDto, db: number) {
  if (!(await ensureConnected(conn))) return
  wsStore.openOrFocusTab({
    kind: 'redis-browser',
    title: `${conn.name} · db${db}`,
    connId: conn.id,
    redisDb: db,
  })
}

async function openRedisCli(conn: ConnectionDto) {
  if (!(await ensureConnected(conn))) return
  const db = conn.redisDb || 0
  wsStore.openOrFocusTab({
    kind: 'redis-console',
    title: `CLI · ${conn.name} (db${db})`,
    connId: conn.id,
    redisDb: db,
  })
}

async function copyEndpoint(conn: ConnectionDto) {
  await navigator.clipboard.writeText(`${conn.host}:${conn.port}`)
  connStore.notify('success', '已复制连接地址')
}

function toggleReadOnlyWithConfirm(conn: ConnectionDto) {
  if (conn.readOnly && conn.env === 'prod') {
    wsStore.requestConfirm({
      title: '解锁【生产环境】写入权限？',
      description: `连接「${conn.name}」当前处于生产只读保护中。解锁后允许执行写入或修改操作，请务必谨慎！`,
      confirmLabel: '确认解锁写入',
      dangerEnv: true,
      connName: conn.name,
      onConfirm: async () => {
        await connStore.toggleReadOnly(conn.id, false)
      },
    })
    return
  }
  connStore.toggleReadOnly(conn.id, !conn.readOnly)
}

function openMoreMenu(e: MouseEvent, conn: ConnectionDto) {
  const isConnected = connStore.runtime[conn.id]?.status === 'connected'
  wsStore.openContextMenu(e, [
    {
      label: isConnected ? '刷新连接' : '连接数据库',
      action: () => connStore.connectOrRefresh(conn.id, isConnected),
    },
    ...(isConnected
      ? [
          {
            label: '断开连接',
            action: async () => {
              wsStore.closeTabsByConn(conn.id)
              await connStore.disconnect(conn.id)
            },
          },
        ]
      : []),
    {
      label: connStore.isFavorite(conn.id) ? '取消收藏' : '收藏连接',
      action: () => connStore.toggleFavorite(conn.id),
    },
    {
      label: conn.readOnly ? '解除只读保护' : '开启只读保护',
      action: () => toggleReadOnlyWithConfirm(conn),
    },
    { divider: true },
    {
      label: '复制连接地址',
      action: () => copyEndpoint(conn),
    },
    {
      label: '编辑连接',
      action: () => emit('edit', conn),
    },
    { divider: true },
    {
      label: '删除连接',
      danger: true,
      action: () => {
        wsStore.requestConfirm({
          title: '删除连接配置？',
          description: `确定要删除连接「${conn.name}」（${conn.host}:${conn.port}）吗？此操作仅删除本地保存的连接配置。`,
          confirmLabel: '确认删除',
          dangerEnv: conn.env === 'prod',
          onConfirm: async () => {
            wsStore.closeTabsByConn(conn.id)
            await connStore.removeConnection(conn.id)
          },
        })
      },
    },
  ])
}

async function openHistoryItem(item: HistoryItem) {
  const conn = connStore.getConn(item.connectionId)
  if (!conn) {
    await navigator.clipboard.writeText(item.command)
    connStore.notify('warning', '对应连接已删除，已复制命令')
    return
  }
  if (!(await ensureConnected(conn))) return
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
}
</script>

<template>
  <div class="h-full overflow-y-auto scroller bg-[var(--bg-app)]">
    <div class="w-full max-w-[1440px] mx-auto px-6 py-5 space-y-5">
      <!-- 顶部工作台工具与状态概览栏 -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-3">
          <h1 class="text-[18px] font-semibold tracking-tight m-0">工作台</h1>
          <div class="flex items-center gap-1.5 text-[11.5px] tabular-nums">
            <span class="px-2 py-0.5 rounded-full border border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[var(--text-secondary)]">
              实例 {{ totalCount }}
            </span>
            <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/10 text-emerald-500 font-medium">
              <span class="w-1.5 h-1.5 rounded-full bg-emerald-500" />
              在线 {{ onlineCount }}
            </span>
            <span
              v-if="prodCount > 0"
              class="px-2 py-0.5 rounded-full bg-[var(--env-prod-soft)] text-[var(--env-prod)] font-medium"
            >
              生产 {{ prodCount }}
            </span>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <div class="relative w-52">
            <Search class="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              v-model="keyword"
              type="search"
              placeholder="筛选名称、IP 或库..."
              class="field-input pl-8 py-1 text-[12px]"
            />
          </div>

          <div class="flex items-center gap-0.5 p-0.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[11.5px]">
            <button
              v-for="pill in [
                { id: 'all', label: '全部' },
                { id: 'fav', label: '收藏' },
                { id: 'online', label: '在线' },
                { id: 'prod', label: '生产' },
                { id: 'test', label: '测试' },
              ]"
              :key="pill.id"
              type="button"
              class="px-2 py-0.5 rounded-md transition-colors cursor-pointer"
              :class="
                filterKind === pill.id
                  ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium'
                  : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
              "
              @click="filterKind = pill.id as 'all' | 'fav' | 'online' | 'prod' | 'test'"
            >
              {{ pill.label }}
            </button>
          </div>

          <div class="flex items-center p-0.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
            <button
              type="button"
              class="p-1 rounded-md transition-colors cursor-pointer"
              :class="layoutMode === 'grid' ? 'bg-[var(--bg-hover)] text-[var(--text-primary)]' : 'text-[var(--text-muted)]'"
              title="网格视图"
              aria-label="网格视图"
              @click="setLayoutMode('grid')"
            >
              <LayoutGrid class="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              class="p-1 rounded-md transition-colors cursor-pointer"
              :class="layoutMode === 'list' ? 'bg-[var(--bg-hover)] text-[var(--text-primary)]' : 'text-[var(--text-muted)]'"
              title="列表视图"
              aria-label="列表视图"
              @click="setLayoutMode('list')"
            >
              <List class="w-3.5 h-3.5" />
            </button>
          </div>

          <button type="button" class="btn btn-primary btn-sm" @click="emit('create')">
            <Plus class="w-3.5 h-3.5" />
            <span>新建连接</span>
          </button>
        </div>
      </div>

      <!-- 连接列表区 -->
      <div
        v-if="filteredConnections.length === 0"
        class="py-14 text-center rounded-xl border border-dashed border-[var(--border-strong)] bg-[var(--bg-surface)] text-[12.5px] text-[var(--text-muted)]"
      >
        当前筛选条件下暂无匹配实例
      </div>

      <div v-else class="space-y-5">
        <section
          v-for="sec in groupedSections"
          :key="sec.name || '__flat__'"
          class="space-y-2.5"
        >
          <div
            v-if="hasGroups"
            class="flex items-center justify-between text-[12px] font-medium text-[var(--text-secondary)] px-0.5"
          >
            <span>{{ sec.name }}</span>
            <span class="text-[11px] text-[var(--text-muted)] tabular-nums">{{ sec.items.length }}</span>
          </div>

          <!-- 网格视图 -->
          <div
            v-if="layoutMode === 'grid'"
            class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5"
          >
            <div
              v-for="c in sec.items"
              :key="c.id"
              class="group relative overflow-hidden flex flex-col justify-between gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] p-3.5 transition-colors"
              @contextmenu="openMoreMenu($event, c)"
            >
              <span class="absolute left-0 top-0 bottom-0 w-[3px]" :class="envBarColor(c.env)" />

              <div class="space-y-2 pl-1">
                <!-- 头部：图标、名称、环境、收藏与状态 -->
                <div class="flex items-start justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <div class="w-7 h-7 rounded-lg bg-[var(--bg-elevated)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                      <Database v-if="c.dbType === 'mysql'" class="w-3.5 h-3.5 text-sky-400" />
                      <Layers v-else class="w-3.5 h-3.5 text-rose-400" />
                    </div>
                    <div class="min-w-0">
                      <div class="flex items-center gap-1.5 min-w-0">
                        <span class="font-semibold text-[13.5px] truncate-line" :title="c.name">
                          {{ c.name }}
                        </span>
                        <span
                          class="px-1.5 py-0 rounded text-[10px] font-medium shrink-0"
                          :class="envPillClass(c.env)"
                        >
                          {{ ENV_SHORT_LABELS[c.env] }}
                        </span>
                        <Lock
                          v-if="c.readOnly"
                          class="w-3 h-3 text-emerald-500 shrink-0"
                          title="只读保护中"
                        />
                      </div>
                      <div class="flex items-center gap-1.5 mt-0.5 text-[11px] text-[var(--text-muted)]">
                        <span class="uppercase mono">{{ c.dbType }}</span>
                        <span>·</span>
                        <span class="mono truncate-line">{{ c.host }}:{{ c.port }}</span>
                        <button
                          type="button"
                          class="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition-opacity shrink-0"
                          title="复制地址"
                          @click.stop="copyEndpoint(c)"
                        >
                          <Copy class="w-2.5 h-2.5" />
                        </button>
                      </div>
                    </div>
                  </div>

                  <div class="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      class="p-1 rounded hover:bg-[var(--bg-hover)] cursor-pointer transition-colors"
                      :class="connStore.isFavorite(c.id) ? 'text-amber-400' : 'text-[var(--text-muted)] opacity-50 group-hover:opacity-100'"
                      :title="connStore.isFavorite(c.id) ? '取消收藏' : '收藏此连接'"
                      @click.stop="connStore.toggleFavorite(c.id)"
                    >
                      <Star
                        class="w-3.5 h-3.5"
                        :class="connStore.isFavorite(c.id) ? 'fill-amber-400' : ''"
                      />
                    </button>

                    <span
                      v-if="connStore.runtime[c.id]?.status === 'connected'"
                      class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-emerald-500/10 text-[10.5px] text-emerald-500 tabular-nums"
                    >
                      <span class="w-1.5 h-1.5 rounded-full bg-emerald-500" />
                      {{ connStore.runtime[c.id]?.latencyMs ?? 0 }}ms
                    </span>
                    <span
                      v-else-if="connStore.runtime[c.id]?.status === 'connecting'"
                      class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--bg-elevated)] text-[10.5px] text-[var(--brand)]"
                    >
                      <Loader2 class="w-2.5 h-2.5 animate-spin" />
                      连接中
                    </span>
                    <span
                      v-else-if="connStore.runtime[c.id]?.status === 'error'"
                      class="px-1.5 py-0.5 rounded-full bg-[var(--env-prod-soft)] text-[10.5px] text-[var(--env-prod)]"
                      :title="connStore.runtime[c.id]?.error"
                    >
                      异常
                    </span>
                    <span
                      v-else
                      class="px-1.5 py-0.5 rounded-full bg-[var(--bg-elevated)] text-[10.5px] text-[var(--text-muted)]"
                    >
                      未连接
                    </span>
                  </div>
                </div>

                <!-- 库标签区域（固定最小高度确保网格卡片齐平） -->
                <div class="min-h-[26px] flex flex-wrap items-center gap-1 pt-0.5">
                  <template v-if="c.dbType === 'mysql' && connStore.runtime[c.id]?.status === 'connected'">
                    <button
                      v-for="db in mysqlUserDbs(c.id).slice(0, 4)"
                      :key="db"
                      type="button"
                      class="px-2 py-0.5 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-elevated)] hover:border-[var(--brand)] hover:text-[var(--brand)] mono text-[11px] truncate max-w-[135px] cursor-pointer transition-colors"
                      :title="`打开 ${db} 表清单`"
                      @click="openMysqlDb(c, db)"
                    >
                      {{ db }}
                    </button>
                    <span
                      v-if="mysqlUserDbs(c.id).length > 4"
                      class="px-1.5 py-0.5 rounded-md bg-[var(--bg-elevated)] text-[10.5px] text-[var(--text-muted)] tabular-nums"
                    >
                      +{{ mysqlUserDbs(c.id).length - 4 }}
                    </span>
                    <span
                      v-if="mysqlUserDbs(c.id).length === 0"
                      class="text-[11px] text-[var(--text-muted)]"
                    >
                      已连接 · 暂无业务库
                    </span>
                  </template>

                  <template v-else-if="c.dbType === 'redis' && connStore.runtime[c.id]?.status === 'connected'">
                    <button
                      v-for="item in redisActiveDbs(c.id)"
                      :key="item.db"
                      type="button"
                      class="px-2 py-0.5 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-elevated)] hover:border-[var(--brand)] hover:text-[var(--brand)] mono text-[11px] tabular-nums cursor-pointer transition-colors"
                      @click="openRedisBrowser(c, item.db)"
                    >
                      db{{ item.db }} ({{ item.keys }})
                    </button>
                  </template>

                  <span
                    v-else-if="connStore.runtime[c.id]?.status === 'error'"
                    class="text-[11px] text-[var(--danger)] truncate-line"
                    :title="connStore.runtime[c.id]?.error"
                  >
                    {{ connStore.runtime[c.id]?.error }}
                  </span>

                  <span v-else class="text-[11px] text-[var(--text-muted)]">
                    {{
                      c.dbType === 'mysql'
                        ? c.database
                          ? `默认库：${c.database}`
                          : '点击连接浏览全部数据库'
                        : `默认逻辑库：db${c.redisDb || 0}`
                    }}
                  </span>
                </div>
              </div>

              <!-- 卡片底部操作栏 -->
              <div class="flex items-center justify-between gap-2 pl-1 pt-2.5 border-t border-[var(--border-subtle)]">
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    class="btn btn-sm py-1 px-2.5 text-[11.5px]"
                    :class="connStore.runtime[c.id]?.status !== 'connected' ? 'btn-primary' : ''"
                    :disabled="connStore.runtime[c.id]?.status === 'connecting'"
                    @click="handlePrimaryAction(c)"
                  >
                    <Plug v-if="connStore.runtime[c.id]?.status !== 'connected'" class="w-3 h-3" />
                    <FolderOpen v-else class="w-3 h-3" />
                    <span>
                      {{
                        connStore.runtime[c.id]?.status !== 'connected'
                          ? '连接'
                          : c.dbType === 'mysql'
                            ? '浏览库'
                            : '浏览 Key'
                      }}
                    </span>
                  </button>

                  <button
                    v-if="c.dbType === 'mysql'"
                    type="button"
                    class="btn btn-sm py-1 px-2.5 text-[11.5px]"
                    @click="openMysqlSql(c)"
                  >
                    <Terminal class="w-3 h-3" />
                    <span>SQL</span>
                  </button>
                  <button
                    v-else
                    type="button"
                    class="btn btn-sm py-1 px-2.5 text-[11.5px]"
                    @click="openRedisCli(c)"
                  >
                    <Terminal class="w-3 h-3" />
                    <span>CLI</span>
                  </button>
                </div>

                <div class="flex items-center gap-1">
                  <button
                    type="button"
                    class="btn btn-icon opacity-70 group-hover:opacity-100"
                    title="编辑连接"
                    @click="emit('edit', c)"
                  >
                    <Pencil class="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    class="btn btn-icon opacity-70 group-hover:opacity-100"
                    title="更多操作"
                    @click="openMoreMenu($event, c)"
                  >
                    <MoreHorizontal class="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            </div>
          </div>

          <!-- 紧凑列表视图 -->
          <div v-else class="space-y-1.5">
            <div
              v-for="c in sec.items"
              :key="c.id"
              class="group relative overflow-hidden flex items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] pl-3.5 pr-2.5 py-2 transition-colors"
              @contextmenu="openMoreMenu($event, c)"
            >
              <span class="absolute left-0 top-0 bottom-0 w-[3px]" :class="envBarColor(c.env)" />

              <div class="flex items-center gap-2.5 min-w-0 flex-1">
                <button
                  type="button"
                  class="p-0.5 rounded hover:bg-[var(--bg-hover)] cursor-pointer shrink-0"
                  :class="connStore.isFavorite(c.id) ? 'text-amber-400' : 'text-[var(--text-muted)] opacity-45 group-hover:opacity-100'"
                  @click.stop="connStore.toggleFavorite(c.id)"
                >
                  <Star class="w-3.5 h-3.5" :class="connStore.isFavorite(c.id) ? 'fill-amber-400' : ''" />
                </button>
                <Database v-if="c.dbType === 'mysql'" class="w-3.5 h-3.5 text-sky-400 shrink-0" />
                <Layers v-else class="w-3.5 h-3.5 text-rose-400 shrink-0" />
                <span class="font-medium text-[13px] truncate-line max-w-[200px]">{{ c.name }}</span>
                <span
                  class="px-1.5 py-0 rounded text-[10px] font-medium shrink-0"
                  :class="envPillClass(c.env)"
                >
                  {{ ENV_SHORT_LABELS[c.env] }}
                </span>
                <Lock v-if="c.readOnly" class="w-3 h-3 text-emerald-500 shrink-0" title="只读保护中" />
                <span class="mono text-[11.5px] text-[var(--text-muted)] truncate-line">
                  {{ c.host }}:{{ c.port }}
                </span>
              </div>

              <div class="flex items-center gap-2 shrink-0">
                <span
                  v-if="connStore.runtime[c.id]?.status === 'connected'"
                  class="text-[11px] text-emerald-500 tabular-nums"
                >
                  {{ connStore.runtime[c.id]?.latencyMs ?? 0 }}ms
                </span>
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11.5px]"
                  :class="connStore.runtime[c.id]?.status !== 'connected' ? 'btn-primary' : ''"
                  @click="handlePrimaryAction(c)"
                >
                  {{ connStore.runtime[c.id]?.status !== 'connected' ? '连接' : c.dbType === 'mysql' ? '浏览库' : '浏览' }}
                </button>
                <button
                  type="button"
                  class="btn btn-sm py-0.5 px-2 text-[11.5px]"
                  @click="c.dbType === 'mysql' ? openMysqlSql(c) : openRedisCli(c)"
                >
                  {{ c.dbType === 'mysql' ? 'SQL' : 'CLI' }}
                </button>
                <button
                  type="button"
                  class="btn btn-icon"
                  title="更多操作"
                  @click="openMoreMenu($event, c)"
                >
                  <MoreHorizontal class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          </div>
        </section>
      </div>

      <!-- 最近执行 SQL / 命令快速复跑区 -->
      <section
        v-if="recentHistory.length > 0"
        class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] overflow-hidden"
      >
        <div class="flex items-center justify-between px-4 py-2.5 border-b border-[var(--border-subtle)]">
          <div class="flex items-center gap-2 text-[12.5px] font-medium">
            <History class="w-3.5 h-3.5 text-[var(--brand)]" />
            <span>最近执行</span>
          </div>
          <button
            type="button"
            class="text-[11.5px] text-[var(--brand)] hover:underline cursor-pointer"
            @click="wsStore.historyOpen = true"
          >
            查看全部历史
          </button>
        </div>

        <div class="divide-y divide-[var(--border-subtle)]">
          <div
            v-for="item in recentHistory"
            :key="item.id"
            class="group flex items-center justify-between gap-3 px-4 py-2 hover:bg-[var(--bg-hover)] cursor-pointer text-[12px]"
            @click="openHistoryItem(item)"
          >
            <div class="flex items-center gap-2.5 min-w-0 flex-1">
              <CheckCircle2 v-if="item.ok" class="w-3.5 h-3.5 text-emerald-500 shrink-0" />
              <XCircle v-else class="w-3.5 h-3.5 text-rose-500 shrink-0" />
              <span class="font-medium shrink-0 max-w-[130px] truncate-line">{{ item.connectionName }}</span>
              <span v-if="item.target" class="mono text-[11px] text-[var(--text-muted)] shrink-0">
                {{ item.target }}
              </span>
              <span class="mono text-[var(--text-secondary)] truncate-line flex-1" :title="item.command">
                {{ item.command }}
              </span>
            </div>

            <div class="flex items-center gap-2.5 shrink-0 text-[11px] text-[var(--text-muted)] tabular-nums">
              <span>{{ item.elapsedMs }} ms</span>
              <span class="inline-flex items-center gap-0.5 text-[var(--brand)] opacity-0 group-hover:opacity-100 transition-opacity">
                <Play class="w-3 h-3" />
                打开
              </span>
            </div>
          </div>
        </div>
      </section>

      <!-- 常用快捷键速查 -->
      <div class="flex flex-wrap items-center gap-x-5 gap-y-2 px-4 py-2.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[11.5px] text-[var(--text-secondary)]">
        <span class="inline-flex items-center gap-1.5">
          <span class="kbd-chip">Ctrl+Enter</span>
          <span>执行当前 SQL</span>
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="kbd-chip">Ctrl+Shift+Enter</span>
          <span>执行全部</span>
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="kbd-chip">Ctrl+F</span>
          <span>编辑器内查找</span>
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="kbd-chip">双击单元格</span>
          <span>行内编辑</span>
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="kbd-chip">中键 Tab</span>
          <span>快速关闭</span>
        </span>
      </div>
    </div>
  </div>
</template>
