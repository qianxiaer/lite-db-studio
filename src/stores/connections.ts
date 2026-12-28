import { defineStore } from 'pinia'
import { markRaw, ref } from 'vue'
import { api, isTauriRuntime } from '../api/bridge'
import type {
  ConnectionDto,
  ConnectionInput,
  MysqlRoutineMeta,
  MysqlTableMeta,
  RedisDbInfo,
} from '../types/db'

export type ToastKind = 'info' | 'success' | 'warning' | 'error'

export interface ToastItem {
  id: number
  kind: ToastKind
  title: string
  detail?: string
}

export interface ConnRuntimeState {
  status: 'idle' | 'connecting' | 'connected' | 'error'
  version?: string | null
  latencyMs?: number
  error?: string
  expanded: boolean
  databases: string[]
  expandedDatabases: Record<string, boolean>
  tablesByDb: Record<string, MysqlTableMeta[]>
  loadingTablesByDb: Record<string, boolean>
  tableErrorByDb: Record<string, string | undefined>
  routinesByDb: Record<string, MysqlRoutineMeta[]>
  loadingRoutinesByDb: Record<string, boolean>
  routineErrorByDb: Record<string, string | undefined>
  columnsByDb: Record<string, Record<string, string[]>>
  redisDbs: RedisDbInfo[]
}

function loadIdList(storageKey: string): string[] {
  try {
    const raw = localStorage.getItem(storageKey)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string') : []
  } catch {
    return []
  }
}

