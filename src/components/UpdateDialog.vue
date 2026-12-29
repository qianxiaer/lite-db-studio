<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  AlertCircle,
  CheckCircle2,
  Copy,
  Download,
  Loader2,
  RefreshCw,
  RotateCw,
  X,
} from '@lucide/vue'
import { useConnectionStore } from '../stores/connections'
import { useUpdaterStore } from '../stores/updater'

const updater = useUpdaterStore()
const connStore = useConnectionStore()
const dialogRef = ref<HTMLDialogElement | null>(null)
const FALLBACK_RELEASE_URL = 'https://github.com/qianxiaer/lite-db-studio/releases'
const effectiveReleaseUrl = computed(() => updater.info?.releaseUrl || FALLBACK_RELEASE_URL)

watch(
  () => updater.dialogOpen,
  (open) => {
    const dlg = dialogRef.value
    if (!dlg) return
    if (open) {
      if (!dlg.open) dlg.showModal()
    } else if (dlg.open) {
      dlg.close()
    }
  },
)

function handleCancel() {
  updater.closeDialog()
}

function formatBytes(bytes?: number | null): string {
  if (bytes === null || bytes === undefined || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB']
  let val = bytes
  let idx = 0
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024
    idx++
  }
  return `${val.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`
}

const installModeLabel = computed(() => {
  if (!updater.info) return ''
  return updater.info.installMode === 'installer' ? '安装版 (NSIS)' : '便携版 (单文件)'
})

const progressPercent = computed<number | undefined>(() => {
  const p = updater.progress
  if (!p) return undefined
  if (typeof p.percent === 'number' && p.stage === 'downloading') {
    return p.percent
  }
  if (p.stage === 'verifying' || p.stage === 'applying' || p.stage === 'restarting') {
    return 100
  }
  return undefined
})

const progressDetailText = computed(() => {
  const p = updater.progress
  if (!p) return ''
  if (p.stage === 'downloading' && p.totalBytes) {
    return `${formatBytes(p.downloadedBytes)} / ${formatBytes(p.totalBytes)} (${p.percent ?? 0}%)`
  }
  if (p.stage === 'downloading' && p.downloadedBytes > 0) {
    return `已下载 ${formatBytes(p.downloadedBytes)}`
  }
  return ''
})

async function copyReleaseUrl() {
  const url = effectiveReleaseUrl.value
  try {
    await navigator.clipboard.writeText(url)
    connStore.notify('success', '已复制 Release 页面链接')
  } catch {
    connStore.notify('warning', '复制失败', url)
  }
}
</script>

