<script setup lang="ts">
import { Folder, FolderOpen } from '@lucide/vue'
import type { RedisKeySummary } from '../../types/db'

export interface RedisTreeNode {
  id: string
  label: string
  children: RedisTreeNode[]
  keys: RedisKeySummary[]
  totalCount: number
}

const props = defineProps<{
  node: RedisTreeNode
  depth: number
  expandedPrefixes: Record<string, boolean>
  selectedKeys: Record<string, boolean>
  activeKey: string | null
  typeColor: (t: string) => string
}>()

const emit = defineEmits<{
  (e: 'toggle-prefix', id: string): void
  (e: 'open-key', key: string): void
  (e: 'toggle-select', key: string, checked: boolean): void
}>()

function isExpanded() {
  return props.expandedPrefixes[props.node.id] ?? props.depth === 0
}
</script>

<template>
  <div>
    <button
      type="button"
      class="w-full flex items-center justify-between px-2 py-1 rounded hover:bg-[var(--bg-hover)] text-[12px] cursor-pointer"
      @click="emit('toggle-prefix', node.id)"
    >
      <span class="flex items-center gap-1.5 min-w-0 font-medium">
        <FolderOpen v-if="isExpanded()" class="w-3.5 h-3.5 text-amber-500 shrink-0" />
        <Folder v-else class="w-3.5 h-3.5 text-amber-500 shrink-0" />
        <span class="mono truncate-line">{{ node.label }}</span>
      </span>
      <span class="text-[11px] text-[var(--text-muted)] tabular-nums shrink-0">{{ node.totalCount }}</span>
    </button>

    <div v-if="isExpanded()" class="pl-3 space-y-0.5 mt-0.5">
      <RedisKeyTreeNode
        v-for="child in node.children"
        :key="child.id"
        :node="child"
        :depth="depth + 1"
        :expanded-prefixes="expandedPrefixes"
        :selected-keys="selectedKeys"
        :active-key="activeKey"
        :type-color="typeColor"
        @toggle-prefix="emit('toggle-prefix', $event)"
        @open-key="emit('open-key', $event)"
        @toggle-select="(k, v) => emit('toggle-select', k, v)"
      />

      <div
        v-for="item in node.keys"
        :key="item.key"
        class="flex items-center gap-1.5 px-2 py-1 rounded cursor-pointer text-[12px]"
        :class="activeKey === item.key ? 'bg-[var(--brand)]/15 text-[var(--brand)]' : 'hover:bg-[var(--bg-hover)]'"
        @click="emit('open-key', item.key)"
      >
        <input
          :checked="Boolean(selectedKeys[item.key])"
          type="checkbox"
          @click.stop
          @change="emit('toggle-select', item.key, ($event.target as HTMLInputElement).checked)"
        />
        <span class="px-1 rounded text-[10px] font-semibold uppercase shrink-0" :class="typeColor(item.keyType)">
          {{ item.keyType.slice(0, 3) }}
        </span>
        <span class="mono truncate-line flex-1" :title="item.key">{{ item.key }}</span>
      </div>
    </div>
  </div>
</template>
