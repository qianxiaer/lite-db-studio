<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import {
  Plus,
  ShieldCheck,
  Database,
  Layers,
  Zap,
  ArrowRight,
} from '@lucide/vue'
import TopBar from './components/TopBar.vue'
import Sidebar from './components/Sidebar.vue'
import WorkspaceTabBar from './components/WorkspaceTabBar.vue'
import WorkbenchView from './components/WorkbenchView.vue'
import ConnectionDialog from './components/ConnectionDialog.vue'
import ConfirmDialog from './components/ConfirmDialog.vue'
import ContextMenu from './components/ContextMenu.vue'
import HistoryDialog from './components/HistoryDialog.vue'
import UpdateDialog from './components/UpdateDialog.vue'
import ToastContainer from './components/ToastContainer.vue'
import MysqlDatabaseView from './components/mysql/MysqlDatabaseView.vue'
import MysqlTableView from './components/mysql/MysqlTableView.vue'
import MysqlQueryView from './components/mysql/MysqlQueryView.vue'
import MysqlStructureView from './components/mysql/MysqlStructureView.vue'
import MysqlRoutineView from './components/mysql/MysqlRoutineView.vue'
import MysqlLocksView from './components/mysql/MysqlLocksView.vue'
import RedisBrowserView from './components/redis/RedisBrowserView.vue'
import RedisConsoleView from './components/redis/RedisConsoleView.vue'
import { useConnectionStore } from './stores/connections'
import { useUpdaterStore } from './stores/updater'
import { useWorkspaceStore } from './stores/workspace'
import type { ConnectionDto } from './types/db'

const connStore = useConnectionStore()
const wsStore = useWorkspaceStore()
const updaterStore = useUpdaterStore()

const connDialogOpen = ref(false)
const editingConn = ref<ConnectionDto | null>(null)
let silentUpdateTimer: ReturnType<typeof setTimeout> | null = null

function openCreateConn() {
  editingConn.value = null
  connDialogOpen.value = true
}

function openEditConn(conn: ConnectionDto) {
  editingConn.value = conn
  connDialogOpen.value = true
}

onMounted(() => {
  wsStore.initTheme()
  connStore.loadConnections()
  silentUpdateTimer = setTimeout(() => {
    updaterStore.checkUpdate({ silent: true })
  }, 2500)
})

onBeforeUnmount(() => {
  if (silentUpdateTimer) {
    clearTimeout(silentUpdateTimer)
    silentUpdateTimer = null
  }
  updaterStore.disposeListener()
})
</script>

<template>
  <div class="h-screen flex flex-col overflow-hidden bg-[var(--bg-app)] text-[var(--text-primary)]">
    <TopBar />

    <div class="flex-1 flex min-h-0">
      <Sidebar @create="openCreateConn" @edit="openEditConn" />

      <!-- 主工作区 -->
      <main class="flex-1 min-w-0 flex flex-col min-h-0">
        <WorkspaceTabBar />

        <!-- 主内容区（按 LRU 休眠策略保活，减少后台 Tab DOM 内存占用） -->
        <div class="flex-1 min-h-0 relative">
          <template v-for="tab in wsStore.tabs" :key="tab.id">
            <div
              v-if="wsStore.isTabMounted(tab)"
              v-show="wsStore.activeTabId === tab.id"
              class="h-full min-h-0"
            >
              <MysqlDatabaseView v-if="tab.kind === 'mysql-database'" :tab="tab" />
              <MysqlTableView v-else-if="tab.kind === 'mysql-table'" :tab="tab" />
              <MysqlQueryView v-else-if="tab.kind === 'mysql-query'" :tab="tab" />
              <MysqlStructureView v-else-if="tab.kind === 'mysql-structure'" :tab="tab" />
              <MysqlRoutineView v-else-if="tab.kind === 'mysql-routine'" :tab="tab" />
              <MysqlLocksView v-else-if="tab.kind === 'mysql-locks'" :tab="tab" />
              <RedisBrowserView v-else-if="tab.kind === 'redis-browser'" :tab="tab" />
              <RedisConsoleView v-else-if="tab.kind === 'redis-console'" :tab="tab" />
            </div>
          </template>

          <!-- 工作台 2.0：已有连接时展示宽屏自适应工作台 -->
          <WorkbenchView
            v-if="connStore.connections.length > 0"
            v-show="wsStore.activeTabId === null"
            :active="wsStore.activeTabId === null"
            @create="openCreateConn"
            @edit="openEditConn"
          />

          <!-- 无任何连接时的新手引导 -->
          <div v-else-if="wsStore.activeTabId === null" class="h-full flex items-center justify-center p-6">
            <div class="max-w-xl w-full space-y-6">
              <div class="space-y-2">
                <h1 class="text-[20px] font-semibold tracking-tight m-0">
                  轻量专注的 MySQL &amp; Redis 桌面客户端
                </h1>
                <p class="text-[13px] text-[var(--text-secondary)] m-0 leading-relaxed">
                  面向 VPN 直连测试与生产数据库日常排障设计：零冗余中间件，内置环境颜色隔离、生产默认只读保护与高危操作二次确认。
                </p>
              </div>

              <div class="grid grid-cols-1 sm:grid-cols-3 gap-3">
                <div class="p-3.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] space-y-1.5">
                  <ShieldCheck class="w-4 h-4 text-rose-500" />
                  <div class="font-medium text-[13px]">生产防误操作</div>
                  <p class="text-[12px] text-[var(--text-muted)] m-0">
                    生产库顶部红色警戒栏 + 默认只读锁，拦截 DROP / 无 WHERE 更新。
                  </p>
                </div>
                <div class="p-3.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] space-y-1.5">
                  <Database class="w-4 h-4 text-sky-500" />
                  <div class="font-medium text-[13px]">MySQL 高效排障</div>
                  <p class="text-[12px] text-[var(--text-muted)] m-0">
                    表数据分页筛选、雪花大整数无损展示、CodeMirror 自动补全与行内编辑。
                  </p>
                </div>
                <div class="p-3.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] space-y-1.5">
                  <Layers class="w-4 h-4 text-emerald-500" />
                  <div class="font-medium text-[13px]">Redis 安全扫描</div>
                  <p class="text-[12px] text-[var(--text-muted)] m-0">
                    Pipeline 批量 SCAN 替代 KEYS *，按 <code>:</code> 树形折叠并支持全类型编辑。
                  </p>
                </div>
              </div>

              <div class="flex items-center gap-3">
                <button type="button" class="btn btn-primary" @click="openCreateConn">
                  <Plus class="w-4 h-4" />
                  <span>新建数据库连接</span>
                  <ArrowRight class="w-3.5 h-3.5" />
                </button>
                <span class="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-muted)]">
                  <Zap class="w-3.5 h-3.5" />
                  密码采用本地 AES-256-GCM 加密存储
                </span>
              </div>
            </div>
          </div>
        </div>
      </main>
    </div>

    <ConnectionDialog
      :open="connDialogOpen"
      :editing="editingConn"
      @close="connDialogOpen = false"
    />
    <ConfirmDialog />
    <ContextMenu />
    <HistoryDialog />
    <UpdateDialog />
    <ToastContainer />
  </div>
</template>
