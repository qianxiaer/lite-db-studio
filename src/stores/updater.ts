import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { api, isTauriRuntime } from '../api/bridge'
import { useConnectionStore } from './connections'
import type { UpdateCheckResult, UpdateProgressEvent } from '../types/db'

export const useUpdaterStore = defineStore('updater', () => {
  const connStore = useConnectionStore()

  const dialogOpen = ref(false)
  const checking = ref(false)
  const updating = ref(false)
  const info = ref<UpdateCheckResult | null>(null)
  const progress = ref<UpdateProgressEvent | null>(null)
  const error = ref<string | null>(null)
  const lastCheckedAt = ref<number | null>(null)

  let lastNotifiedVersion: string | null = null
  let unlistenProgress: UnlistenFn | null = null

  const hasUpdate = computed(() => Boolean(info.value?.hasUpdate))

  async function ensureProgressListener() {
    if (!isTauriRuntime() || unlistenProgress) return
    try {
      unlistenProgress = await listen<UpdateProgressEvent>('update-progress', (event) => {
        progress.value = event.payload
      })
    } catch {
      // 非桌面上下文忽略事件订阅异常
    }
  }

  function disposeListener() {
    unlistenProgress?.()
    unlistenProgress = null
  }

  async function checkUpdate(options?: { silent?: boolean }): Promise<UpdateCheckResult | null> {
    const silent = options?.silent ?? false
    if (!isTauriRuntime()) {
      if (!silent) {
        error.value = '当前为浏览器预览模式，请在 Tauri 桌面客户端中检查更新'
      }
      return null
    }
    if (checking.value || updating.value) {
      return info.value
    }

    checking.value = true
    if (!silent) {
      error.value = null
    }

    try {
      const res = await api.checkForUpdate()
      info.value = res
      lastCheckedAt.value = Date.now()
      error.value = null

      if (silent && res.hasUpdate && lastNotifiedVersion !== res.latestVersion) {
        lastNotifiedVersion = res.latestVersion
        connStore.notify(
          'info',
          `发现新版本 v${res.latestVersion}`,
          '可点击右上角更新按钮一键更新并重启',
        )
      }
      return res
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      if (!silent) {
        error.value = msg
      }
      return null
    } finally {
      checking.value = false
    }
  }

  async function openDialog(autoCheck = true) {
    dialogOpen.value = true
    await ensureProgressListener()
    if (autoCheck && !updating.value) {
      await checkUpdate({ silent: false })
    }
  }

  function closeDialog() {
    if (updating.value) return
    dialogOpen.value = false
  }

  async function applyUpdate() {
    if (!isTauriRuntime()) {
      error.value = '当前为浏览器预览模式，无法执行自动更新'
      return
    }
    if (updating.value || !info.value?.hasUpdate) return

    await ensureProgressListener()
    updating.value = true
    error.value = null
    progress.value = {
      stage: 'checking',
      downloadedBytes: 0,
      totalBytes: info.value.assetSize ?? null,
      percent: null,
      message: '正在准备下载更新...',
    }

    try {
      await api.downloadAndApplyUpdate(info.value.latestVersion)
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      error.value = msg
      progress.value = null
      updating.value = false
      connStore.notify('error', '更新失败', msg)
    }
  }

  return {
    dialogOpen,
    checking,
    updating,
    info,
    progress,
    error,
    lastCheckedAt,
    hasUpdate,
    checkUpdate,
    openDialog,
    closeDialog,
    applyUpdate,
    disposeListener,
  }
})
