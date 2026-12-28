<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useWorkspaceStore, type ContextMenuItem } from '../stores/workspace'

const wsStore = useWorkspaceStore()
const menuRef = ref<HTMLElement | null>(null)
const pos = ref({ left: 0, top: 0 })

async function adjustPosition() {
  const menu = wsStore.contextMenu
  if (!menu) return
  pos.value = { left: menu.x, top: menu.y }
  await nextTick()
  const el = menuRef.value
  if (!el) return
  const rect = el.getBoundingClientRect()
  const pad = 8
  const left = Math.max(pad, Math.min(menu.x, window.innerWidth - rect.width - pad))
  const top = Math.max(pad, Math.min(menu.y, window.innerHeight - rect.height - pad))
  pos.value = { left, top }
}

watch(() => wsStore.contextMenu, adjustPosition)

function handleGlobalPointerDown(e: PointerEvent) {
  if (!wsStore.contextMenu) return
  const target = e.target as Node | null
  if (menuRef.value && target && menuRef.value.contains(target)) return
  wsStore.closeContextMenu()
}

function handleKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape' && wsStore.contextMenu) {
    wsStore.closeContextMenu()
  }
}

function handleDismiss() {
  if (wsStore.contextMenu) wsStore.closeContextMenu()
}

async function triggerItem(item: ContextMenuItem) {
  if (item.disabled || item.divider) return
  wsStore.closeContextMenu()
  await item.action?.()
}

onMounted(() => {
  window.addEventListener('pointerdown', handleGlobalPointerDown, true)
  window.addEventListener('keydown', handleKeyDown, true)
  window.addEventListener('blur', handleDismiss)
  window.addEventListener('resize', handleDismiss)
  window.addEventListener('scroll', handleDismiss, true)
})

onBeforeUnmount(() => {
  window.removeEventListener('pointerdown', handleGlobalPointerDown, true)
  window.removeEventListener('keydown', handleKeyDown, true)
  window.removeEventListener('blur', handleDismiss)
  window.removeEventListener('resize', handleDismiss)
  window.removeEventListener('scroll', handleDismiss, true)
})
</script>

<template>
  <Teleport to="body">
    <div
      v-if="wsStore.contextMenu"
      ref="menuRef"
      role="menu"
      class="fixed z-50 min-w-[184px] max-w-[280px] py-1 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-xl select-none"
      :style="{ left: `${pos.left}px`, top: `${pos.top}px` }"
      @contextmenu.prevent
    >
      <template v-for="(item, idx) in wsStore.contextMenu.items" :key="idx">
        <div
          v-if="item.divider"
          class="my-1 border-t border-[var(--border-subtle)]"
          role="separator"
        />
        <button
          v-else
          type="button"
          role="menuitem"
          :disabled="item.disabled"
          class="w-full flex items-center justify-between gap-4 px-3 py-1.5 text-left text-[12px] transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
          :class="
            item.danger
              ? 'text-[var(--danger)] hover:bg-[var(--env-prod-soft)]'
              : 'text-[var(--text-primary)] hover:bg-[var(--bg-hover)]'
          "
          @click="triggerItem(item)"
        >
          <span class="truncate-line">{{ item.label }}</span>
          <span
            v-if="item.shortcut"
            class="mono text-[10.5px] text-[var(--text-muted)] shrink-0"
          >
            {{ item.shortcut }}
          </span>
        </button>
      </template>
    </div>
  </Teleport>
</template>
