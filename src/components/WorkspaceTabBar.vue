<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from 'vue'
import {
  X,
  Database,
  Layers,
  Table2,
  Terminal,
  Wrench,
  Home,
  Eye,
  Code2,
  ShieldAlert,
} from '@lucide/vue'
import TabScrollTrack from './TabScrollTrack.vue'
import { useConnectionStore } from '../stores/connections'
import { useWorkspaceStore, type TabGroup, type WorkspaceTab } from '../stores/workspace'
import type { EnvType } from '../types/db'

const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()

const groupTrackRef = ref<InstanceType<typeof TabScrollTrack> | null>(null)
const tabTrackRef = ref<InstanceType<typeof TabScrollTrack> | null>(null)

type DragKind = 'group' | 'tab'

interface DragState {
  kind: DragKind
  key: string
  label: string
  startX: number
  startY: number
  currentX: number
  currentY: number
  active: boolean
}

interface DropTarget {
  kind: DragKind
  key: string
  position: 'before' | 'after'
}

const dragState = ref<DragState | null>(null)
const dropTarget = ref<DropTarget | null>(null)
let suppressClickUntil = 0
let autoScrollRaf: number | null = null

function stopAutoScroll() {
  if (autoScrollRaf !== null) {
    cancelAnimationFrame(autoScrollRaf)
    autoScrollRaf = null
  }
}

function getTrackRef(kind: DragKind) {
  return kind === 'group' ? groupTrackRef.value : tabTrackRef.value
}

function getScroller(kind: DragKind): HTMLElement | null {
  return getTrackRef(kind)?.getScrollerEl() ?? null
}

function getOrderedKeys(kind: DragKind): string[] {
  return kind === 'group'
    ? wsStore.tabGroups.map((g) => g.key)
    : wsStore.activeGroupTabs.map((t) => t.id)
}

function computeDropTarget(
  kind: DragKind,
  sourceKey: string,
  clientX: number,
  clientY: number,
): DropTarget | null {
  const scroller = getScroller(kind)
  if (!scroller) return null
  const scrollerRect = scroller.getBoundingClientRect()
  if (clientY < scrollerRect.top - 48 || clientY > scrollerRect.bottom + 48) {
    return null
  }

  const items = Array.from(scroller.querySelectorAll<HTMLElement>('[data-tab-key]'))
  if (items.length === 0) return null

  let rawTarget: DropTarget | null = null
  const firstRect = items[0].getBoundingClientRect()
  const lastRect = items[items.length - 1].getBoundingClientRect()

  if (clientX <= firstRect.left) {
    const k = items[0].dataset.tabKey
    if (k) rawTarget = { kind, key: k, position: 'before' }
  } else if (clientX >= lastRect.right) {
    const k = items[items.length - 1].dataset.tabKey
    if (k) rawTarget = { kind, key: k, position: 'after' }
  } else {
    for (let i = 0; i < items.length; i++) {
      const el = items[i]
      const r = el.getBoundingClientRect()
      const nextEl = items[i + 1]
      const nextLeft = nextEl ? nextEl.getBoundingClientRect().left : r.right
      if (clientX <= (r.right + nextLeft) / 2 || i === items.length - 1) {
        const k = el.dataset.tabKey
        if (k) {
          rawTarget = {
            kind,
            key: k,
            position: clientX < r.left + r.width / 2 ? 'before' : 'after',
          }
        }
        break
      }
    }
  }

  if (!rawTarget) return null
  if (rawTarget.key === sourceKey) return null

  const keys = getOrderedKeys(kind)
  const srcIdx = keys.indexOf(sourceKey)
  const dstIdx = keys.indexOf(rawTarget.key)
  if (srcIdx < 0 || dstIdx < 0) return null
  if (rawTarget.position === 'before' && dstIdx === srcIdx + 1) return null
  if (rawTarget.position === 'after' && dstIdx === srcIdx - 1) return null

  return rawTarget
}

