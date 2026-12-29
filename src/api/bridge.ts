import { invoke } from '@tauri-apps/api/core'
import type {
  ConnectionDto,
  ConnectionInput,
  ConnectionOrderEntry,
  HistoryItem,
  MysqlLockSnapshot,
  MysqlQueryResult,
  MysqlRoutineDetail,
  MysqlRoutineMeta,
  MysqlTableMeta,
  RedisCommandResult,
  RedisDbInfo,
  RedisKeyDetail,
  RedisScanResult,
  TableStructure,
  TestConnectionResult,
  UpdateApplyResult,
  UpdateCheckResult,
} from '../types/db'

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error('当前为浏览器预览模式，请通过 Tauri 桌面客户端执行真实数据库连接操作')
  }
  return invoke<T>(cmd, args)
}

export const api = {
  listConnections: () => call<ConnectionDto[]>('list_connections'),
  saveConnection: (input: ConnectionInput) => call<ConnectionDto>('save_connection', { input }),
  setConnectionReadOnly: (id: string, readOnly: boolean) =>
    call<ConnectionDto>('set_connection_read_only', { id, readOnly }),
  deleteConnection: (id: string) => call<void>('delete_connection', { id }),
  reorderConnections: (entries: ConnectionOrderEntry[]) =>
    call<ConnectionDto[]>('reorder_connections', { entries }),
  testConnection: (input: ConnectionInput) =>
    call<TestConnectionResult>('test_connection', { input }),
  reconnectConnection: (id: string) =>
    call<TestConnectionResult>('reconnect_connection', { id }),
  disconnectConnection: (id: string) => call<void>('disconnect_connection', { id }),

  listMysqlDatabases: (connId: string) =>
    call<string[]>('list_mysql_databases', { connId }),
  listMysqlTables: (connId: string, database: string) =>
    call<MysqlTableMeta[]>('list_mysql_tables', { connId, database }),
  listMysqlRoutines: (connId: string, database: string) =>
    call<MysqlRoutineMeta[]>('list_mysql_routines', { connId, database }),
  getMysqlRoutineDetail: (
    connId: string,
    database: string,
    name: string,
    routineType: string,
  ) =>
    call<MysqlRoutineDetail>('get_mysql_routine_detail', {
      connId,
      database,
      name,
      routineType,
    }),
  getTableStructure: (connId: string, database: string, table: string) =>
    call<TableStructure>('get_table_structure', { connId, database, table }),
  queryTableData: (params: {
    connId: string
    database: string
    table: string
    whereClause?: string
    orderBy?: string
    page: number
    pageSize: number
    isView?: boolean
    queryId?: string
    timeoutSecs?: number
  }) => call<MysqlQueryResult>('query_table_data', params),
  executeMysqlSql: (params: {
    connId: string
    database?: string
    sql: string
    forceDangerous: boolean
    maxRows?: number
    queryId?: string
  }) => call<MysqlQueryResult>('execute_mysql_sql', params),
  cancelMysqlQuery: (queryId: string) =>
    call<boolean>('cancel_mysql_query', { queryId }),
  countTableRows: (params: {
    connId: string
    database: string
    table: string
    whereClause?: string
  }) => call<number>('count_table_rows', params),
  listDatabaseColumns: (connId: string, database: string) =>
    call<Record<string, string[]>>('list_database_columns', { connId, database }),
  inspectMysqlLocks: (connId: string, database: string, scopeAll: boolean) =>
    call<MysqlLockSnapshot>('inspect_mysql_locks', { connId, database, scopeAll }),
  killMysqlSession: (
    connId: string,
    threadId: number,
    killConnection: boolean,
    database?: string,
  ) => call<void>('kill_mysql_session', { connId, threadId, killConnection, database }),

  listRedisDbs: (connId: string) => call<RedisDbInfo[]>('list_redis_dbs', { connId }),
  scanRedisKeys: (params: {
    connId: string
    db: number
    pattern: string
    cursor: string
    count: number
  }) => call<RedisScanResult>('scan_redis_keys', params),
  getRedisKeyDetail: (connId: string, db: number, key: string) =>
    call<RedisKeyDetail>('get_redis_key_detail', { connId, db, key }),
  setRedisString: (params: {
    connId: string
    db: number
    key: string
    value: string
    ttl?: number
    forceProd: boolean
  }) => call<void>('set_redis_string', params),
  createRedisKey: (params: {
    connId: string
    db: number
    key: string
    keyType: string
    value: string
    field?: string
    score?: number
    ttl?: number
    forceProd: boolean
  }) => call<void>('create_redis_key', params),
  updateRedisTTL: (params: {
    connId: string
    db: number
    key: string
    ttl: number
    forceProd: boolean
  }) => call<void>('update_redis_ttl', params),
  deleteRedisKeys: (params: {
    connId: string
    db: number
    keys: string[]
    forceProd: boolean
  }) => call<number>('delete_redis_keys', params),
  mutateRedisCollection: (params: {
    connId: string
    db: number
    key: string
    op: string
    arg1: string
    arg2?: string
    score?: number
    forceProd: boolean
  }) => call<void>('mutate_redis_collection', params),
  executeRedisCommand: (params: {
    connId: string
    db: number
    rawCommand: string
    forceDangerous: boolean
  }) => call<RedisCommandResult>('execute_redis_command', params),

  listHistory: (connectionId?: string) =>
    call<HistoryItem[]>('list_history', { connectionId }),
  clearHistory: () => call<void>('clear_history'),

  checkForUpdate: () => call<UpdateCheckResult>('check_for_update'),
  downloadAndApplyUpdate: (targetVersion?: string) =>
    call<UpdateApplyResult>('download_and_apply_update', { targetVersion }),
}
