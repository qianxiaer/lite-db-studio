export type DbType = 'mysql' | 'redis'
export type EnvType = 'local' | 'dev' | 'test' | 'staging' | 'prod'

export interface ConnectionInput {
  id?: string
  name: string
  dbType: DbType
  env: EnvType
  group: string
  host: string
  port: number
  username: string
  password?: string
  keepPassword: boolean
  database: string
  redisDb: number
  useTls: boolean
  tlsInsecure: boolean
  connectTimeoutSecs: number
  readOnly: boolean
}

export interface ConnectionDto {
  id: string
  name: string
  dbType: DbType
  env: EnvType
  group: string
  host: string
  port: number
  username: string
  hasPassword: boolean
  database: string
  redisDb: number
  useTls: boolean
  tlsInsecure: boolean
  connectTimeoutSecs: number
  readOnly: boolean
  createdAt: string
  updatedAt: string
}

export interface ConnectionOrderEntry {
  id: string
  group: string
}

export interface TestConnectionResult {
  ok: boolean
  latencyMs: number
  serverVersion?: string | null
  message: string
}

export interface MysqlTableMeta {
  name: string
  tableType: string
  rowsApprox?: number | null
  dataLength?: number | null
  comment: string
}

export interface MysqlRoutineMeta {
  name: string
  routineType: 'PROCEDURE' | 'FUNCTION' | string
  definer: string
  comment: string
  modified: string
}

export interface MysqlRoutineDetail {
  database: string
  name: string
  routineType: 'PROCEDURE' | 'FUNCTION' | string
  definer: string
  comment: string
  modified: string
  createSql: string
  partial: boolean
}

export interface TableColumnInfo {
  name: string
  columnType: string
  nullable: boolean
  key: string
  defaultValue?: string | null
  extra: string
  comment: string
}

export interface TableIndexInfo {
  indexName: string
  nonUnique: boolean
  columnName: string
  seqInIndex: number
  indexType: string
}

export interface TableStructure {
  database: string
  table: string
  columns: TableColumnInfo[]
  indexes: TableIndexInfo[]
  createDdl: string
}

export interface MysqlColumnMeta {
  name: string
  typeName: string
}

export interface MysqlQueryResult {
  columns: MysqlColumnMeta[]
  rows: (string | number | boolean | null)[][]
  affectedRows: number
  lastInsertId?: number | null
  totalCount?: number | null
  totalIsApprox?: boolean
  elapsedMs: number
  truncated: boolean
  hasMore?: boolean
  isResultSet: boolean
  requiresConfirm: boolean
  dangerReason?: string | null
  primaryKeys: string[]
}

export interface MysqlOpenTableLock {
  database: string
  table: string
  inUse: number
  nameLocked: number
}

export interface MysqlLockWaitItem {
  waitingThreadId: number
  waitingTrxId: string
  waitingQuery: string
  blockingThreadId: number
  blockingTrxId: string
  blockingQuery: string
  lockSchema: string
  lockTable: string
  indexName: string
  lockType: string
  lockMode: string
  lockData: string
  waitSeconds: number
}

export interface MysqlTrxItem {
  trxId: string
  trxState: string
  trxStarted: string
  durationSecs: number
  threadId: number
  db: string
  query: string
  tablesLocked: number
  rowsLocked: number
  rowsModified: number
}

export interface MysqlProcessItem {
  id: number
  user: string
  host: string
  db: string
  command: string
  timeSecs: number
  state: string
  info: string
  isLockWaiting: boolean
}

export interface MysqlLockSnapshot {
  database: string
  scopeAll: boolean
  serverVersion: string
  elapsedMs: number
  openTables: MysqlOpenTableLock[]
  lockWaits: MysqlLockWaitItem[]
  activeTrx: MysqlTrxItem[]
  processes: MysqlProcessItem[]
  warnings: string[]
}

export interface RedisDbInfo {
  db: number
  keys: number
}

export interface RedisKeySummary {
  key: string
  keyType: string
  ttl: number
}

export interface RedisScanResult {
  cursor: string
  finished: boolean
  keys: RedisKeySummary[]
  elapsedMs: number
}

export interface RedisHashEntry {
  field: string
  value: string
}

export interface RedisZSetEntry {
  member: string
  score: number
}

export interface RedisKeyDetail {
  key: string
  keyType: string
  ttl: number
  length: number
  truncated: boolean
  stringValue?: string | null
  hashEntries: RedisHashEntry[]
  listItems: string[]
  setMembers: string[]
  zsetEntries: RedisZSetEntry[]
  elapsedMs: number
}

export interface RedisCommandResult {
  output: string
  elapsedMs: number
  requiresConfirm: boolean
  dangerReason?: string | null
}

export interface HistoryItem {
  id: string
  connectionId: string
  connectionName: string
  dbType: DbType
  env: EnvType
  target: string
  command: string
  elapsedMs: number
  ok: boolean
  errorMessage?: string | null
  createdAt: string
}

export const ENV_LABELS: Record<EnvType, string> = {
  prod: '生产 PROD',
  staging: '预发 STG',
  test: '测试 TEST',
  dev: '开发 DEV',
  local: '本地 LOCAL',
}

export const ENV_SHORT_LABELS: Record<EnvType, string> = {
  prod: '生产',
  staging: '预发',
  test: '测试',
  dev: '开发',
  local: '本地',
}

export type InstallMode = 'portable' | 'installer'

export interface UpdateCheckResult {
  currentVersion: string
  latestVersion: string
  hasUpdate: boolean
  releaseName: string
  releaseNotes: string
  publishedAt?: string | null
  releaseUrl: string
  installMode: InstallMode
  assetName?: string | null
  assetSize?: number | null
  assetDownloadUrl?: string | null
  checksumUrl?: string | null
  canAutoUpdate: boolean
  autoUpdateBlockedReason?: string | null
}

export type UpdateStage =
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'applying'
  | 'restarting'
  | 'error'

export interface UpdateProgressEvent {
  stage: UpdateStage
  downloadedBytes: number
  totalBytes?: number | null
  percent?: number | null
  message: string
}

export interface UpdateApplyResult {
  version: string
  installMode: InstallMode
  restarting: boolean
}