function getEdgeScrollDelta(kind: DragKind, clientX: number, clientY: number): number {
  const scroller = getScroller(kind)
  if (!scroller) return 0
  const rect = scroller.getBoundingClientRect()
  if (clientY < rect.top - 48 || clientY > rect.bottom + 48) return 0

  const maxScroll = Math.max(0, scroller.scrollWidth - scroller.clientWidth)
  if (maxScroll <= 1) return 0

  const hotZone = 44
  const distLeft = clientX - rect.left
  if (distLeft < hotZone && scroller.scrollLeft > 0) {
    const ratio = Math.max(0, Math.min(1, (hotZone - distLeft) / hotZone))
    return -Math.round(4 + ratio * 10)
  }

  const distRight = rect.right - clientX
  if (distRight < hotZone && scroller.scrollLeft < maxScroll) {
    const ratio = Math.max(0, Math.min(1, (hotZone - distRight) / hotZone))
    return Math.round(4 + ratio * 10)
  }

  return 0
}

function tickAutoScroll() {
  const drag = dragState.value
  if (!drag?.active) {
    autoScrollRaf = null
    return
  }
  const delta = getEdgeScrollDelta(drag.kind, drag.currentX, drag.currentY)
  if (delta === 0) {
    autoScrollRaf = null
    return
  }
  const scroller = getScroller(drag.kind)
  if (!scroller) {
    autoScrollRaf = null
    return
  }
  scroller.scrollLeft += delta
  getTrackRef(drag.kind)?.updateOverflow()
  dropTarget.value = computeDropTarget(drag.kind, drag.key, drag.currentX, drag.currentY)
  autoScrollRaf = requestAnimationFrame(tickAutoScroll)
}

function cleanupDragListeners() {
  window.removeEventListener('pointermove', onDragPointerMove)
  window.removeEventListener('pointerup', onDragPointerUp)
  window.removeEventListener('pointercancel', onDragCancel)
  window.removeEventListener('keydown', onDragKeyDown)
}

function resetDragState() {
  stopAutoScroll()
  cleanupDragListeners()
  dragState.value = null
  dropTarget.value = null
}

function startItemDrag(e: PointerEvent, kind: DragKind, key: string, label: string) {
  if (e.button !== 0) return
  if (kind === 'group' && wsStore.tabGroups.length <= 1) return
  if (kind === 'tab' && wsStore.activeGroupTabs.length <= 1) return
  const targetEl = e.target as HTMLElement | null
  if (targetEl?.closest('button, input, a, select, textarea')) return

  resetDragState()
  dragState.value = {
    kind,
    key,
    label,
    startX: e.clientX,
    startY: e.clientY,
    currentX: e.clientX,
    currentY: e.clientY,
    active: false,
  }
  window.addEventListener('pointermove', onDragPointerMove)
  window.addEventListener('pointerup', onDragPointerUp)
  window.addEventListener('pointercancel', onDragCancel)
  window.addEventListener('keydown', onDragKeyDown)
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
    window.getSelection()?.removeAllRanges()
  }

  dropTarget.value = computeDropTarget(drag.kind, drag.key, e.clientX, e.clientY)

  const delta = getEdgeScrollDelta(drag.kind, e.clientX, e.clientY)
  if (delta !== 0 && autoScrollRaf === null) {
    autoScrollRaf = requestAnimationFrame(tickAutoScroll)
  } else if (delta === 0) {
    stopAutoScroll()
  }
}

async function onDragPointerUp() {
  const drag = dragState.value
  const target = dropTarget.value
  const wasActive = Boolean(drag?.active)
  resetDragState()

  if (!wasActive || !drag) return
  suppressClickUntil = Date.now() + 180

  if (target && target.kind === drag.kind) {
    if (drag.kind === 'group') {
      wsStore.reorderTabGroups(drag.key, target.key, target.position)
    } else {
      wsStore.reorderTabsInGroup(drag.key, target.key, target.position)
    }
    await nextTick()
    getTrackRef(drag.kind)?.ensureVisible(drag.key, { behavior: 'smooth', edgePeek: false })
  }
}

function onDragCancel() {
  if (dragState.value?.active) {
    suppressClickUntil = Date.now() + 180
  }
  resetDragState()
}

function onDragKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    onDragCancel()
  }
}

onBeforeUnmount(() => {
  resetDragState()
})

const distinctConnCount = computed(() => {
  return new Set(wsStore.tabGroups.map((g) => g.connId)).size
})

function connEnv(connId: string): EnvType {
  return connStore.getConn(connId)?.env ?? 'local'
}

function envColorVar(env: EnvType): string {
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

function groupTooltip(group: TabGroup): string {
  const conn = connStore.getConn(group.connId)
  const endpoint = conn ? ` (${conn.host}:${conn.port})` : ''
  const target = group.database ? ` / ${group.database}` : ''
  return `${group.connName}${target}${endpoint}`
}

function tabIcon(tab: WorkspaceTab) {
  switch (tab.kind) {
    case 'mysql-database':
      return Database
    case 'mysql-table':
      return tab.isView ? Eye : Table2
    case 'mysql-query':
    case 'redis-console':
      return Terminal
    case 'mysql-structure':
      return Wrench
    case 'mysql-routine':
      return Code2
    case 'mysql-locks':
      return ShieldAlert
    case 'redis-browser':
      return Layers
  }
}

function tabIconClass(tab: WorkspaceTab): string {
  if (tab.kind === 'mysql-table' && tab.isView) return 'text-amber-500'
  if (tab.kind === 'mysql-routine') {
    return tab.routineType === 'FUNCTION' ? 'text-teal-500' : 'text-indigo-400'
  }
  if (tab.kind === 'mysql-locks') return 'text-rose-400'
  return 'text-[var(--text-muted)]'
}

function innerTabTitle(tab: WorkspaceTab): string {
  if (tab.kind === 'mysql-database') return '库概览'
  if (tab.kind === 'redis-browser') return `db${tab.redisDb ?? 0}`
  if (tab.kind === 'redis-console') return `CLI · db${tab.redisDb ?? 0}`
  return tab.title
}

async function handleClickGroup(groupKey: string) {
  if (Date.now() < suppressClickUntil) return
  wsStore.activateGroup(groupKey)
  await nextTick()
  groupTrackRef.value?.ensureVisible(groupKey, { behavior: 'smooth', edgePeek: true })
}

async function handleClickTab(tabId: string) {
  if (Date.now() < suppressClickUntil) return
  wsStore.activeTabId = tabId
  await nextTick()
  tabTrackRef.value?.ensureVisible(tabId, { behavior: 'smooth', edgePeek: true })
}

function openGroupContextMenu(e: MouseEvent, group: TabGroup) {
  const idx = wsStore.tabGroups.findIndex((g) => g.key === group.key)
  const hasOthers = wsStore.tabGroups.length > 1
  const hasRight = idx >= 0 && idx < wsStore.tabGroups.length - 1
  wsStore.openContextMenu(e, [
    {
      label: '关闭当前库全部标签',
      shortcut: '中键',
      action: () => wsStore.closeGroupTabs(group.key),
    },
    {
      label: '关闭其他库标签',
      disabled: !hasOthers,
      action: () => wsStore.closeOtherGroups(group.key),
    },
    {
      label: '关闭右侧库标签',
      disabled: !hasRight,
      action: () => wsStore.closeGroupsToRight(group.key),
    },
    { divider: true },
    {
      label: '关闭全部标签',
      danger: true,
      action: () => wsStore.closeAllTabs(),
    },
  ])
}

function openInnerTabContextMenu(e: MouseEvent, tab: WorkspaceTab) {
  const groupTabs = wsStore.activeGroupTabs
  const idx = groupTabs.findIndex((t) => t.id === tab.id)
  const hasOthers = groupTabs.length > 1
  const hasRight = idx >= 0 && idx < groupTabs.length - 1
  const groupKey = wsStore.activeGroupKey
  wsStore.openContextMenu(e, [
    {
      label: '关闭当前标签',
      shortcut: '中键',
      action: () => wsStore.closeTab(tab.id),
    },
    {
      label: '关闭本库其他标签',
      disabled: !hasOthers,
      action: () => wsStore.closeOtherTabsInGroup(tab.id),
    },
    {
      label: '关闭本库右侧标签',
      disabled: !hasRight,
      action: () => wsStore.closeTabsToRightInGroup(tab.id),
    },
    { divider: true },
    {
      label: '关闭本库全部标签',
      danger: true,
      disabled: !groupKey,
      action: () => {
        if (groupKey) wsStore.closeGroupTabs(groupKey)
      },
    },
  ])
}
</script>

<template>
  <div v-if="wsStore.tabs.length > 0" class="shrink-0 select-none">
    <!-- 第一行：数据库分组层（左侧固定「工作台」入口） -->
    <div
      class="flex items-stretch h-[33px] border-b border-[var(--border-subtle)] bg-[var(--bg-elevated)]"
    >
      <div class="flex items-end pl-2 pr-1.5 pt-1 border-r border-[var(--border-subtle)] shrink-0">
        <button
          type="button"
          class="relative flex items-center gap-1.5 px-2.5 py-1 rounded-t-lg border border-b-0 text-[12px] cursor-pointer shrink-0 transition-colors"
          :class="
            wsStore.activeTabId === null
              ? 'bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-primary)] font-medium'
              : 'bg-transparent border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]'
          "
          title="回到工作台总览（不关闭已打开的标签页）"
          @click="wsStore.activeTabId = null"
        >
          <span
            v-if="wsStore.activeTabId === null"
            class="absolute top-0 left-1 right-1 h-[2px] rounded-full bg-[var(--brand)]"
            aria-hidden="true"
          />
          <Home class="w-3.5 h-3.5 text-[var(--brand)] shrink-0" />
          <span>工作台</span>
        </button>
      </div>

      <TabScrollTrack
        ref="groupTrackRef"
        :active-key="wsStore.activeGroupKey"
        :item-count="wsStore.tabGroups.length"
        track-class="gap-1 px-2 pt-1 items-end"
      >
        <div
          v-for="group in wsStore.tabGroups"
          :key="group.key"
          :data-tab-key="group.key"
          class="relative group flex items-center gap-1.5 px-2.5 py-1 rounded-t-lg border border-b-0 text-[12px] cursor-pointer max-w-[260px] shrink-0 transition-colors"
          :class="[
            wsStore.activeGroupKey === group.key
              ? 'bg-[var(--bg-app)] border-[var(--border-subtle)] text-[var(--text-primary)] font-medium'
              : 'bg-transparent border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]',
            dragState?.active && dragState.kind === 'group' && dragState.key === group.key ? 'opacity-40' : '',
          ]"
          :title="groupTooltip(group)"
          @pointerdown="startItemDrag($event, 'group', group.key, group.label)"
          @click="handleClickGroup(group.key)"
          @auxclick.middle.prevent="wsStore.closeGroupTabs(group.key)"
          @contextmenu="openGroupContextMenu($event, group)"
        >
          <span
            v-if="dropTarget?.kind === 'group' && dropTarget.key === group.key"
            class="absolute top-0.5 bottom-0.5 w-[2px] rounded-full bg-[var(--brand)] pointer-events-none z-20"
            :class="dropTarget.position === 'before' ? '-left-[3px]' : '-right-[3px]'"
            aria-hidden="true"
          />
          <span
            v-if="wsStore.activeGroupKey === group.key"
            class="absolute top-0 left-1 right-1 h-[2px] rounded-full"
            :class="connEnv(group.connId) === 'prod' ? 'bg-[var(--env-prod)]' : 'bg-[var(--brand)]'"
            aria-hidden="true"
          />
          <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="envColorVar(connEnv(group.connId))" />
          <Layers
            v-if="group.dbType === 'redis'"
            class="w-3.5 h-3.5 shrink-0 text-rose-400"
          />
          <Database
            v-else
            class="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]"
          />
          <span class="truncate-line">{{ group.label }}</span>
          <span
            v-if="distinctConnCount > 1 && group.dbType === 'mysql' && group.database"
            class="text-[10.5px] text-[var(--text-muted)] truncate-line max-w-[72px] shrink-0"
          >
            {{ group.connName }}
          </span>
          <span
            v-if="group.tabs.length > 1"
            class="px-1 rounded bg-[var(--bg-hover)] text-[10px] leading-[1.35] tabular-nums text-[var(--text-muted)] shrink-0"
          >
            {{ group.tabs.length }}
          </span>
          <button
            type="button"
            class="p-0.5 rounded hover:bg-[var(--bg-hover)] opacity-60 group-hover:opacity-100 shrink-0 cursor-pointer"
            aria-label="关闭当前库全部标签"
            @click.stop="wsStore.closeGroupTabs(group.key)"
          >
            <X class="w-3 h-3" />
          </button>
        </div>
      </TabScrollTrack>
    </div>

    <!-- 第二行：当前数据库内的导航标签层 -->
    <div
      v-if="wsStore.activeTabId !== null && wsStore.activeGroupTabs.length > 0"
      class="flex items-stretch h-[31px] border-b border-[var(--border-subtle)] bg-[var(--bg-app)]"
    >
      <TabScrollTrack
        ref="tabTrackRef"
        :active-key="wsStore.activeTabId"
        :item-count="wsStore.activeGroupTabs.length"
        track-class="gap-1 px-2 pt-1 items-end"
      >
        <div
          v-for="tab in wsStore.activeGroupTabs"
          :key="tab.id"
          :data-tab-key="tab.id"
          class="relative group flex items-center gap-1.5 px-2.5 py-1 rounded-t-md border border-b-0 text-[11.5px] cursor-pointer max-w-[230px] shrink-0 transition-colors"
          :class="[
            wsStore.activeTabId === tab.id
              ? 'bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-primary)] font-medium'
              : 'bg-transparent border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]',
            dragState?.active && dragState.kind === 'tab' && dragState.key === tab.id ? 'opacity-40' : '',
          ]"
          :title="tab.title"
          @pointerdown="startItemDrag($event, 'tab', tab.id, innerTabTitle(tab))"
          @click="handleClickTab(tab.id)"
          @auxclick.middle.prevent="wsStore.closeTab(tab.id)"
          @contextmenu="openInnerTabContextMenu($event, tab)"
        >
          <span
            v-if="dropTarget?.kind === 'tab' && dropTarget.key === tab.id"
            class="absolute top-0.5 bottom-0.5 w-[2px] rounded-full bg-[var(--brand)] pointer-events-none z-20"
            :class="dropTarget.position === 'before' ? '-left-[3px]' : '-right-[3px]'"
            aria-hidden="true"
          />
          <span
            v-if="wsStore.activeTabId === tab.id"
            class="absolute top-0 left-1 right-1 h-[2px] rounded-full"
            :class="connEnv(tab.connId) === 'prod' ? 'bg-[var(--env-prod)]' : 'bg-[var(--brand)]'"
            aria-hidden="true"
          />
          <component :is="tabIcon(tab)" class="w-3.5 h-3.5 shrink-0" :class="tabIconClass(tab)" />
          <span class="truncate-line">{{ innerTabTitle(tab) }}</span>
          <button
            type="button"
            class="p-0.5 rounded hover:bg-[var(--bg-hover)] opacity-60 group-hover:opacity-100 shrink-0 cursor-pointer"
            aria-label="关闭标签页"
            @click.stop="wsStore.closeTab(tab.id)"
          >
            <X class="w-3 h-3" />
          </button>
        </div>
      </TabScrollTrack>
    </div>

    <Teleport to="body">
      <div
        v-if="dragState?.active"
        class="fixed z-[9999] pointer-events-none px-2.5 py-1 rounded-md border border-[var(--brand)] bg-[var(--bg-surface)]/95 text-[var(--text-primary)] shadow-lg text-[11.5px] font-medium max-w-[220px] truncate-line"
        :style="{
          left: `${dragState.currentX + 12}px`,
          top: `${dragState.currentY + 12}px`,
        }"
      >
        {{ dragState.label }}
      </div>
    </Teleport>
  </div>
</template>
