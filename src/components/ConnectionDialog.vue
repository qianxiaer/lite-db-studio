<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { X, Loader2, CheckCircle2, AlertCircle, Eye, EyeOff } from '@lucide/vue'
import { api, isTauriRuntime } from '../api/bridge'
import { useConnectionStore } from '../stores/connections'
import type { ConnectionDto, ConnectionInput, DbType, EnvType, TestConnectionResult } from '../types/db'

const props = defineProps<{
  open: boolean
  editing: ConnectionDto | null
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const connStore = useConnectionStore()
const dialogRef = ref<HTMLDialogElement | null>(null)
const testing = ref(false)
const saving = ref(false)
const showPassword = ref(false)
const testResult = ref<TestConnectionResult | null>(null)
const formError = ref('')
let testSeq = 0

const form = reactive<ConnectionInput>({
  id: undefined,
  name: '',
  dbType: 'mysql',
  env: 'test',
  group: '',
  host: '127.0.0.1',
  port: 3306,
  username: 'root',
  password: '',
  keepPassword: false,
  database: '',
  redisDb: 0,
  useTls: false,
  tlsInsecure: false,
  connectTimeoutSecs: 8,
  readOnly: false,
})

function resetForm(conn: ConnectionDto | null) {
  testSeq += 1
  testing.value = false
  saving.value = false
  showPassword.value = false
  testResult.value = null
  formError.value = ''
  if (conn) {
    form.id = conn.id
    form.name = conn.name
    form.dbType = conn.dbType
    form.env = conn.env
    form.group = conn.group
    form.host = conn.host
    form.port = conn.port
    form.username = conn.username
    form.password = ''
    form.keepPassword = conn.hasPassword
    form.database = conn.database
    form.redisDb = conn.redisDb
    form.useTls = conn.useTls
    form.tlsInsecure = conn.tlsInsecure
    form.connectTimeoutSecs = conn.connectTimeoutSecs
    form.readOnly = conn.readOnly
  } else {
    form.id = undefined
    form.name = ''
    form.dbType = 'mysql'
    form.env = 'test'
    form.group = ''
    form.host = '127.0.0.1'
    form.port = 3306
    form.username = 'root'
    form.password = ''
    form.keepPassword = false
    form.database = ''
    form.redisDb = 0
    form.useTls = false
    form.tlsInsecure = false
    form.connectTimeoutSecs = 8
    form.readOnly = false
  }
}

watch(
  () => props.open,
  (isOpen) => {
    const dlg = dialogRef.value
    if (!dlg) return
    if (isOpen) {
      resetForm(props.editing)
      if (!dlg.open) dlg.showModal()
    } else {
      testSeq += 1
      testing.value = false
      if (dlg.open) dlg.close()
    }
  },
)

function onTypeChange(nextType: DbType) {
  form.dbType = nextType
  if (!props.editing) {
    form.port = nextType === 'mysql' ? 3306 : 6379
    form.username = nextType === 'mysql' ? 'root' : ''
  }
}

function onEnvChange(nextEnv: EnvType) {
  form.env = nextEnv
  // 切换为生产环境时默认自动开启只读保护
  if (nextEnv === 'prod') {
    form.readOnly = true
  } else if (!props.editing) {
    form.readOnly = false
  }
}

function buildPayload(): ConnectionInput {
  return {
    ...form,
    port: Number(form.port) || (form.dbType === 'mysql' ? 3306 : 6379),
    redisDb: Number(form.redisDb) || 0,
    connectTimeoutSecs: Number(form.connectTimeoutSecs) || 8,
    keepPassword: Boolean(props.editing && !form.password && form.keepPassword),
  }
}

async function handleTest() {
  if (!form.host.trim()) {
    formError.value = '请填写主机地址（Host / IP）'
    return
  }
  const currentSeq = ++testSeq
  formError.value = ''
  testing.value = true
  testResult.value = null
  const timeoutMs = (Number(form.connectTimeoutSecs) || 8) * 1000 + 5000
  let timer: ReturnType<typeof setTimeout> | undefined
  try {
    const res = await Promise.race([
      api.testConnection(buildPayload()),
      new Promise<TestConnectionResult>((_, reject) => {
        timer = setTimeout(() => reject(new Error('连接测试响应超时，请确认后端服务是否正常')), timeoutMs)
      }),
    ])
    if (currentSeq !== testSeq) return
    testResult.value = res
  } catch (e) {
    if (currentSeq !== testSeq) return
    testResult.value = {
      ok: false,
      latencyMs: 0,
      message: String(e),
    }
  } finally {
    if (timer) clearTimeout(timer)
    if (currentSeq === testSeq) {
      testing.value = false
    }
  }
}

async function handleSave() {
  if (!form.name.trim()) {
    formError.value = '请填写连接名称（如：订单测试库）'
    return
  }
  if (!form.host.trim()) {
    formError.value = '请填写主机地址'
    return
  }
  if (!isTauriRuntime()) {
    formError.value = '当前处于浏览器预览模式，需在 Tauri 桌面客户端内保存配置'
    return
  }
  formError.value = ''
  saving.value = true
  try {
    const saved = await connStore.saveConnection(buildPayload())
    emit('close')
    await connStore.connectOrRefresh(saved.id)
  } catch (e) {
    formError.value = String(e)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <dialog
    ref="dialogRef"
    aria-labelledby="conn-dlg-title"
    class="w-[540px]"
    @cancel.prevent="emit('close')"
  >
    <div class="flex items-center justify-between px-5 py-3.5 border-b border-[var(--border-subtle)]">
      <h1 id="conn-dlg-title" class="text-[15px] font-semibold m-0">
        {{ editing ? '编辑数据库连接' : '新建数据库连接' }}
      </h1>
      <button type="button" class="btn btn-sm px-1.5" aria-label="关闭" @click="emit('close')">
        <X class="w-4 h-4" />
      </button>
    </div>

    <form class="p-5 space-y-4 overflow-y-auto scroller max-h-[75vh]" @submit.prevent="handleSave">
      <!-- 类型与环境 -->
      <div class="grid grid-cols-2 gap-3">
        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            数据源类型
          </label>
          <div class="grid grid-cols-2 gap-1.5">
            <button
              type="button"
              class="btn btn-sm"
              :class="form.dbType === 'mysql' ? 'btn-primary' : ''"
              :disabled="Boolean(editing)"
              @click="onTypeChange('mysql')"
            >
              MySQL
            </button>
            <button
              type="button"
              class="btn btn-sm"
              :class="form.dbType === 'redis' ? 'btn-primary' : ''"
              :disabled="Boolean(editing)"
              @click="onTypeChange('redis')"
            >
              Redis
            </button>
          </div>
        </div>

        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            环境标识（含安全隔离）
          </label>
          <select
            :value="form.env"
            class="field-input"
            @change="onEnvChange(($event.target as HTMLSelectElement).value as EnvType)"
          >
            <option value="local">本地 (Local)</option>
            <option value="dev">开发 (Dev)</option>
            <option value="test">测试 (Test)</option>
            <option value="staging">预发 (Staging)</option>
            <option value="prod">生产 (Prod · 默认只读)</option>
          </select>
        </div>
      </div>

      <!-- 名称与分组 -->
      <div class="grid grid-cols-3 gap-3">
        <div class="col-span-2">
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            连接名称 *
          </label>
          <input
            v-model="form.name"
            type="text"
            autofocus
            placeholder="例如：线上订单只读从库 / 测试 Redis"
            class="field-input"
          />
        </div>
        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            分组（可选）
          </label>
          <input v-model="form.group" type="text" placeholder="核心交易" class="field-input" />
        </div>
      </div>

      <!-- Host & Port -->
      <div class="grid grid-cols-4 gap-3">
        <div class="col-span-3">
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            主机地址 / VPN 内网 IP *
          </label>
          <input
            v-model="form.host"
            type="text"
            placeholder="10.x.x.x 或域名"
            class="field-input mono"
          />
        </div>
        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            端口
          </label>
          <input v-model.number="form.port" type="number" class="field-input mono tabular-nums" />
        </div>
      </div>

      <!-- 用户名与密码 -->
      <div class="grid grid-cols-2 gap-3">
        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            {{ form.dbType === 'mysql' ? '用户名' : 'ACL 用户名（可选）' }}
          </label>
          <input v-model="form.username" type="text" class="field-input mono" />
        </div>
        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            密码
            <span v-if="editing && form.keepPassword" class="text-[11px] text-[var(--text-muted)]">
              （留空则保留原密码）
            </span>
          </label>
          <div class="relative">
            <input
              v-model="form.password"
              :type="showPassword ? 'text' : 'password'"
              placeholder="本地 AES-GCM 加密保存"
              class="field-input mono pr-8"
            />
            <button
              type="button"
              class="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              :title="showPassword ? '隐藏密码' : '显示密码'"
              @click="showPassword = !showPassword"
            >
              <EyeOff v-if="showPassword" class="w-3.5 h-3.5" />
              <Eye v-else class="w-3.5 h-3.5" />
            </button>
          </div>
          <p
            v-if="form.password && form.password !== form.password.trim()"
            class="text-[11px] text-amber-500 mt-1 mb-0"
          >
            检测到密码首尾包含空格，请确认是否正确
          </p>
        </div>
      </div>

      <!-- 默认库与超时 -->
      <div class="grid grid-cols-2 gap-3">
        <div v-if="form.dbType === 'mysql'">
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            默认数据库（可选）
          </label>
          <input v-model="form.database" type="text" placeholder="留空查看全部库" class="field-input mono" />
        </div>
        <div v-else>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            默认 Redis DB (0–15)
          </label>
          <input v-model.number="form.redisDb" type="number" min="0" max="15" class="field-input mono" />
        </div>

        <div>
          <label class="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
            连接超时（秒，适配 VPN 慢链路）
          </label>
          <input
            v-model.number="form.connectTimeoutSecs"
            type="number"
            min="2"
            max="60"
            class="field-input mono tabular-nums"
          />
        </div>
      </div>

      <!-- 安全与 TLS 选项 -->
      <div class="p-3 rounded-lg bg-[var(--bg-elevated)] border border-[var(--border-subtle)] space-y-2">
        <label class="flex items-center gap-2 cursor-pointer">
          <input v-model="form.readOnly" type="checkbox" />
          <span class="font-medium text-[12.5px]">开启「只读保护模式」（推荐生产环境勾选）</span>
        </label>
        <div class="flex flex-wrap items-center gap-4 pt-1">
          <label class="flex items-center gap-2 cursor-pointer text-[12px] text-[var(--text-secondary)]">
            <input v-model="form.useTls" type="checkbox" />
            <span>启用 TLS / SSL 加密</span>
          </label>
          <label
            v-if="form.useTls"
            class="flex items-center gap-2 cursor-pointer text-[12px] text-[var(--text-secondary)]"
          >
            <input v-model="form.tlsInsecure" type="checkbox" />
            <span>跳过自签名证书校验</span>
          </label>
        </div>
      </div>

      <!-- 错误 / 测试反馈 -->
      <div
        v-if="formError"
        class="p-2.5 rounded-lg bg-[var(--env-prod-soft)] text-[var(--env-prod)] text-[12px]"
      >
        {{ formError }}
      </div>

      <div
        v-if="testResult"
        class="p-2.5 rounded-lg border text-[12px] flex items-start gap-2"
        :class="
          testResult.ok
            ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-500'
            : 'border-rose-500/40 bg-rose-500/10 text-rose-500'
        "
      >
        <CheckCircle2 v-if="testResult.ok" class="w-4 h-4 shrink-0 mt-0.5" />
        <AlertCircle v-else class="w-4 h-4 shrink-0 mt-0.5" />
        <div class="min-w-0">
          <div class="font-medium">{{ testResult.message }}</div>
          <div v-if="testResult.ok" class="text-[11px] opacity-80 tabular-nums">
            握手延迟：{{ testResult.latencyMs }} ms
          </div>
        </div>
      </div>

      <!-- 底部按钮 -->
      <div class="flex items-center justify-between pt-2 border-t border-[var(--border-subtle)]">
        <button type="button" class="btn" :disabled="testing" @click="handleTest">
          <Loader2 v-if="testing" class="w-3.5 h-3.5 animate-spin" />
          <span>测试连接</span>
        </button>

        <div class="flex items-center gap-2">
          <button type="button" class="btn" @click="emit('close')">取消</button>
          <button type="submit" class="btn btn-primary" :disabled="saving">
            <Loader2 v-if="saving" class="w-3.5 h-3.5 animate-spin" />
            <span>保存并连接</span>
          </button>
        </div>
      </div>
    </form>
  </dialog>
</template>