export const useConnectionStore = defineStore('connections', () => {
  const connections = ref<ConnectionDto[]>([])
  const runtime = ref<Record<string, ConnRuntimeState>>({})
  const loadingList = ref(false)
  const toasts = ref<ToastItem[]>([])
  const favoriteIds = ref<string[]>(loadIdList('litedb-favorites'))
  const recentConnIds = ref<string[]>(loadIdList('litedb-recent-conns'))
  const MAX_CACHED_COLUMN_DBS = 3
  const columnsLru: Array<{ connId: string; database: string }> = []
  let nextToastId = 1

  function touchColumnsLru(connId: string, database: string) {
    const idx = columnsLru.findIndex((x) => x.connId === connId && x.database === database)
    if (idx >= 0) columnsLru.splice(idx, 1)
    columnsLru.push({ connId, database })
    while (columnsLru.length > MAX_CACHED_COLUMN_DBS) {
      const oldest = columnsLru.shift()
      if (!oldest) break
      const oldRt = runtime.value[oldest.connId]
      if (oldRt?.columnsByDb) {
        delete oldRt.columnsByDb[oldest.database]
      }
    }
  }

  function clearColumnsLruForConn(connId: string) {
    for (let i = columnsLru.length - 1; i >= 0; i--) {
      if (columnsLru[i].connId === connId) {
        columnsLru.splice(i, 1)
      }
    }
  }

  function isFavorite(id: string): boolean {
    return favoriteIds.value.includes(id)
  }

  function toggleFavorite(id: string) {
    if (isFavorite(id)) {
      favoriteIds.value = favoriteIds.value.filter((x) => x !== id)
    } else {
      favoriteIds.value = [id, ...favoriteIds.value]
    }
    localStorage.setItem('litedb-favorites', JSON.stringify(favoriteIds.value))
  }

  function markRecent(id: string) {
    recentConnIds.value = [id, ...recentConnIds.value.filter((x) => x !== id)].slice(0, 12)
    localStorage.setItem('litedb-recent-conns', JSON.stringify(recentConnIds.value))
  }

  function notify(kind: ToastKind, title: string, detail?: string) {
    const id = nextToastId++
    toasts.value.push({ id, kind, title, detail })
    setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, kind === 'error' ? 5500 : 3200)
  }

  function dismissToast(id: number) {
    toasts.value = toasts.value.filter((t) => t.id !== id)
  }

  function ensureRuntime(id: string): ConnRuntimeState {
    if (!runtime.value[id]) {
      runtime.value[id] = {
        status: 'idle',
        expanded: false,
        databases: [],
        expandedDatabases: {},
        tablesByDb: {},
        loadingTablesByDb: {},
        tableErrorByDb: {},
        routinesByDb: {},
        loadingRoutinesByDb: {},
        routineErrorByDb: {},
        columnsByDb: {},
        redisDbs: [],
      }
    }
    return runtime.value[id]
  }

  function getConn(id?: string | null): ConnectionDto | undefined {
    if (!id) return undefined
    return connections.value.find((c) => c.id === id)
  }

  async function loadConnections() {
    if (!isTauriRuntime()) {
      connections.value = []
      return
    }
    loadingList.value = true
    try {
      connections.value = await api.listConnections()
      for (const c of connections.value) {
        ensureRuntime(c.id)
      }
    } catch (e) {
      notify('error', '读取连接列表失败', String(e))
    } finally {
      loadingList.value = false
    }
  }

  async function saveConnection(input: ConnectionInput): Promise<ConnectionDto> {
    const saved = await api.saveConnection(input)
    const idx = connections.value.findIndex((c) => c.id === saved.id)
    if (idx >= 0) {
      connections.value[idx] = saved
    } else {
      connections.value.push(saved)
    }
    ensureRuntime(saved.id)
    notify('success', `已保存连接「${saved.name}」`)
    return saved
  }

  async function toggleReadOnly(id: string, readOnly: boolean) {
    const updated = await api.setConnectionReadOnly(id, readOnly)
    const idx = connections.value.findIndex((c) => c.id === id)
    if (idx >= 0) connections.value[idx] = updated
    notify(
      readOnly ? 'info' : 'warning',
      readOnly ? `「${updated.name}」已开启只读保护` : `「${updated.name}」已解锁写入权限`,
    )
    return updated
  }

  async function removeConnection(id: string) {
    const target = getConn(id)
    await api.deleteConnection(id)
    connections.value = connections.value.filter((c) => c.id !== id)
    delete runtime.value[id]
    clearColumnsLruForConn(id)
    if (favoriteIds.value.includes(id)) {
      favoriteIds.value = favoriteIds.value.filter((x) => x !== id)
      localStorage.setItem('litedb-favorites', JSON.stringify(favoriteIds.value))
    }
    if (recentConnIds.value.includes(id)) {
      recentConnIds.value = recentConnIds.value.filter((x) => x !== id)
      localStorage.setItem('litedb-recent-conns', JSON.stringify(recentConnIds.value))
    }
    if (target) notify('info', `已删除连接「${target.name}」`)
  }

  async function reorderConnections(nextList: ConnectionDto[]) {
    const prev = [...connections.value]
    connections.value = nextList
    if (!isTauriRuntime()) return
    try {
      const updated = await api.reorderConnections(
        nextList.map((c) => ({ id: c.id, group: c.group })),
      )
      connections.value = updated
    } catch (e) {
      connections.value = prev
      notify('error', '保存连接排序失败', String(e))
    }
  }

  async function connectOrRefresh(id: string, forceReconnect = false) {
    const conn = getConn(id)
    if (!conn) return
    const rt = ensureRuntime(id)
    rt.status = 'connecting'
    rt.error = undefined
    try {
      const res = await api.reconnectConnection(id)
      if (!res.ok) {
        rt.status = 'error'
        rt.error = res.message
        notify('error', `连接「${conn.name}」失败`, res.message)
        return
      }
      rt.status = 'connected'
      rt.version = res.serverVersion
      rt.latencyMs = res.latencyMs
      rt.expanded = true
      markRecent(id)

      if (conn.dbType === 'mysql') {
        rt.databases = await api.listMysqlDatabases(id)
        if (conn.database && rt.databases.includes(conn.database)) {
          await loadMysqlTables(id, conn.database)
          void loadMysqlRoutines(id, conn.database)
        }
      } else {
        rt.redisDbs = await api.listRedisDbs(id)
      }
      if (forceReconnect) {
        notify('success', `「${conn.name}」重连成功`, `${res.latencyMs} ms`)
      }
    } catch (e) {
      rt.status = 'error'
      rt.error = String(e)
      notify('error', `连接「${conn.name}」异常`, String(e))
    }
  }

  async function disconnect(id: string) {
    const conn = getConn(id)
    await api.disconnectConnection(id)
    const rt = ensureRuntime(id)
    rt.status = 'idle'
    rt.expanded = false
    rt.databases = []
    rt.tablesByDb = {}
    rt.loadingTablesByDb = {}
    rt.tableErrorByDb = {}
    rt.routinesByDb = {}
    rt.loadingRoutinesByDb = {}
    rt.routineErrorByDb = {}
    rt.columnsByDb = {}
    clearColumnsLruForConn(id)
    rt.expandedDatabases = {}
    rt.redisDbs = []
    if (conn) notify('info', `已断开「${conn.name}」`)
  }

  async function loadMysqlTables(connId: string, database: string) {
    const rt = ensureRuntime(connId)
    rt.expandedDatabases[database] = true
    rt.loadingTablesByDb[database] = true
    rt.tableErrorByDb[database] = undefined
    try {
      rt.tablesByDb[database] = markRaw(await api.listMysqlTables(connId, database))
      delete rt.columnsByDb[database]
    } catch (e) {
      const msg = String(e)
      rt.tableErrorByDb[database] = msg
      notify('error', `读取库 ${database} 表失败`, msg)
    } finally {
      rt.loadingTablesByDb[database] = false
    }
  }

  async function loadMysqlRoutines(connId: string, database: string) {
    const rt = ensureRuntime(connId)
    rt.loadingRoutinesByDb[database] = true
    rt.routineErrorByDb[database] = undefined
    try {
      rt.routinesByDb[database] = markRaw(await api.listMysqlRoutines(connId, database))
    } catch (e) {
      rt.routineErrorByDb[database] = String(e)
    } finally {
      rt.loadingRoutinesByDb[database] = false
    }
  }

  async function ensureDatabaseColumns(connId: string, database: string): Promise<Record<string, string[]>> {
    const rt = ensureRuntime(connId)
    if (rt.columnsByDb[database]) {
      touchColumnsLru(connId, database)
      return rt.columnsByDb[database]
    }
    try {
      const cols = markRaw(await api.listDatabaseColumns(connId, database))
      rt.columnsByDb[database] = cols
      touchColumnsLru(connId, database)
      return cols
    } catch {
      return {}
    }
  }

  async function toggleDatabase(connId: string, database: string) {
    const rt = ensureRuntime(connId)
    if (rt.expandedDatabases[database]) {
      rt.expandedDatabases[database] = false
      return
    }
    rt.expandedDatabases[database] = true
    if (!rt.routinesByDb[database] || rt.routineErrorByDb[database]) {
      void loadMysqlRoutines(connId, database)
    }
    if (!rt.tablesByDb[database] || rt.tableErrorByDb[database]) {
      await loadMysqlTables(connId, database)
    }
  }

  return {
    connections,
    runtime,
    loadingList,
    toasts,
    favoriteIds,
    recentConnIds,
    isFavorite,
    toggleFavorite,
    markRecent,
    notify,
    dismissToast,
    ensureRuntime,
    getConn,
    loadConnections,
    saveConnection,
    toggleReadOnly,
    removeConnection,
    reorderConnections,
    connectOrRefresh,
    disconnect,
    loadMysqlTables,
    loadMysqlRoutines,
    ensureDatabaseColumns,
    toggleDatabase,
  }
})
