<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Shield,
  ShieldOff,
  RefreshCw,
  History,
  Sun,
  Moon,
  Database,
  Wifi,
  Minus,
  Square,
  Copy,
  X,
  ArrowUpCircle,
} from '@lucide/vue'
import { isTauriRuntime } from '../api/bridge'
import { useConnectionStore } from '../stores/connections'
import { useUpdaterStore } from '../stores/updater'
import { useWorkspaceStore } from '../stores/workspace'
import { ENV_LABELS, type EnvType } from '../types/db'

const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()
const updaterStore = useUpdaterStore()

const inTauri = isTauriRuntime()
const isMaximized = ref(false)
let unlistenResize: (() => void) | null = null

const activeConn = computed(() => wsStore.activeConnection)
const activeRt = computed(() =>
  activeConn.value ? connStore.runtime[activeConn.value.id] : undefined,
)

const isProd = computed(() => activeConn.value?.env === 'prod')

const connectedCount = computed(
  () => Object.values(connStore.runtime).filter((r) => r.status === 'connected').length,
)

const activeTargetLabel = computed(() => {
  const tab = wsStore.activeTab
  if (!tab) return ''
  if (tab.database && tab.table) return `${tab.database}.${tab.table}`
  if (tab.database) return tab.database
  if (typeof tab.redisDb === 'number') return `db${tab.redisDb}`
  return ''
})

function envBadgeStyle(env: EnvType) {
  switch (env) {
    case 'prod':
      return 'bg-[var(--env-prod)] text-white'
    case 'staging':
      return 'bg-[var(--env-staging)] text-white'
    case 'test':
      return 'bg-[var(--env-test)] text-white'
    case 'dev':
      return 'bg-[var(--env-dev)] text-white'
    default:
      return 'bg-[var(--env-local)] text-white'
  }
}

