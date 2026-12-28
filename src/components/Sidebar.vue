<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import {
  Plus,
  Search,
  Database,
  Layers,
  ChevronRight,
  ChevronDown,
  Table2,
  Terminal,
  Wrench,
  Pencil,
  Trash2,
  PowerOff,
  Lock,
  Loader2,
  RefreshCw,
  Folder,
  GripVertical,
  Eye,
  Code2,
} from '@lucide/vue'
import { useConnectionStore } from '../stores/connections'
import { useWorkspaceStore } from '../stores/workspace'
import {
  ENV_SHORT_LABELS,
  type ConnectionDto,
  type EnvType,
  type MysqlRoutineMeta,
} from '../types/db'
import { quoteSqlIdent } from '../utils/sql'

const emit = defineEmits<{
  (e: 'create'): void
  (e: 'edit', conn: ConnectionDto): void
}>()

const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const searchKeyword = ref('')
const envFilter = ref<'all' | 'prod' | 'test' | 'other'>('all')
const tableFilterByConn = ref<Record<string, string>>({})
const collapsedGroups = ref<Record<string, boolean>>({})
const showSystemDbsByConn = ref<Record<string, boolean>>({})
const expandedCategoryByDb = ref<Record<string, boolean>>({})
const renderLimitByCat = ref<Record<string, number>>({})
const DEFAULT_SIDEBAR_RENDER_LIMIT = 120

const MYSQL_SYSTEM_DBS = new Set([
  'information_schema',
  'mysql',
  'performance_schema',
  'sys',
])

const savedWidth = Number(localStorage.getItem('litedb-sidebar-width'))
const sidebarWidth = ref(
  Number.isFinite(savedWidth) && savedWidth >= 240 && savedWidth <= 460 ? savedWidth : 290,
)
let resizingSidebar = false

function startSidebarResize(e: PointerEvent) {
  e.preventDefault()
  resizingSidebar = true
  window.addEventListener('pointermove', onSidebarResizeMove)
  window.addEventListener('pointerup', stopSidebarResize)
}

function onSidebarResizeMove(e: PointerEvent) {
  if (!resizingSidebar) return
  sidebarWidth.value = Math.min(460, Math.max(240, Math.round(e.clientX)))
}

function stopSidebarResize() {
  if (!resizingSidebar) return
  resizingSidebar = false
  localStorage.setItem('litedb-sidebar-width', String(sidebarWidth.value))
  window.removeEventListener('pointermove', onSidebarResizeMove)
  window.removeEventListener('pointerup', stopSidebarResize)
}

onBeforeUnmount(() => {
  stopSidebarResize()
  cleanupDragListeners()
})

const UNGROUPED_LABEL = '未分组'

const filteredConnections = computed(() => {
  const kw = searchKeyword.value.trim().toLowerCase()
  return connStore.connections.filter((c) => {
    if (envFilter.value === 'prod' && c.env !== 'prod') return false
    if (envFilter.value === 'test' && c.env !== 'test') return false
    if (envFilter.value === 'other' && (c.env === 'prod' || c.env === 'test')) return false
    if (!kw) return true
    return (
      c.name.toLowerCase().includes(kw) ||
      c.host.toLowerCase().includes(kw) ||
      c.group.toLowerCase().includes(kw)
    )
  })
})

const hasNamedGroups = computed(() =>
  filteredConnections.value.some((c) => c.group.trim().length > 0),
)

const canDragSort = computed(
  () => envFilter.value === 'all' && !searchKeyword.value.trim(),
)

const groupedConnections = computed(() => {
  if (!hasNamedGroups.value) {
    return [{ name: '', items: filteredConnections.value }]
  }
  const map = new Map<string, ConnectionDto[]>()
  for (const c of filteredConnections.value) {
    const g = c.group.trim() || UNGROUPED_LABEL
    const list = map.get(g)
    if (list) list.push(c)
    else map.set(g, [c])
  }
  return Array.from(map.entries()).map(([name, items]) => ({ name, items }))
})

interface DragState {
  kind: 'conn' | 'group'
  id: string
  label: string
  startX: number
  startY: number
  currentX: number
  currentY: number
  active: boolean
}

interface DropTarget {
  kind: 'conn' | 'group-header' | 'group-block'
  id: string
  position: 'before' | 'after' | 'into'
}

const dragState = ref<DragState | null>(null)
const dropTarget = ref<DropTarget | null>(null)
let suppressClickUntil = 0

function cleanupDragListeners() {
  window.removeEventListener('pointermove', onDragPointerMove)
  window.removeEventListener('pointerup', onDragPointerUp)
  window.removeEventListener('pointercancel', onDragPointerUp)
}

function attachDragListeners() {
  window.addEventListener('pointermove', onDragPointerMove)
  window.addEventListener('pointerup', onDragPointerUp)
  window.addEventListener('pointercancel', onDragPointerUp)
}

function onConnPointerDown(e: PointerEvent, conn: ConnectionDto) {
  if (!canDragSort.value || e.button !== 0) return
  const target = e.target as HTMLElement | null
  if (target?.closest('button, input, a, select, textarea')) return
  dragState.value = {
    kind: 'conn',
    id: conn.id,
    label: conn.name,
    startX: e.clientX,
    startY: e.clientY,
    currentX: e.clientX,
    currentY: e.clientY,
    active: false,
  }
  dropTarget.value = null
  attachDragListeners()
}

function onGroupPointerDown(e: PointerEvent, groupName: string) {
  if (!canDragSort.value || !hasNamedGroups.value || e.button !== 0) return
  dragState.value = {
    kind: 'group',
    id: groupName,
    label: groupName,
    startX: e.clientX,
    startY: e.clientY,
    currentX: e.clientX,
    currentY: e.clientY,
    active: false,
  }
  dropTarget.value = null
  attachDragListeners()
}

function onDragPointerMove(e: PointerEvent) {
  const drag = dragState.value
  if (!drag) return
  drag.currentX = e.clientX
  drag.currentY = e.clientY

  if (!drag.active) {
    if (Math.hypot(e.clientX - drag.startX, e.clientY - drag.startY) < 5) {
      return
    }
    drag.active = true
  }

  const els = document.elementsFromPoint(e.clientX, e.clientY)
  let nextTarget: DropTarget | null = null

  if (drag.kind === 'conn') {
    for (const el of els) {
      const htmlEl = el as HTMLElement
      const connId = htmlEl.dataset?.dragConnId
      if (connId) {
        if (connId !== drag.id) {
          const rect = htmlEl.getBoundingClientRect()
          const pos = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after'
          nextTarget = { kind: 'conn', id: connId, position: pos }
        }
        break
      }
      const grpHeader = htmlEl.dataset?.dragGroupHeader
      if (grpHeader) {
        nextTarget = { kind: 'group-header', id: grpHeader, position: 'into' }
        break
      }
    }
  } else {
    for (const el of els) {
      const htmlEl = el as HTMLElement
      const grpBlock = htmlEl.dataset?.dragGroupBlock
      if (grpBlock && grpBlock !== '__flat__') {
        if (grpBlock !== drag.id) {
          const rect = htmlEl.getBoundingClientRect()
          const pos = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after'
          nextTarget = { kind: 'group-block', id: grpBlock, position: pos }
        }
        break
      }
    }
  }

  dropTarget.value = nextTarget
}