<template>
  <dialog
    ref="dialogRef"
    aria-labelledby="update-dlg-title"
    class="w-[520px]"
    @cancel.prevent="handleCancel"
  >
    <div class="flex items-center justify-between px-5 py-3.5 border-b border-[var(--border-subtle)]">
      <div class="flex items-center gap-2 min-w-0">
        <Download class="w-4 h-4 text-[var(--brand)] shrink-0" />
        <h1 id="update-dlg-title" class="text-[15px] font-semibold m-0">检查与一键更新</h1>
        <span
          v-if="installModeLabel"
          class="px-1.5 py-0.5 rounded bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] shrink-0"
        >
          {{ installModeLabel }}
        </span>
      </div>
      <button
        type="button"
        class="btn btn-sm px-1.5"
        aria-label="关闭"
        :disabled="updater.updating"
        @click="updater.closeDialog()"
      >
        <X class="w-4 h-4" />
      </button>
    </div>

    <div class="p-5 space-y-4">
      <!-- 检查中骨架/提示 -->
      <div
        v-if="updater.checking && !updater.info"
        class="py-8 flex flex-col items-center justify-center gap-2.5 text-[var(--text-secondary)]"
      >
        <Loader2 class="w-5 h-5 animate-spin text-[var(--brand)]" />
        <span class="text-[13px]">正在连接 GitHub Releases 检查最新版本...</span>
      </div>

      <!-- 错误提示 -->
      <div
        v-if="updater.error"
        class="p-3 rounded-lg border border-rose-500/40 bg-[var(--env-prod-soft)] flex items-start gap-2.5 text-[12.5px]"
      >
        <AlertCircle class="w-4 h-4 text-[var(--danger)] shrink-0 mt-0.5" />
        <div class="min-w-0 flex-1 space-y-1">
          <div class="font-medium text-[var(--danger)]">更新检查或执行出现异常</div>
          <div class="text-[var(--text-secondary)] break-all">{{ updater.error }}</div>
        </div>
      </div>

      <!-- 版本信息卡片 -->
      <template v-if="updater.info">
        <div class="grid grid-cols-2 gap-3">
          <div class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)]">
            <div class="text-[11px] text-[var(--text-muted)]">当前版本</div>
            <div class="mono text-[14px] font-semibold mt-0.5 tabular-nums">
              v{{ updater.info.currentVersion }}
            </div>
          </div>
          <div
            class="p-3 rounded-lg border bg-[var(--bg-app)]"
            :class="
              updater.info.hasUpdate
                ? 'border-[var(--brand)]/50'
                : 'border-[var(--border-subtle)]'
            "
          >
            <div class="text-[11px] text-[var(--text-muted)]">最新发布</div>
            <div class="flex items-center gap-2 mt-0.5">
              <span class="mono text-[14px] font-semibold tabular-nums">
                v{{ updater.info.latestVersion }}
              </span>
              <span
                v-if="updater.info.hasUpdate"
                class="px-1.5 py-0.5 rounded text-[10.5px] font-medium bg-[var(--brand)] text-[var(--brand-fg)]"
              >
                可更新
              </span>
              <span
                v-else
                class="inline-flex items-center gap-1 text-[11px] text-emerald-500 font-medium"
              >
                <CheckCircle2 class="w-3.5 h-3.5" />
                已是最新
              </span>
            </div>
          </div>
        </div>

        <!-- 有新版本：展示发布信息与更新说明 -->
        <div v-if="updater.info.hasUpdate" class="space-y-2.5">
          <div class="flex items-center justify-between text-[12px] text-[var(--text-secondary)] gap-2 flex-wrap">
            <span v-if="updater.info.assetName" class="mono truncate-line" :title="updater.info.assetName">
              目标包：{{ updater.info.assetName }}
              <template v-if="updater.info.assetSize">
                （{{ formatBytes(updater.info.assetSize) }}）
              </template>
            </span>
            <span v-if="updater.info.publishedAt" class="text-[var(--text-muted)] tabular-nums shrink-0">
              {{ new Date(updater.info.publishedAt).toLocaleString() }}
            </span>
          </div>

          <div
            v-if="updater.info.releaseNotes.trim()"
            class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] max-h-44 overflow-y-auto scroller"
          >
            <pre class="text-[12px] leading-relaxed whitespace-pre-wrap break-words m-0 font-sans text-[var(--text-secondary)]">{{ updater.info.releaseNotes }}</pre>
          </div>
          <div
            v-else
            class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] text-[12px] text-[var(--text-muted)]"
          >
            本次发布暂无详细更新说明。
          </div>

          <div
            v-if="updater.info.autoUpdateBlockedReason"
            class="p-2.5 rounded-lg border border-amber-500/40 bg-[var(--env-staging-soft)] text-[12px] text-[var(--text-secondary)]"
          >
            {{ updater.info.autoUpdateBlockedReason }}
          </div>
        </div>

        <!-- 无新版本提示 -->
        <div
          v-else
          class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] text-[12.5px] text-[var(--text-secondary)] flex items-center justify-between gap-2"
        >
          <span>当前客户端已处于最新版本，本地连接配置与执行历史不会因更新而丢失。</span>
        </div>
      </template>

      <!-- 下载与替换进度 -->
      <div
        v-if="updater.updating && updater.progress"
        class="p-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-app)] space-y-2"
      >
        <div class="flex items-center justify-between gap-2 text-[12px]">
          <span role="status" aria-live="polite" class="font-medium text-[var(--text-primary)] truncate-line">
            {{ updater.progress.message }}
          </span>
          <span v-if="progressDetailText" class="mono text-[11px] text-[var(--text-muted)] tabular-nums shrink-0">
            {{ progressDetailText }}
          </span>
        </div>
        <progress
          class="update-progress"
          max="100"
          :value="progressPercent"
          aria-label="更新下载与安装进度"
        />
      </div>

      <!-- 底部操作栏 -->
      <div class="flex items-center justify-between gap-2 pt-1">
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="btn btn-sm"
            :disabled="updater.checking || updater.updating"
            @click="updater.checkUpdate({ silent: false })"
          >
            <RefreshCw class="w-3.5 h-3.5" :class="updater.checking ? 'animate-spin' : ''" />
            <span>{{ updater.checking ? '检查中...' : '重新检查' }}</span>
          </button>

          <button
            v-if="updater.info?.releaseUrl || updater.error"
            type="button"
            class="btn btn-sm"
            :disabled="updater.updating"
            title="复制 GitHub Release 页面链接"
            @click="copyReleaseUrl"
          >
            <Copy class="w-3.5 h-3.5" />
            <span>复制发布页</span>
          </button>
        </div>

        <div class="flex items-center gap-2">
          <button
            type="button"
            class="btn"
            :disabled="updater.updating"
            @click="updater.closeDialog()"
          >
            关闭
          </button>
          <button
            v-if="updater.info?.hasUpdate"
            type="button"
            autofocus
            class="btn btn-primary"
            :disabled="updater.updating || !updater.info.canAutoUpdate"
            @click="updater.applyUpdate()"
          >
            <Loader2 v-if="updater.updating" class="w-3.5 h-3.5 animate-spin" />
            <RotateCw v-else class="w-3.5 h-3.5" />
            <span>{{ updater.updating ? '正在更新...' : '一键更新并重启' }}</span>
          </button>
        </div>
      </div>
    </div>
  </dialog>
</template>
