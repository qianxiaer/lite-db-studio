import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import { useConnectionStore } from './connections'

export type TabKind =
  | 'mysql-database'
  | 'mysql-table'
  | 'mysql-query'
  | 'mysql-structure'
  | 'mysql-routine'
  | 'mysql-locks'
  | 'redis-browser'
  | 'redis-console'

export interface WorkspaceTab {
  id: string
  kind: TabKind
  title: string
  connId: string
  database?: string
  table?: string
  isView?: boolean
  routineName?: string
  routineType?: 'PROCEDURE' | 'FUNCTION'
  redisDb?: number
  initialSql?: string
  initialCommand?: string
}

export interface TabGroup {
  key: string
  connId: string
  dbType: 'mysql' | 'redis'
  database?: string
  label: string
  connName: string
  tabs: WorkspaceTab[]
}

/** 计算标签所属的数据库/实例分组键 */
export function getTabGroupKey(tab: WorkspaceTab): string {
  if (tab.kind === 'redis-browser' || tab.kind === 'redis-console') {
    return `redis::${tab.connId}`
  }
  const db = tab.database?.trim()
  return db ? `mysql::${tab.connId}::${db}` : `mysql::${tab.connId}::__instance__`
}

export interface ConfirmRequest {
  title: string
  description: string
  detailCode?: string
  confirmLabel?: string
  dangerEnv?: boolean
  connName?: string
  onConfirm: () => Promise<void> | void
}

export interface ContextMenuItem {
  label?: string
  shortcut?: string
  danger?: boolean
  disabled?: boolean
  divider?: boolean
  action?: () => void | Promise<void>
}

export interface ContextMenuState {
  x: number
  y: number
  items: ContextMenuItem[]
}