function applyDropReorder(drag: DragState, target: DropTarget) {
  const hasGroups = connStore.connections.some((c) => c.group.trim().length > 0)
  const groups: Array<{ name: string; items: ConnectionDto[] }> = []

  if (!hasGroups) {
    groups.push({
      name: '',
      items: connStore.connections.map((c) => ({ ...c })),
    })
  } else {
    const map = new Map<string, ConnectionDto[]>()
    for (const c of connStore.connections) {
      const g = c.group.trim() || UNGROUPED_LABEL
      const list = map.get(g)
      if (list) list.push({ ...c })
      else map.set(g, [{ ...c }])
    }
    for (const [name, items] of map.entries()) {
      groups.push({ name, items })
    }
  }

  if (drag.kind === 'conn') {
    let dragged: ConnectionDto | null = null
    for (const g of groups) {
      const idx = g.items.findIndex((c) => c.id === drag.id)
      if (idx >= 0) {
        dragged = g.items.splice(idx, 1)[0]
        break
      }
    }
    if (!dragged) return

    if (target.kind === 'group-header') {
      const realGroup = target.id === UNGROUPED_LABEL ? '' : target.id
      dragged.group = realGroup
      let dstGroup = groups.find((g) => g.name === target.id)
      if (!dstGroup) {
        dstGroup = { name: target.id, items: [] }
        groups.push(dstGroup)
      }
      dstGroup.items.push(dragged)
      collapsedGroups.value[target.id] = false
    } else if (target.kind === 'conn') {
      let inserted = false
      for (const g of groups) {
        const idx = g.items.findIndex((c) => c.id === target.id)
        if (idx >= 0) {
          dragged.group = g.items[idx].group
          const insertIdx = target.position === 'before' ? idx : idx + 1
          g.items.splice(insertIdx, 0, dragged)
          inserted = true
          break
        }
      }
      if (!inserted) return
    }
  } else if (drag.kind === 'group' && target.kind === 'group-block') {
    const srcIdx = groups.findIndex((g) => g.name === drag.id)
    const dstIdx = groups.findIndex((g) => g.name === target.id)
    if (srcIdx < 0 || dstIdx < 0 || srcIdx === dstIdx) return
    const [moved] = groups.splice(srcIdx, 1)
    const adjDst = srcIdx < dstIdx ? dstIdx - 1 : dstIdx
    const insertIdx = target.position === 'before' ? adjDst : adjDst + 1
    groups.splice(insertIdx, 0, moved)
  }

  const nextList = groups.flatMap((g) => g.items)
  void connStore.reorderConnections(nextList)
}

function onDragPointerUp() {
  cleanupDragListeners()
  const drag = dragState.value
  const target = dropTarget.value
  dragState.value = null
  dropTarget.value = null
  if (!drag?.active) return

  suppressClickUntil = Date.now() + 250
  if (target) {
    applyDropReorder(drag, target)
  }
}

function onGroupHeaderClick(groupName: string) {
  if (Date.now() < suppressClickUntil) return
  collapsedGroups.value[groupName] = !collapsedGroups.value[groupName]
}