function handleToggleReadOnly() {
  const conn = activeConn.value
  if (!conn) return
  if (conn.readOnly && conn.env === 'prod') {
    wsStore.requestConfirm({
      title: '解锁【生产环境】写入权限？',
      description: `连接「${conn.name}」当前处于生产只读保护中。解锁后允许执行写入、修改或删除操作，请务必谨慎！`,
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

async function handleReconnect() {
  if (!activeConn.value) return
  await connStore.connectOrRefresh(activeConn.value.id, true)
}

function toggleTheme() {
  wsStore.applyTheme(wsStore.theme === 'dark' ? 'light' : 'dark')
}

async function syncMaximizedState() {
  if (!inTauri) return
  try {
    isMaximized.value = await getCurrentWindow().isMaximized()
  } catch {
    // 忽略窗口状态读取异常
  }
}

async function minimizeWin() {
  if (!inTauri) return
  await getCurrentWindow().minimize()
}

async function toggleMaximizeWin() {
  if (!inTauri) return
  const win = getCurrentWindow()
  await win.toggleMaximize()
  isMaximized.value = await win.isMaximized()
}

async function closeWin() {
  if (!inTauri) return
  await getCurrentWindow().close()
}

onMounted(async () => {
  if (!inTauri) return
  await syncMaximizedState()
  try {
    unlistenResize = await getCurrentWindow().onResized(() => {
      syncMaximizedState()
    })
  } catch {
    // 忽略事件注册异常
  }
})

onBeforeUnmount(() => {
  unlistenResize?.()
  unlistenResize = null
})
</script>

<template>
  <header class="shrink-0 select-none">
    <!-- 生产环境顶部红色警戒条 -->
    <div
      v-if="isProd"
      class="h-[2.5px] w-full bg-[var(--env-prod)]"
      aria-hidden="true"
    />

    <div
      class="flex items-center justify-between gap-2 pl-3 pr-1 h-[38px] border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]"
      :class="isProd ? 'topbar-prod' : ''"
    >
      <!-- 左侧品牌与当前激活连接上下文（可拖拽区域） -->
      <div
        data-tauri-drag-region
        class="flex items-center gap-2.5 min-w-0 flex-1 h-full"
        @dblclick="toggleMaximizeWin"
      >
        <div data-tauri-drag-region class="flex items-center gap-2 shrink-0">
          <div
            class="w-5 h-5 rounded bg-[var(--brand)] text-[var(--brand-fg)] flex items-center justify-center shadow-xs pointer-events-none"
          >
            <Database class="w-3 h-3" />
          </div>
          <span class="font-semibold tracking-tight text-[13px] pointer-events-none">LiteDB</span>
        </div>

        <div
          v-if="activeConn"
          data-tauri-drag-region
          class="flex items-center gap-1.5 pl-2.5 border-l border-[var(--border-subtle)] min-w-0"
        >
          <span
            class="px-1.5 py-0.5 rounded text-[10.5px] font-semibold tracking-wide shrink-0 pointer-events-none"
            :class="envBadgeStyle(activeConn.env)"
          >
            {{ ENV_LABELS[activeConn.env] }}
          </span>
          <span
            class="font-medium text-[12.5px] truncate-line max-w-[150px] pointer-events-none"
            :title="activeConn.name"
          >
            {{ activeConn.name }}
          </span>
          <template v-if="activeTargetLabel">
            <span class="text-[var(--text-muted)] pointer-events-none">/</span>
            <span
              class="mono text-[12px] text-[var(--text-primary)] truncate-line max-w-[200px] pointer-events-none"
              :title="activeTargetLabel"
            >
              {{ activeTargetLabel }}
            </span>
          </template>
          <span class="mono text-[11px] text-[var(--text-muted)] truncate-line hidden xl:inline pointer-events-none">
            {{ activeConn.host }}:{{ activeConn.port }}
          </span>
          <span
            v-if="activeRt?.status === 'connected'"
            class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-emerald-500/10 text-[10.5px] text-emerald-500 tabular-nums shrink-0 pointer-events-none"
          >
            <Wifi class="w-2.5 h-2.5" />
            {{ activeRt.latencyMs ?? 0 }}ms
            <template v-if="activeRt.version">· {{ activeRt.version }}</template>
          </span>
        </div>

        <div
          v-else-if="connectedCount > 0"
          data-tauri-drag-region
          class="flex items-center gap-2 pl-2.5 border-l border-[var(--border-subtle)]"
        >
          <span class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-emerald-500/10 text-[11px] text-emerald-500 font-medium tabular-nums pointer-events-none">
            <span class="w-1.5 h-1.5 rounded-full bg-emerald-500" />
            已连接 {{ connectedCount }} 个实例
          </span>
        </div>

        <div v-else data-tauri-drag-region class="text-[11.5px] text-[var(--text-muted)] hidden sm:block pointer-events-none">
          MySQL &amp; Redis 工作台
        </div>
      </div>

      <!-- 右侧精简功能键 + 窗口控制区 -->
      <div class="flex items-center gap-1 shrink-0" @dblclick.stop>
        <template v-if="activeConn">
          <button
            type="button"
            class="btn btn-sm py-1 px-2 text-[11.5px]"
            :class="
              activeConn.readOnly
                ? 'border-emerald-500/40 text-emerald-500'
                : 'border-amber-500/40 text-amber-500'
            "
            :title="activeConn.readOnly ? '当前只读保护中，点击切换为可写模式' : '当前可写模式，点击开启只读保护'"
            @click="handleToggleReadOnly"
          >
            <Shield v-if="activeConn.readOnly" class="w-3.5 h-3.5" />
            <ShieldOff v-else class="w-3.5 h-3.5" />
            <span>{{ activeConn.readOnly ? '只读' : '可写' }}</span>
          </button>

          <button
            type="button"
            class="btn btn-icon"
            :disabled="activeRt?.status === 'connecting'"
            title="重建连接池（重连）"
            aria-label="重连"
            @click="handleReconnect"
          >
            <RefreshCw
              class="w-3.5 h-3.5"
              :class="activeRt?.status === 'connecting' ? 'animate-spin' : ''"
            />
          </button>
        </template>

        <button
          type="button"
          class="btn btn-icon relative"
          :title="
            updaterStore.hasUpdate && updaterStore.info
              ? `发现新版本 v${updaterStore.info.latestVersion}，点击查看更新`
              : '检查更新'
          "
          aria-label="检查更新"
          @click="updaterStore.openDialog(true)"
        >
          <ArrowUpCircle
            class="w-3.5 h-3.5"
            :class="updaterStore.hasUpdate ? 'text-[var(--brand)]' : ''"
          />
          <span
            v-if="updaterStore.hasUpdate"
            class="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full bg-[var(--brand)]"
            aria-hidden="true"
          />
        </button>

        <button
          type="button"
          class="btn btn-icon"
          title="执行历史记录"
          aria-label="执行历史记录"
          @click="wsStore.historyOpen = true"
        >
          <History class="w-3.5 h-3.5" />
        </button>

        <button
          type="button"
          class="btn btn-icon"
          :title="wsStore.theme === 'dark' ? '切换浅色主题' : '切换深色主题'"
          aria-label="切换主题"
          @click="toggleTheme"
        >
          <Sun v-if="wsStore.theme === 'dark'" class="w-3.5 h-3.5" />
          <Moon v-else class="w-3.5 h-3.5" />
        </button>

        <!-- 无头模式窗口三键（仅 Tauri 桌面客户端显示） -->
        <div
          v-if="inTauri"
          class="flex items-center ml-1 pl-1.5 border-l border-[var(--border-subtle)]"
        >
          <button
            type="button"
            class="w-8 h-7 rounded flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
            title="最小化"
            aria-label="最小化"
            @click="minimizeWin"
          >
            <Minus class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            class="w-8 h-7 rounded flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
            :title="isMaximized ? '还原窗口' : '最大化'"
            :aria-label="isMaximized ? '还原窗口' : '最大化'"
            @click="toggleMaximizeWin"
          >
            <Copy v-if="isMaximized" class="w-3 h-3" />
            <Square v-else class="w-3 h-3" />
          </button>
          <button
            type="button"
            class="w-8 h-7 rounded flex items-center justify-center text-[var(--text-secondary)] hover:bg-[#e5484d] hover:text-white transition-colors cursor-pointer"
            title="关闭"
            aria-label="关闭"
            @click="closeWin"
          >
            <X class="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  </header>
</template>