export const useWorkspaceStore = defineStore('workspace', () => {
  const tabs = ref<WorkspaceTab[]>([])
  const activeTabId = ref<string | null>(null)
  const tabAccessOrder = ref<string[]>([])
  const lastActiveTabByGroup = ref<Record<string, string>>({})
  const dirtyTabIds = ref<Record<string, boolean>>({})
  const MAX_MOUNTED_BROWSE_TABS = 4
  const theme = ref<'light' | 'dark'>('dark')
  const historyOpen = ref(false)
  const confirmReq = ref<ConfirmRequest | null>(null)
  const contextMenu = ref<ContextMenuState | null>(null)

  const connStore = useConnectionStore()

  const activeTab = computed(() => tabs.value.find((t) => t.id === activeTabId.value) ?? null)
  const activeConnection = computed(() => connStore.getConn(activeTab.value?.connId))

  const tabGroups = computed<TabGroup[]>(() => {
    const groupMap = new Map<string, TabGroup>()
    for (const tab of tabs.value) {
      const key = getTabGroupKey(tab)
      let group = groupMap.get(key)
      if (!group) {
        const conn = connStore.getConn(tab.connId)
        const isRedis = tab.kind === 'redis-browser' || tab.kind === 'redis-console'
        const connName = conn?.name ?? (isRedis ? 'Redis' : 'MySQL')
        const db = tab.database?.trim()
        const label = isRedis ? connName : db || `${connName} · 实例`
        group = {
          key,
          connId: tab.connId,
          dbType: isRedis ? 'redis' : 'mysql',
          database: isRedis ? undefined : db || undefined,
          label,
          connName,
          tabs: [],
        }
        groupMap.set(key, group)
      }
      group.tabs.push(tab)
    }
    return Array.from(groupMap.values())
  })

  const activeGroupKey = computed<string | null>(() =>
    activeTab.value ? getTabGroupKey(activeTab.value) : null,
  )

  const activeGroup = computed<TabGroup | null>(() =>
    activeGroupKey.value
      ? tabGroups.value.find((g) => g.key === activeGroupKey.value) ?? null
      : null,
  )

  const activeGroupTabs = computed<WorkspaceTab[]>(() => activeGroup.value?.tabs ?? [])

  function touchTab(id: string) {
    const next = tabAccessOrder.value.filter((x) => x !== id)
    next.push(id)
    tabAccessOrder.value = next
  }

  function pickPreferredTabInGroup(groupTabs: WorkspaceTab[], groupKey: string): WorkspaceTab | null {
    if (groupTabs.length === 0) return null
    const lastId = lastActiveTabByGroup.value[groupKey]
    if (lastId) {
      const matched = groupTabs.find((t) => t.id === lastId)
      if (matched) return matched
    }
    for (let i = tabAccessOrder.value.length - 1; i >= 0; i--) {
      const id = tabAccessOrder.value[i]
      const matched = groupTabs.find((t) => t.id === id)
      if (matched) return matched
    }
    return groupTabs[0]
  }

  function pruneTabTracking() {
    const tabMap = new Map<string, WorkspaceTab>()
    for (const t of tabs.value) {
      tabMap.set(t.id, t)
    }
    tabAccessOrder.value = tabAccessOrder.value.filter((id) => tabMap.has(id))
    for (const key of Object.keys(dirtyTabIds.value)) {
      if (!tabMap.has(key)) delete dirtyTabIds.value[key]
    }
    for (const [groupKey, tabId] of Object.entries(lastActiveTabByGroup.value)) {
      const target = tabMap.get(tabId)
      if (!target || getTabGroupKey(target) !== groupKey) {
        delete lastActiveTabByGroup.value[groupKey]
      }
    }
  }

  function setTabDirty(id: string, dirty: boolean) {
    if (dirty) {
      dirtyTabIds.value[id] = true
    } else if (id in dirtyTabIds.value) {
      delete dirtyTabIds.value[id]
    }
  }

  watch(activeTabId, (id) => {
    if (!id) return
    touchTab(id)
    const tab = tabs.value.find((t) => t.id === id)
    if (tab) {
      lastActiveTabByGroup.value[getTabGroupKey(tab)] = id
    }
  })

  // 休眠策略：保留当前激活 Tab、所有编辑型控制台以及最近访问的 4 个浏览型 Tab，其余自动释放 DOM 内存
  const mountedTabIdSet = computed<Set<string>>(() => {
    const keep = new Set<string>()
    if (activeTabId.value) keep.add(activeTabId.value)

    const tabMap = new Map<string, WorkspaceTab>()
    for (const t of tabs.value) {
      tabMap.set(t.id, t)
      if (t.kind === 'mysql-query' || t.kind === 'redis-console' || dirtyTabIds.value[t.id]) {
        keep.add(t.id)
      }
    }

    let browseCount = 0
    for (let i = tabAccessOrder.value.length - 1; i >= 0; i--) {
      const id = tabAccessOrder.value[i]
      const t = tabMap.get(id)
      if (!t || keep.has(id)) continue
      if (browseCount < MAX_MOUNTED_BROWSE_TABS) {
        keep.add(id)
        browseCount++
      }
    }
    return keep
  })

  function isTabMounted(tab: WorkspaceTab): boolean {
    return mountedTabIdSet.value.has(tab.id)
  }

  function applyTheme(next: 'light' | 'dark') {
    theme.value = next
    document.documentElement.setAttribute('data-theme', next)
    localStorage.setItem('litedb-theme', next)
  }

  function initTheme() {
    const saved = localStorage.getItem('litedb-theme')
    if (saved === 'light' || saved === 'dark') {
      applyTheme(saved)
    } else {
      const prefersDark = window.matchMedia?.('(prefers-color-scheme: dark)').matches ?? true
      applyTheme(prefersDark ? 'dark' : 'light')
    }
  }

  function openOrFocusTab(tab: Omit<WorkspaceTab, 'id'> & { id?: string }) {
    if (tab.kind === 'mysql-database') {
      const existingDbTab = tabs.value.find(
        (t) =>
          t.kind === 'mysql-database' &&
          t.connId === tab.connId &&
          t.database === tab.database,
      )
      if (existingDbTab) {
        existingDbTab.title = tab.title
        touchTab(existingDbTab.id)
        lastActiveTabByGroup.value[getTabGroupKey(existingDbTab)] = existingDbTab.id
        activeTabId.value = existingDbTab.id
        return
      }
    } else if (tab.kind !== 'mysql-query' && tab.kind !== 'redis-console') {
      const existing = tabs.value.find(
        (t) =>
          t.kind === tab.kind &&
          t.connId === tab.connId &&
          t.database === tab.database &&
          t.table === tab.table &&
          t.routineName === tab.routineName &&
          t.routineType === tab.routineType &&
          t.redisDb === tab.redisDb,
      )
      if (existing) {
        if (tab.isView !== undefined) {
          existing.isView = tab.isView
        }
        touchTab(existing.id)
        lastActiveTabByGroup.value[getTabGroupKey(existing)] = existing.id
        activeTabId.value = existing.id
        return
      }
    }

    const id = tab.id ?? `${tab.kind}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`
    const nextTab: WorkspaceTab = { ...tab, id }
    tabs.value.push(nextTab)
    touchTab(id)
    lastActiveTabByGroup.value[getTabGroupKey(nextTab)] = id
    activeTabId.value = id
  }

  function updateTabDatabase(tabId: string, database: string, title?: string) {
    const target = tabs.value.find((t) => t.id === tabId)
    if (!target) return
    const oldGroupKey = getTabGroupKey(target)
    target.database = database || undefined
    if (title !== undefined) {
      target.title = title
    }
    const newGroupKey = getTabGroupKey(target)
    if (oldGroupKey !== newGroupKey && lastActiveTabByGroup.value[oldGroupKey] === tabId) {
      delete lastActiveTabByGroup.value[oldGroupKey]
    }
    if (activeTabId.value === tabId) {
      lastActiveTabByGroup.value[newGroupKey] = tabId
    }
  }

  function pickFallbackAfterGroupRemoved(groupsBefore: TabGroup[], removedIndex: number) {
    const candidateGroups = [
      groupsBefore[removedIndex + 1],
      groupsBefore[removedIndex - 1],
      ...groupsBefore.filter((_, i) => i !== removedIndex && i !== removedIndex + 1 && i !== removedIndex - 1),
    ]
    for (const g of candidateGroups) {
      if (!g) continue
      const remaining = tabs.value.filter((t) => getTabGroupKey(t) === g.key)
      if (remaining.length > 0) {
        const picked = pickPreferredTabInGroup(remaining, g.key)
        if (picked) return picked.id
      }
    }
    return tabs.value[0]?.id ?? null
  }

  function closeTab(id: string) {
    const idx = tabs.value.findIndex((t) => t.id === id)
    if (idx < 0) return
    const target = tabs.value[idx]
    const groupKey = getTabGroupKey(target)
    const groupsBefore = tabGroups.value
    const groupIdx = groupsBefore.findIndex((g) => g.key === groupKey)
    const groupTabsBefore = groupIdx >= 0 ? groupsBefore[groupIdx].tabs : []
    const inGroupIdx = groupTabsBefore.findIndex((t) => t.id === id)

    tabs.value.splice(idx, 1)
    pruneTabTracking()

    if (activeTabId.value === id) {
      const sameGroupRemaining = tabs.value.filter((t) => getTabGroupKey(t) === groupKey)
      if (sameGroupRemaining.length > 0) {
        const nextInGroup =
          sameGroupRemaining[inGroupIdx] ?? sameGroupRemaining[inGroupIdx - 1] ?? sameGroupRemaining[0]
        activeTabId.value = nextInGroup.id
      } else {
        activeTabId.value = pickFallbackAfterGroupRemoved(groupsBefore, groupIdx)
      }
    }
  }

  function activateGroup(groupKey: string) {
    const groupTabs = tabs.value.filter((t) => getTabGroupKey(t) === groupKey)
    const picked = pickPreferredTabInGroup(groupTabs, groupKey)
    if (!picked) return
    touchTab(picked.id)
    lastActiveTabByGroup.value[groupKey] = picked.id
    activeTabId.value = picked.id
  }

  function closeGroupTabs(groupKey: string) {
    const groupsBefore = tabGroups.value
    const groupIdx = groupsBefore.findIndex((g) => g.key === groupKey)
    if (groupIdx < 0) return
    const activeWasInGroup =
      activeTab.value !== null && getTabGroupKey(activeTab.value) === groupKey

    tabs.value = tabs.value.filter((t) => getTabGroupKey(t) !== groupKey)
    pruneTabTracking()

    if (activeWasInGroup) {
      activeTabId.value = pickFallbackAfterGroupRemoved(groupsBefore, groupIdx)
    }
  }

  function closeOtherGroups(groupKey: string) {
    const keep = tabs.value.filter((t) => getTabGroupKey(t) === groupKey)
    if (keep.length === 0) return
    tabs.value = keep
    pruneTabTracking()
    if (!activeTabId.value || !tabs.value.some((t) => t.id === activeTabId.value)) {
      activeTabId.value = pickPreferredTabInGroup(keep, groupKey)?.id ?? null
    }
  }

  function closeGroupsToRight(groupKey: string) {
    const groups = tabGroups.value
    const idx = groups.findIndex((g) => g.key === groupKey)
    if (idx < 0) return
    const allowedKeys = new Set(groups.slice(0, idx + 1).map((g) => g.key))
    tabs.value = tabs.value.filter((t) => allowedKeys.has(getTabGroupKey(t)))
    pruneTabTracking()
    if (activeTabId.value && !tabs.value.some((t) => t.id === activeTabId.value)) {
      const targetGroupTabs = tabs.value.filter((t) => getTabGroupKey(t) === groupKey)
      activeTabId.value =
        pickPreferredTabInGroup(targetGroupTabs, groupKey)?.id ?? tabs.value[tabs.value.length - 1]?.id ?? null
    }
  }

  function closeOtherTabsInGroup(id: string) {
    const target = tabs.value.find((t) => t.id === id)
    if (!target) return
    const groupKey = getTabGroupKey(target)
    tabs.value = tabs.value.filter((t) => getTabGroupKey(t) !== groupKey || t.id === id)
    pruneTabTracking()
    activeTabId.value = id
  }

  function closeTabsToRightInGroup(id: string) {
    const target = tabs.value.find((t) => t.id === id)
    if (!target) return
    const groupKey = getTabGroupKey(target)
    let seenTarget = false
    tabs.value = tabs.value.filter((t) => {
      if (getTabGroupKey(t) !== groupKey) return true
      if (t.id === id) {
        seenTarget = true
        return true
      }
      return !seenTarget
    })
    pruneTabTracking()
    if (activeTabId.value && !tabs.value.some((t) => t.id === activeTabId.value)) {
      activeTabId.value = id
    }
  }

  function reorderTabGroups(
    sourceGroupKey: string,
    targetGroupKey: string,
    position: 'before' | 'after',
  ) {
    if (sourceGroupKey === targetGroupKey) return
    const groups = [...tabGroups.value]
    const srcIdx = groups.findIndex((g) => g.key === sourceGroupKey)
    if (srcIdx < 0) return
    const [moved] = groups.splice(srcIdx, 1)
    const targetIdx = groups.findIndex((g) => g.key === targetGroupKey)
    if (targetIdx < 0) return
    const insertIdx = position === 'before' ? targetIdx : targetIdx + 1
    if (insertIdx === srcIdx) return
    groups.splice(insertIdx, 0, moved)
    tabs.value = groups.flatMap((g) => g.tabs)
  }

  function reorderTabsInGroup(
    sourceTabId: string,
    targetTabId: string,
    position: 'before' | 'after',
  ) {
    if (sourceTabId === targetTabId) return
    const srcTab = tabs.value.find((t) => t.id === sourceTabId)
    const dstTab = tabs.value.find((t) => t.id === targetTabId)
    if (!srcTab || !dstTab) return
    const groupKey = getTabGroupKey(srcTab)
    if (getTabGroupKey(dstTab) !== groupKey) return

    const indices: number[] = []
    const groupTabs: WorkspaceTab[] = []
    for (let i = 0; i < tabs.value.length; i++) {
      const t = tabs.value[i]
      if (getTabGroupKey(t) === groupKey) {
        indices.push(i)
        groupTabs.push(t)
      }
    }
    const srcPos = groupTabs.findIndex((t) => t.id === sourceTabId)
    if (srcPos < 0) return
    const reordered = [...groupTabs]
    const [moved] = reordered.splice(srcPos, 1)
    const dstPos = reordered.findIndex((t) => t.id === targetTabId)
    if (dstPos < 0) return
    const insertPos = position === 'before' ? dstPos : dstPos + 1
    if (insertPos === srcPos) return
    reordered.splice(insertPos, 0, moved)

    const nextTabs = [...tabs.value]
    for (let i = 0; i < indices.length; i++) {
      nextTabs[indices[i]] = reordered[i]
    }
    tabs.value = nextTabs
  }

  function closeTabsByConn(connId: string) {
    tabs.value = tabs.value.filter((t) => t.connId !== connId)
    pruneTabTracking()
    if (activeTabId.value && !tabs.value.some((t) => t.id === activeTabId.value)) {
      activeTabId.value = tabs.value[0]?.id ?? null
    }
  }

  function closeOtherTabs(id: string) {
    const keep = tabs.value.find((t) => t.id === id)
    if (!keep) return
    tabs.value = [keep]
    pruneTabTracking()
    activeTabId.value = keep.id
  }

  function closeTabsToRight(id: string) {
    const idx = tabs.value.findIndex((t) => t.id === id)
    if (idx < 0) return
    tabs.value = tabs.value.slice(0, idx + 1)
    pruneTabTracking()
    if (activeTabId.value && !tabs.value.some((t) => t.id === activeTabId.value)) {
      activeTabId.value = id
    }
  }

  function closeAllTabs() {
    tabs.value = []
    tabAccessOrder.value = []
    lastActiveTabByGroup.value = {}
    dirtyTabIds.value = {}
    activeTabId.value = null
  }

  function openContextMenu(e: MouseEvent, items: ContextMenuItem[]) {
    e.preventDefault()
    e.stopPropagation()
    if (items.length === 0) return
    contextMenu.value = { x: e.clientX, y: e.clientY, items }
  }

  function closeContextMenu() {
    contextMenu.value = null
  }

  function requestConfirm(req: ConfirmRequest) {
    confirmReq.value = req
  }

  function clearConfirm() {
    confirmReq.value = null
  }

  return {
    tabs,
    activeTabId,
    activeTab,
    activeConnection,
    tabGroups,
    activeGroupKey,
    activeGroup,
    activeGroupTabs,
    theme,
    historyOpen,
    confirmReq,
    contextMenu,
    applyTheme,
    initTheme,
    openOrFocusTab,
    isTabMounted,
    setTabDirty,
    updateTabDatabase,
    activateGroup,
    closeTab,
    closeGroupTabs,
    closeOtherGroups,
    closeGroupsToRight,
    closeOtherTabsInGroup,
    closeTabsToRightInGroup,
    reorderTabGroups,
    reorderTabsInGroup,
    closeTabsByConn,
    closeOtherTabs,
    closeTabsToRight,
    closeAllTabs,
    openContextMenu,
    closeContextMenu,
    requestConfirm,
    clearConfirm,
  }
})