function envDotColor(env: EnvType) {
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

async function handleToggleConn(conn: ConnectionDto) {
  if (Date.now() < suppressClickUntil) return
  const rt = connStore.ensureRuntime(conn.id)
  if (rt.status === 'connected') {
    rt.expanded = !rt.expanded
    return
  }
  await connStore.connectOrRefresh(conn.id)
}

function handleDeleteConn(conn: ConnectionDto) {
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
}

async function handleDisconnect(conn: ConnectionDto) {
  wsStore.closeTabsByConn(conn.id)
  await connStore.disconnect(conn.id)
}

function openMysqlQuery(conn: ConnectionDto, database?: string) {
  wsStore.openOrFocusTab({
    kind: 'mysql-query',
    title: `SQL · ${database || conn.name}`,
    connId: conn.id,
    database: database || conn.database || undefined,
  })
}

function openMysqlDatabase(conn: ConnectionDto, database: string) {
  wsStore.openOrFocusTab({
    kind: 'mysql-database',
    title: database,
    connId: conn.id,
    database,
  })
}

function openMysqlLocks(conn: ConnectionDto, database: string) {
  wsStore.openOrFocusTab({
    kind: 'mysql-locks',
    title: `锁表 · ${database}`,
    connId: conn.id,
    database,
  })
}

async function handleSelectDatabase(conn: ConnectionDto, db: string) {
  const rt = connStore.ensureRuntime(conn.id)
  rt.expandedDatabases[db] = true
  if (!rt.tablesByDb[db] || rt.tableErrorByDb[db]) {
    void connStore.loadMysqlTables(conn.id, db)
  }
  if (!rt.routinesByDb[db] || rt.routineErrorByDb[db]) {
    void connStore.loadMysqlRoutines(conn.id, db)
  }

  const active = wsStore.activeTab
  if (active && active.kind === 'mysql-query' && active.connId === conn.id) {
    if (active.database !== db) {
      wsStore.updateTabDatabase(active.id, db, `SQL · ${db}`)
      connStore.notify('info', `已切换当前 SQL 默认库为 ${db}`)
    }
    return
  }

  openMysqlDatabase(conn, db)
}

function openMysqlTable(conn: ConnectionDto, database: string, table: string, isView = false) {
  wsStore.openOrFocusTab({
    kind: 'mysql-table',
    title: table,
    connId: conn.id,
    database,
    table,
    isView,
  })
}

function openMysqlStructure(conn: ConnectionDto, database: string, table: string, isView = false) {
  wsStore.openOrFocusTab({
    kind: 'mysql-structure',
    title: `${isView ? '视图' : '结构'} · ${table}`,
    connId: conn.id,
    database,
    table,
    isView,
  })
}

function openMysqlRoutine(conn: ConnectionDto, database: string, routine: MysqlRoutineMeta) {
  const rType = routine.routineType.toUpperCase() === 'FUNCTION' ? 'FUNCTION' : 'PROCEDURE'
  wsStore.openOrFocusTab({
    kind: 'mysql-routine',
    title: `${rType === 'FUNCTION' ? '函数' : '过程'} · ${routine.name}`,
    connId: conn.id,
    database,
    routineName: routine.name,
    routineType: rType,
  })
}

function refreshDbObjects(connId: string, db: string) {
  void connStore.loadMysqlTables(connId, db)
  void connStore.loadMysqlRoutines(connId, db)
}

type DbObjCategory = 'tables' | 'views' | 'routines'

function categoryKey(connId: string, db: string, cat: DbObjCategory): string {
  return `${connId}\0${db}\0${cat}`
}

function isCategoryExpanded(connId: string, db: string, cat: DbObjCategory): boolean {
  const kw = (tableFilterByConn.value[connId] ?? '').trim()
  if (kw) {
    if (cat === 'tables' && filteredBaseTables(connId, db).length > 0) return true
    if (cat === 'views' && filteredViews(connId, db).length > 0) return true
    if (cat === 'routines' && filteredRoutines(connId, db).length > 0) return true
  }
  const key = categoryKey(connId, db, cat)
  if (key in expandedCategoryByDb.value) {
    return expandedCategoryByDb.value[key]
  }
  return cat === 'tables'
}

function toggleCategory(connId: string, db: string, cat: DbObjCategory) {
  const current = isCategoryExpanded(connId, db, cat)
  expandedCategoryByDb.value[categoryKey(connId, db, cat)] = !current
  if (!current && cat === 'routines') {
    const rt = connStore.ensureRuntime(connId)
    if (!rt.routinesByDb[db] && !rt.loadingRoutinesByDb[db]) {
      void connStore.loadMysqlRoutines(connId, db)
    }
  }
}

function openRedisBrowser(conn: ConnectionDto, db: number) {
  wsStore.openOrFocusTab({
    kind: 'redis-browser',
    title: `${conn.name} · db${db}`,
    connId: conn.id,
    redisDb: db,
  })
}

function openRedisConsole(conn: ConnectionDto, db: number) {
  wsStore.openOrFocusTab({
    kind: 'redis-console',
    title: `CLI · ${conn.name} (db${db})`,
    connId: conn.id,
    redisDb: db,
  })
}

function baseTables(connId: string, db: string) {
  const list = connStore.runtime[connId]?.tablesByDb[db] ?? []
  return list.filter((t) => !t.tableType.toUpperCase().includes('VIEW'))
}

function viewTables(connId: string, db: string) {
  const list = connStore.runtime[connId]?.tablesByDb[db] ?? []
  return list.filter((t) => t.tableType.toUpperCase().includes('VIEW'))
}

function filteredBaseTables(connId: string, db: string) {
  const list = baseTables(connId, db)
  const kw = (tableFilterByConn.value[connId] ?? '').trim().toLowerCase()
  if (!kw) return list
  return list.filter((t) => t.name.toLowerCase().includes(kw))
}

function filteredViews(connId: string, db: string) {
  const list = viewTables(connId, db)
  const kw = (tableFilterByConn.value[connId] ?? '').trim().toLowerCase()
  if (!kw) return list
  return list.filter((t) => t.name.toLowerCase().includes(kw))
}

function filteredRoutines(connId: string, db: string) {
  const list = connStore.runtime[connId]?.routinesByDb[db] ?? []
  const kw = (tableFilterByConn.value[connId] ?? '').trim().toLowerCase()
  if (!kw) return list
  return list.filter((r) => r.name.toLowerCase().includes(kw))
}

function getCatRenderLimit(connId: string, db: string, cat: DbObjCategory): number {
  const kw = (tableFilterByConn.value[connId] ?? '').trim()
  if (kw) return Number.MAX_SAFE_INTEGER
  return renderLimitByCat.value[categoryKey(connId, db, cat)] ?? DEFAULT_SIDEBAR_RENDER_LIMIT
}

function visibleCatItems<T>(connId: string, db: string, cat: DbObjCategory, list: T[]): T[] {
  const limit = getCatRenderLimit(connId, db, cat)
  return list.length > limit ? list.slice(0, limit) : list
}

function showMoreCatItems(connId: string, db: string, cat: DbObjCategory, showAll = false) {
  const key = categoryKey(connId, db, cat)
  if (showAll) {
    renderLimitByCat.value[key] = Number.MAX_SAFE_INTEGER
    return
  }
  const cur = renderLimitByCat.value[key] ?? DEFAULT_SIDEBAR_RENDER_LIMIT
  renderLimitByCat.value[key] = cur + 200
}

function visibleDbSections(connId: string): Array<{ isSystem: boolean; dbs: string[] }> {
  const all = connStore.runtime[connId]?.databases ?? []
  const userDbs = all.filter((d) => !MYSQL_SYSTEM_DBS.has(d.toLowerCase()))
  const sysDbs = all.filter((d) => MYSQL_SYSTEM_DBS.has(d.toLowerCase()))
  const sections: Array<{ isSystem: boolean; dbs: string[] }> = []
  if (userDbs.length > 0) sections.push({ isSystem: false, dbs: userDbs })
  if (sysDbs.length > 0) sections.push({ isSystem: true, dbs: sysDbs })
  return sections
}

function isActiveTable(connId: string, db: string, table: string): boolean {
  const t = wsStore.activeTab
  return (
    t !== null &&
    (t.kind === 'mysql-table' || t.kind === 'mysql-structure') &&
    t.connId === connId &&
    t.database === db &&
    t.table === table
  )
}

function isActiveRoutine(connId: string, db: string, routine: MysqlRoutineMeta): boolean {
  const t = wsStore.activeTab
  const rType = routine.routineType.toUpperCase() === 'FUNCTION' ? 'FUNCTION' : 'PROCEDURE'
  return (
    t !== null &&
    t.kind === 'mysql-routine' &&
    t.connId === connId &&
    t.database === db &&
    t.routineName === routine.name &&
    t.routineType === rType
  )
}

function isActiveDatabase(connId: string, db: string): boolean {
  const t = wsStore.activeTab
  return (
    t !== null &&
    (t.kind === 'mysql-database' || t.kind === 'mysql-query') &&
    t.connId === connId &&
    t.database === db
  )
}

function toggleConnReadOnly(conn: ConnectionDto) {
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

function openConnContextMenu(e: MouseEvent, conn: ConnectionDto) {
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
            action: () => handleDisconnect(conn),
          },
        ]
      : []),
    {
      label: conn.dbType === 'mysql' ? '新建 SQL 查询' : '打开 Redis CLI',
      action: async () => {
        if (!isConnected) await connStore.connectOrRefresh(conn.id)
        if (connStore.runtime[conn.id]?.status !== 'connected') return
        if (conn.dbType === 'mysql') openMysqlQuery(conn)
        else openRedisConsole(conn, conn.redisDb || 0)
      },
    },
    {
      label: conn.readOnly ? '解除只读保护' : '开启只读保护',
      action: () => toggleConnReadOnly(conn),
    },
    { divider: true },
    {
      label: '复制连接地址',
      action: async () => {
        await navigator.clipboard.writeText(`${conn.host}:${conn.port}`)
        connStore.notify('success', '已复制连接地址')
      },
    },
    {
      label: '编辑连接',
      action: () => emit('edit', conn),
    },
    { divider: true },
    {
      label: '删除连接',
      danger: true,
      action: () => handleDeleteConn(conn),
    },
  ])
}

function openDbContextMenu(e: MouseEvent, conn: ConnectionDto, db: string) {
  wsStore.openContextMenu(e, [
    {
      label: '打开库表清单',
      action: () => openMysqlDatabase(conn, db),
    },
    {
      label: '在此库新建 SQL 查询',
      action: () => openMysqlQuery(conn, db),
    },
    {
      label: '查询锁表情况',
      action: () => openMysqlLocks(conn, db),
    },
    {
      label: '刷新对象列表',
      action: () => refreshDbObjects(conn.id, db),
    },
    { divider: true },
    {
      label: '复制库名',
      action: async () => {
        await navigator.clipboard.writeText(db)
        connStore.notify('success', '已复制库名')
      },
    },
  ])
}

function openTableContextMenu(
  e: MouseEvent,
  conn: ConnectionDto,
  db: string,
  table: string,
  isView = false,
) {
  wsStore.openContextMenu(e, [
    {
      label: isView ? '浏览视图数据' : '浏览表数据',
      action: () => openMysqlTable(conn, db, table, isView),
    },
    {
      label: isView ? '查看视图定义 SQL' : '查看表结构与 DDL',
      action: () => openMysqlStructure(conn, db, table, isView),
    },
    {
      label: '新建 SELECT * 查询',
      action: () =>
        wsStore.openOrFocusTab({
          kind: 'mysql-query',
          title: `SQL · ${table}`,
          connId: conn.id,
          database: db,
          initialSql: `SELECT * FROM ${quoteSqlIdent(db)}.${quoteSqlIdent(table)} LIMIT 100;`,
        }),
    },
    { divider: true },
    {
      label: isView ? '复制视图名' : '复制表名',
      action: async () => {
        await navigator.clipboard.writeText(`${db}.${table}`)
        connStore.notify('success', isView ? '已复制视图名' : '已复制表名')
      },
    },
  ])
}

function openRoutineContextMenu(
  e: MouseEvent,
  conn: ConnectionDto,
  db: string,
  routine: MysqlRoutineMeta,
) {
  const isFunc = routine.routineType.toUpperCase() === 'FUNCTION'
  const fullName = `${quoteSqlIdent(db)}.${quoteSqlIdent(routine.name)}`
  wsStore.openContextMenu(e, [
    {
      label: '查看定义源码',
      action: () => openMysqlRoutine(conn, db, routine),
    },
    {
      label: '打开调用 SQL 模板',
      action: () =>
        wsStore.openOrFocusTab({
          kind: 'mysql-query',
          title: `SQL · ${routine.name}`,
          connId: conn.id,
          database: db,
          initialSql: isFunc ? `SELECT ${fullName}();` : `CALL ${fullName}();`,
        }),
    },
    { divider: true },
    {
      label: isFunc ? '复制函数名' : '复制存储过程名',
      action: async () => {
        await navigator.clipboard.writeText(`${db}.${routine.name}`)
        connStore.notify('success', '已复制名称')
      },
    },
  ])
}
</script>

<template>
  <aside
    class="relative shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-surface)] flex flex-col min-h-0 select-none"
    :style="{ width: `${sidebarWidth}px` }"
  >
    <!-- 顶部新建与搜索 -->
    <div class="p-2.5 border-b border-[var(--border-subtle)] space-y-2">
      <div class="flex items-center gap-1.5">
        <div class="relative flex-1 min-w-0">
          <Search
            class="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
          />
          <input
            v-model="searchKeyword"
            type="search"
            placeholder="搜索连接名、IP 或分组..."
            class="field-input pl-8 py-1 text-[12px]"
          />
        </div>
        <button
          type="button"
          class="btn btn-primary btn-sm shrink-0"
          title="新建 MySQL 或 Redis 连接"
          @click="emit('create')"
        >
          <Plus class="w-3.5 h-3.5" />
          <span>新建</span>
        </button>
      </div>

      <!-- 环境过滤药丸 -->
      <div class="flex items-center gap-1 text-[11px]">
        <button
          v-for="tab in [
            { id: 'all', label: '全部' },
            { id: 'prod', label: '生产' },
            { id: 'test', label: '测试' },
            { id: 'other', label: '其他' },
          ]"
          :key="tab.id"
          type="button"
          class="px-2 py-0.5 rounded-md transition-colors cursor-pointer"
          :class="
            envFilter === tab.id
              ? 'bg-[var(--brand)] text-[var(--brand-fg)] font-medium'
              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
          "
          @click="envFilter = tab.id as 'all' | 'prod' | 'test' | 'other'"
        >
          {{ tab.label }}
        </button>
      </div>
    </div>

    <!-- 连接列表与对象树 -->
    <div class="flex-1 overflow-y-auto scroller p-2 space-y-1.5">
      <div
        v-if="connStore.loadingList"
        class="text-center py-8 text-[12px] text-[var(--text-muted)]"
      >
        正在加载连接配置...
      </div>

      <div
        v-else-if="filteredConnections.length === 0"
        class="text-center py-10 px-4 space-y-2"
      >
        <p class="text-[12.5px] text-[var(--text-secondary)]">暂无匹配的数据库连接</p>
        <p class="text-[11.5px] text-[var(--text-muted)]">
          点击右上角「新建」添加你的 MySQL 或 Redis 实例
        </p>
      </div>

      <div
        v-for="grp in groupedConnections"
        :key="grp.name || '__flat__'"
        :data-drag-group-block="grp.name || '__flat__'"
        class="relative space-y-1.5"
        :class="
          dragState?.active && dragState.kind === 'group' && dragState.id === grp.name
            ? 'opacity-45'
            : ''
        "
      >
        <div
          v-if="
            dragState?.active &&
            dropTarget?.kind === 'group-block' &&
            dropTarget.id === grp.name &&
            dropTarget.position === 'before'
          "
          class="h-[2px] rounded-full bg-[var(--brand)] mx-1"
        />

        <button
          v-if="hasNamedGroups"
          type="button"
          :data-drag-group-header="grp.name"
          class="group/grp w-full flex items-center justify-between px-1.5 py-1 rounded text-[11px] font-medium transition-colors cursor-pointer"
          :class="
            dragState?.active &&
            dropTarget?.kind === 'group-header' &&
            dropTarget.id === grp.name
              ? 'bg-[var(--brand)]/15 text-[var(--brand)] ring-1 ring-[var(--brand)]'
              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
          "
          @click="onGroupHeaderClick(grp.name)"
          @pointerdown="onGroupPointerDown($event, grp.name)"
        >
          <span class="flex items-center gap-1 min-w-0">
            <GripVertical
              v-if="canDragSort"
              class="w-3 h-3 text-[var(--text-muted)] opacity-0 group-hover/grp:opacity-70 shrink-0 cursor-grab"
            />
            <ChevronRight
              v-if="collapsedGroups[grp.name]"
              class="w-3 h-3 text-[var(--text-muted)] shrink-0"
            />
            <ChevronDown v-else class="w-3 h-3 text-[var(--text-muted)] shrink-0" />
            <Folder class="w-3 h-3 text-[var(--text-muted)] shrink-0" />
            <span class="truncate-line">{{ grp.name }}</span>
          </span>
          <span class="tabular-nums text-[10.5px] text-[var(--text-muted)]">{{ grp.items.length }}</span>
        </button>

        <div v-if="!hasNamedGroups || !collapsedGroups[grp.name]" class="space-y-1.5">
          <div
            v-for="conn in grp.items"
            :key="conn.id"
            :data-drag-conn-id="conn.id"
            class="relative overflow-hidden rounded-lg border transition-colors"
            :class="[
              connStore.runtime[conn.id]?.status === 'connected'
                ? 'border-[var(--border-strong)] bg-[var(--bg-elevated)]/60'
                : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)]',
              dragState?.active && dragState.kind === 'conn' && dragState.id === conn.id
                ? 'opacity-40'
                : '',
            ]"
          >
            <!-- 连接拖拽插入指示线 -->
            <span
              v-if="
                dragState?.active &&
                dropTarget?.kind === 'conn' &&
                dropTarget.id === conn.id &&
                dropTarget.position === 'before'
              "
              class="absolute top-0 left-0 right-0 h-[2px] bg-[var(--brand)] z-10 pointer-events-none"
            />
            <span
              v-if="
                dragState?.active &&
                dropTarget?.kind === 'conn' &&
                dropTarget.id === conn.id &&
                dropTarget.position === 'after'
              "
              class="absolute bottom-0 left-0 right-0 h-[2px] bg-[var(--brand)] z-10 pointer-events-none"
            />

            <!-- 左侧环境强调条 -->
            <span
              class="absolute left-0 top-0 bottom-0 w-[3px]"
              :class="envDotColor(conn.env)"
              aria-hidden="true"
            />
        <!-- 连接头行 -->
        <div
          class="group flex items-center gap-1.5 pl-2.5 pr-2 py-2 cursor-pointer"
          @pointerdown="onConnPointerDown($event, conn)"
          @click="handleToggleConn(conn)"
          @contextmenu="openConnContextMenu($event, conn)"
        >
          <GripVertical
            v-if="canDragSort"
            class="w-3 h-3 -ml-1 text-[var(--text-muted)] opacity-0 group-hover:opacity-60 shrink-0 cursor-grab"
          />
          <Loader2
            v-if="connStore.runtime[conn.id]?.status === 'connecting'"
            class="w-3.5 h-3.5 animate-spin text-[var(--brand)] shrink-0"
          />
          <Database
            v-else-if="conn.dbType === 'mysql'"
            class="w-3.5 h-3.5 text-sky-400 shrink-0"
          />
          <Layers v-else class="w-3.5 h-3.5 text-rose-400 shrink-0" />

          <div class="flex-1 min-w-0">
            <div class="flex items-center gap-1.5 min-w-0">
              <span class="font-medium text-[12.5px] truncate-line" :title="conn.name">
                {{ conn.name }}
              </span>
              <span
                class="px-1.5 py-0 rounded text-[10px] font-medium shrink-0"
                :class="envPillClass(conn.env)"
              >
                {{ ENV_SHORT_LABELS[conn.env] }}
              </span>
              <Lock
                v-if="conn.readOnly"
                class="w-3 h-3 text-emerald-500 shrink-0"
                title="已开启只读保护"
              />
            </div>
            <div class="mono text-[11px] text-[var(--text-muted)] truncate-line">
              {{ conn.host }}:{{ conn.port }}
            </div>
          </div>

          <!-- 默认展示在线延迟状态；悬停切换操作按钮 -->
          <div
            v-if="connStore.runtime[conn.id]?.status === 'connected'"
            class="flex group-hover:hidden group-focus-within:hidden items-center gap-1 text-[10.5px] text-emerald-500 tabular-nums shrink-0"
          >
            <span class="w-1.5 h-1.5 rounded-full bg-emerald-500" />
            <span>{{ connStore.runtime[conn.id]?.latencyMs ?? 0 }}ms</span>
          </div>

          <!-- 悬停操作按钮 -->
          <div
            class="hidden group-hover:flex group-focus-within:flex items-center gap-0.5 shrink-0"
            @click.stop
          >
            <button
              v-if="connStore.runtime[conn.id]?.status === 'connected'"
              type="button"
              class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] cursor-pointer"
              title="断开连接"
              @click="handleDisconnect(conn)"
            >
              <PowerOff class="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] cursor-pointer"
              title="编辑连接"
              @click="emit('edit', conn)"
            >
              <Pencil class="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--danger)] cursor-pointer"
              title="删除连接"
              @click="handleDeleteConn(conn)"
            >
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <!-- 连接错误提示 -->
        <div
          v-if="connStore.runtime[conn.id]?.status === 'error'"
          class="px-2.5 pb-2 text-[11px] text-[var(--danger)] flex items-start justify-between gap-2"
        >
          <span class="break-all">{{ connStore.runtime[conn.id]?.error }}</span>
          <button
            type="button"
            class="shrink-0 underline cursor-pointer"
            @click="connStore.connectOrRefresh(conn.id, true)"
          >
            重试
          </button>
        </div>

        <!-- 已连接对象树：MySQL -->
        <div
          v-if="
            conn.dbType === 'mysql' &&
            connStore.runtime[conn.id]?.status === 'connected' &&
            connStore.runtime[conn.id]?.expanded
          "
          class="border-t border-[var(--border-subtle)] px-2 py-1.5 space-y-1.5"
        >
          <div class="flex items-center gap-1">
            <input
              v-model="tableFilterByConn[conn.id]"
              type="search"
              placeholder="过滤表、视图、存储过程..."
              class="field-input py-0.5 px-2 text-[11.5px]"
            />
            <button
              type="button"
              class="btn btn-sm px-2 py-0.5 shrink-0"
              title="新建 SQL 查询窗口"
              @click="openMysqlQuery(conn)"
            >
              <Terminal class="w-3 h-3" />
              <span>SQL</span>
            </button>
          </div>

          <div class="space-y-0.5">
            <template v-for="sec in visibleDbSections(conn.id)" :key="sec.isSystem ? 'sys' : 'user'">
              <button
                v-if="sec.isSystem"
                type="button"
                class="w-full flex items-center justify-between px-1.5 py-1 mt-1 rounded hover:bg-[var(--bg-hover)] text-[11px] text-[var(--text-muted)] cursor-pointer"
                @click="showSystemDbsByConn[conn.id] = !showSystemDbsByConn[conn.id]"
              >
                <span class="flex items-center gap-1.5">
                  <ChevronDown
                    v-if="showSystemDbsByConn[conn.id]"
                    class="w-3 h-3 shrink-0"
                  />
                  <ChevronRight v-else class="w-3 h-3 shrink-0" />
                  <span>系统库</span>
                </span>
                <span class="tabular-nums text-[10.5px]">{{ sec.dbs.length }}</span>
              </button>

              <template v-if="!sec.isSystem || showSystemDbsByConn[conn.id]">
                <div
                  v-for="db in sec.dbs"
                  :key="db"
                >
                  <div
                    class="group flex items-center justify-between gap-1 px-1.5 py-1 rounded cursor-pointer text-[12px]"
                    :class="[
                      sec.isSystem ? 'pl-3' : '',
                      isActiveDatabase(conn.id, db)
                        ? 'bg-[var(--brand)]/12 text-[var(--brand)]'
                        : sec.isSystem
                          ? 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
                          : 'hover:bg-[var(--bg-hover)]',
                    ]"
                    @click="handleSelectDatabase(conn, db)"
                    @dblclick="openMysqlDatabase(conn, db)"
                    @contextmenu="openDbContextMenu($event, conn, db)"
                  >
                    <div class="flex items-center gap-1.5 min-w-0">
                      <button
                        type="button"
                        class="p-0.5 -ml-0.5 rounded hover:bg-[var(--bg-surface)] text-[var(--text-muted)] shrink-0 cursor-pointer"
                        title="仅展开/收起左侧表列表"
                        @click.stop="connStore.toggleDatabase(conn.id, db)"
                      >
                        <ChevronDown
                          v-if="connStore.runtime[conn.id]?.expandedDatabases[db]"
                          class="w-3.5 h-3.5"
                        />
                        <ChevronRight v-else class="w-3.5 h-3.5" />
                      </button>
                      <Database
                        class="w-3 h-3 shrink-0"
                        :class="isActiveDatabase(conn.id, db) ? 'text-[var(--brand)]' : 'text-[var(--text-muted)]'"
                      />
                      <span class="truncate-line font-medium" :title="db">{{ db }}</span>
                      <span
                        v-if="connStore.runtime[conn.id]?.tablesByDb[db]"
                        class="text-[10.5px] text-[var(--text-muted)] tabular-nums shrink-0"
                      >
                        {{ connStore.runtime[conn.id]?.tablesByDb[db].length }}
                      </span>
                    </div>
                    <div class="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 shrink-0" @click.stop>
                      <button
                        type="button"
                        class="p-0.5 rounded hover:bg-[var(--bg-surface)] text-[var(--text-secondary)] cursor-pointer"
                        title="刷新表、视图与存储过程"
                        @click="refreshDbObjects(conn.id, db)"
                      >
                        <RefreshCw class="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        class="p-0.5 rounded hover:bg-[var(--bg-surface)] text-[var(--brand)] cursor-pointer"
                        title="在此库新建 SQL 查询"
                        @click="openMysqlQuery(conn, db)"
                      >
                        <Terminal class="w-3 h-3" />
                      </button>
                    </div>
                  </div>

                  <!-- 表 / 视图 / 存储过程三级分组 -->
                  <div
                    v-if="connStore.runtime[conn.id]?.expandedDatabases[db]"
                    class="ml-3 pl-2 border-l border-[var(--border-subtle)] space-y-0.5 mt-0.5"
                  >
                    <!-- 1. 表 -->
                    <button
                      type="button"
                      class="w-full flex items-center justify-between px-1.5 py-0.5 rounded hover:bg-[var(--bg-hover)] text-[11px] text-[var(--text-secondary)] cursor-pointer"
                      @click="toggleCategory(conn.id, db, 'tables')"
                    >
                      <span class="flex items-center gap-1">
                        <ChevronDown v-if="isCategoryExpanded(conn.id, db, 'tables')" class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <ChevronRight v-else class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <Table2 class="w-3 h-3 text-[var(--brand)] shrink-0" />
                        <span class="font-medium">表</span>
                      </span>
                      <span class="tabular-nums text-[10.5px] text-[var(--text-muted)]">
                        {{ baseTables(conn.id, db).length }}
                      </span>
                    </button>

                    <div v-if="isCategoryExpanded(conn.id, db, 'tables')" class="ml-2.5 pl-1.5 border-l border-[var(--border-subtle)] space-y-0.5">
                      <div
                        v-if="connStore.runtime[conn.id]?.loadingTablesByDb[db]"
                        class="flex items-center gap-1.5 px-2 py-1 text-[11px] text-[var(--text-muted)]"
                      >
                        <Loader2 class="w-3 h-3 animate-spin shrink-0" />
                        <span>正在加载数据表...</span>
                      </div>
                      <div
                        v-else-if="connStore.runtime[conn.id]?.tableErrorByDb[db]"
                        class="px-2 py-1 text-[11px] text-[var(--danger)] flex items-start justify-between gap-2"
                      >
                        <span class="break-all">{{ connStore.runtime[conn.id]?.tableErrorByDb[db] }}</span>
                        <button
                          type="button"
                          class="shrink-0 underline cursor-pointer"
                          @click="connStore.loadMysqlTables(conn.id, db)"
                        >
                          重试
                        </button>
                      </div>
                      <template v-else>
                        <div
                          v-for="tbl in visibleCatItems(conn.id, db, 'tables', filteredBaseTables(conn.id, db))"
                          :key="tbl.name"
                          class="group flex items-center justify-between gap-1 px-1.5 py-0.5 rounded cursor-pointer text-[12px]"
                          :class="
                            isActiveTable(conn.id, db, tbl.name)
                              ? 'bg-[var(--brand)]/15 text-[var(--brand)] font-medium'
                              : 'hover:bg-[var(--bg-hover)]'
                          "
                          @click="openMysqlTable(conn, db, tbl.name, false)"
                          @contextmenu="openTableContextMenu($event, conn, db, tbl.name, false)"
                        >
                          <div class="flex items-center gap-1.5 min-w-0">
                            <Table2
                              class="w-3 h-3 shrink-0"
                              :class="isActiveTable(conn.id, db, tbl.name) ? 'text-[var(--brand)]' : 'text-[var(--text-muted)]'"
                            />
                            <span class="truncate-line" :title="tbl.comment ? `${tbl.name} (${tbl.comment})` : tbl.name">
                              {{ tbl.name }}
                            </span>
                          </div>
                          <button
                            type="button"
                            class="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-[var(--bg-surface)] text-[var(--text-secondary)] shrink-0 cursor-pointer"
                            title="查看表结构与 DDL"
                            @click.stop="openMysqlStructure(conn, db, tbl.name, false)"
                          >
                            <Wrench class="w-3 h-3" />
                          </button>
                        </div>
                        <div
                          v-if="filteredBaseTables(conn.id, db).length > getCatRenderLimit(conn.id, db, 'tables')"
                          class="flex items-center justify-between px-2 py-1 text-[11px] text-[var(--text-muted)]"
                        >
                          <button
                            type="button"
                            class="text-[var(--brand)] hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'tables', false)"
                          >
                            显示更多（余 {{ filteredBaseTables(conn.id, db).length - getCatRenderLimit(conn.id, db, 'tables') }} 张）
                          </button>
                          <button
                            type="button"
                            class="hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'tables', true)"
                          >
                            全部
                          </button>
                        </div>
                        <div
                          v-if="baseTables(conn.id, db).length === 0"
                          class="px-2 py-0.5 text-[11px] text-[var(--text-muted)]"
                        >
                          暂无数据表
                        </div>
                        <div
                          v-else-if="filteredBaseTables(conn.id, db).length === 0"
                          class="px-2 py-0.5 text-[11px] text-[var(--text-muted)]"
                        >
                          无匹配数据表
                        </div>
                      </template>
                    </div>

                    <!-- 2. 视图 -->
                    <button
                      type="button"
                      class="w-full flex items-center justify-between px-1.5 py-0.5 rounded hover:bg-[var(--bg-hover)] text-[11px] text-[var(--text-secondary)] cursor-pointer"
                      @click="toggleCategory(conn.id, db, 'views')"
                    >
                      <span class="flex items-center gap-1">
                        <ChevronDown v-if="isCategoryExpanded(conn.id, db, 'views')" class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <ChevronRight v-else class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <Eye class="w-3 h-3 text-amber-500 shrink-0" />
                        <span class="font-medium">视图</span>
                      </span>
                      <span class="tabular-nums text-[10.5px] text-[var(--text-muted)]">
                        {{ viewTables(conn.id, db).length }}
                      </span>
                    </button>

                    <div v-if="isCategoryExpanded(conn.id, db, 'views')" class="ml-2.5 pl-1.5 border-l border-[var(--border-subtle)] space-y-0.5">
                      <template v-if="filteredViews(conn.id, db).length > 0">
                        <div
                          v-for="v in visibleCatItems(conn.id, db, 'views', filteredViews(conn.id, db))"
                          :key="v.name"
                          class="group flex items-center justify-between gap-1 px-1.5 py-0.5 rounded cursor-pointer text-[12px]"
                          :class="
                            isActiveTable(conn.id, db, v.name)
                              ? 'bg-[var(--brand)]/15 text-[var(--brand)] font-medium'
                              : 'hover:bg-[var(--bg-hover)]'
                          "
                          @click="openMysqlTable(conn, db, v.name, true)"
                          @contextmenu="openTableContextMenu($event, conn, db, v.name, true)"
                        >
                          <div class="flex items-center gap-1.5 min-w-0">
                            <Eye class="w-3 h-3 shrink-0 text-amber-500" />
                            <span class="truncate-line" :title="v.comment ? `${v.name} (${v.comment})` : v.name">
                              {{ v.name }}
                            </span>
                          </div>
                          <button
                            type="button"
                            class="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-[var(--bg-surface)] text-[var(--text-secondary)] shrink-0 cursor-pointer"
                            title="查看视图定义 SQL"
                            @click.stop="openMysqlStructure(conn, db, v.name, true)"
                          >
                            <Wrench class="w-3 h-3" />
                          </button>
                        </div>
                        <div
                          v-if="filteredViews(conn.id, db).length > getCatRenderLimit(conn.id, db, 'views')"
                          class="flex items-center justify-between px-2 py-1 text-[11px] text-[var(--text-muted)]"
                        >
                          <button
                            type="button"
                            class="text-[var(--brand)] hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'views', false)"
                          >
                            显示更多（余 {{ filteredViews(conn.id, db).length - getCatRenderLimit(conn.id, db, 'views') }}）
                          </button>
                          <button
                            type="button"
                            class="hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'views', true)"
                          >
                            全部
                          </button>
                        </div>
                      </template>
                      <div v-else class="px-2 py-0.5 text-[11px] text-[var(--text-muted)]">
                        {{ viewTables(conn.id, db).length === 0 ? '暂无视图' : '无匹配视图' }}
                      </div>
                    </div>

                    <!-- 3. 存储过程与函数 -->
                    <button
                      type="button"
                      class="w-full flex items-center justify-between px-1.5 py-0.5 rounded hover:bg-[var(--bg-hover)] text-[11px] text-[var(--text-secondary)] cursor-pointer"
                      @click="toggleCategory(conn.id, db, 'routines')"
                    >
                      <span class="flex items-center gap-1">
                        <ChevronDown v-if="isCategoryExpanded(conn.id, db, 'routines')" class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <ChevronRight v-else class="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                        <Code2 class="w-3 h-3 text-indigo-400 shrink-0" />
                        <span class="font-medium">存储过程</span>
                      </span>
                      <span class="tabular-nums text-[10.5px] text-[var(--text-muted)]">
                        {{ connStore.runtime[conn.id]?.loadingRoutinesByDb[db] ? '…' : (connStore.runtime[conn.id]?.routinesByDb[db]?.length ?? 0) }}
                      </span>
                    </button>

                    <div v-if="isCategoryExpanded(conn.id, db, 'routines')" class="ml-2.5 pl-1.5 border-l border-[var(--border-subtle)] space-y-0.5">
                      <div
                        v-if="connStore.runtime[conn.id]?.loadingRoutinesByDb[db]"
                        class="flex items-center gap-1.5 px-2 py-0.5 text-[11px] text-[var(--text-muted)]"
                      >
                        <Loader2 class="w-3 h-3 animate-spin shrink-0" />
                        <span>正在加载存储过程...</span>
                      </div>
                      <div
                        v-else-if="connStore.runtime[conn.id]?.routineErrorByDb[db]"
                        class="px-2 py-0.5 text-[11px] text-[var(--danger)] flex items-start justify-between gap-2"
                      >
                        <span class="break-all">{{ connStore.runtime[conn.id]?.routineErrorByDb[db] }}</span>
                        <button
                          type="button"
                          class="shrink-0 underline cursor-pointer"
                          @click="connStore.loadMysqlRoutines(conn.id, db)"
                        >
                          重试
                        </button>
                      </div>
                      <template v-else-if="filteredRoutines(conn.id, db).length > 0">
                        <div
                          v-for="rt in visibleCatItems(conn.id, db, 'routines', filteredRoutines(conn.id, db))"
                          :key="`${rt.routineType}-${rt.name}`"
                          class="group flex items-center justify-between gap-1 px-1.5 py-0.5 rounded cursor-pointer text-[12px]"
                          :class="
                            isActiveRoutine(conn.id, db, rt)
                              ? 'bg-[var(--brand)]/15 text-[var(--brand)] font-medium'
                              : 'hover:bg-[var(--bg-hover)]'
                          "
                          @click="openMysqlRoutine(conn, db, rt)"
                          @contextmenu="openRoutineContextMenu($event, conn, db, rt)"
                        >
                          <div class="flex items-center gap-1.5 min-w-0">
                            <Code2
                              class="w-3 h-3 shrink-0"
                              :class="rt.routineType.toUpperCase() === 'FUNCTION' ? 'text-teal-500' : 'text-indigo-400'"
                            />
                            <span class="truncate-line" :title="rt.comment ? `${rt.name} (${rt.comment})` : rt.name">
                              {{ rt.name }}
                            </span>
                          </div>
                          <span
                            class="px-1 rounded text-[9.5px] font-semibold shrink-0"
                            :class="
                              rt.routineType.toUpperCase() === 'FUNCTION'
                                ? 'bg-teal-500/15 text-teal-400'
                                : 'bg-indigo-500/15 text-indigo-400'
                            "
                          >
                            {{ rt.routineType.toUpperCase() === 'FUNCTION' ? 'FUNC' : 'PROC' }}
                          </span>
                        </div>
                        <div
                          v-if="filteredRoutines(conn.id, db).length > getCatRenderLimit(conn.id, db, 'routines')"
                          class="flex items-center justify-between px-2 py-1 text-[11px] text-[var(--text-muted)]"
                        >
                          <button
                            type="button"
                            class="text-[var(--brand)] hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'routines', false)"
                          >
                            显示更多（余 {{ filteredRoutines(conn.id, db).length - getCatRenderLimit(conn.id, db, 'routines') }}）
                          </button>
                          <button
                            type="button"
                            class="hover:underline cursor-pointer"
                            @click="showMoreCatItems(conn.id, db, 'routines', true)"
                          >
                            全部
                          </button>
                        </div>
                      </template>
                      <div v-else class="px-2 py-0.5 text-[11px] text-[var(--text-muted)]">
                        {{ (connStore.runtime[conn.id]?.routinesByDb[db]?.length ?? 0) === 0 ? '暂无存储过程' : '无匹配存储过程' }}
                      </div>
                    </div>
                  </div>
                </div>
              </template>
            </template>
          </div>
        </div>

        <!-- 已连接对象树：Redis -->
        <div
          v-if="
            conn.dbType === 'redis' &&
            connStore.runtime[conn.id]?.status === 'connected' &&
            connStore.runtime[conn.id]?.expanded
          "
          class="border-t border-[var(--border-subtle)] px-2 py-1.5 space-y-1"
        >
          <div class="flex items-center justify-between px-1 text-[11px] text-[var(--text-muted)]">
            <span>逻辑库（db0–db15）</span>
            <button
              type="button"
              class="text-[var(--brand)] hover:underline cursor-pointer"
              @click="openRedisConsole(conn, conn.redisDb || 0)"
            >
              打开 CLI
            </button>
          </div>
          <div class="grid grid-cols-2 gap-1">
            <button
              v-for="item in connStore.runtime[conn.id]?.redisDbs ?? []"
              :key="item.db"
              type="button"
              class="flex items-center justify-between px-2 py-1 rounded border border-[var(--border-subtle)] hover:border-[var(--brand)] hover:bg-[var(--bg-hover)] text-[11.5px] cursor-pointer"
              @click="openRedisBrowser(conn, item.db)"
            >
              <span class="mono font-medium">db{{ item.db }}</span>
              <span
                class="tabular-nums text-[11px]"
                :class="item.keys > 0 ? 'text-[var(--brand)] font-semibold' : 'text-[var(--text-muted)]'"
              >
                {{ item.keys }}
              </span>
            </button>
          </div>
        </div>
          </div>
        </div>

        <div
          v-if="
            dragState?.active &&
            dropTarget?.kind === 'group-block' &&
            dropTarget.id === grp.name &&
            dropTarget.position === 'after'
          "
          class="h-[2px] rounded-full bg-[var(--brand)] mx-1"
        />
      </div>
    </div>

    <!-- 拖拽浮动预览胶囊 -->
    <Teleport to="body">
      <div
        v-if="dragState?.active"
        class="fixed z-50 pointer-events-none flex items-center gap-1.5 px-2.5 py-1 rounded-md border border-[var(--brand)] bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-lg text-[12px] font-medium"
        :style="{ left: `${dragState.currentX + 12}px`, top: `${dragState.currentY + 12}px` }"
      >
        <Folder v-if="dragState.kind === 'group'" class="w-3.5 h-3.5 text-[var(--brand)]" />
        <GripVertical v-else class="w-3.5 h-3.5 text-[var(--brand)]" />
        <span class="max-w-[180px] truncate-line">{{ dragState.label }}</span>
      </div>
    </Teleport>

    <!-- 右缘拖拽调宽手柄 -->
    <div
      class="absolute top-0 right-0 bottom-0 w-1 cursor-col-resize hover:bg-[var(--brand)]/50 transition-colors"
      title="拖拽调整侧边栏宽度"
      @pointerdown="startSidebarResize"
    />
  </aside>
</template>
