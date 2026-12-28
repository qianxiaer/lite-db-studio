use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DbType {
    Mysql,
    Redis,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EnvType {
    Local,
    Dev,
    Test,
    Staging,
    Prod,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SqlRiskLevel {
    Safe,
    ReadOnlyBlocked,
    Dangerous,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInput {
    pub id: Option<String>,
    pub name: String,
    pub db_type: DbType,
    pub env: EnvType,
    #[serde(default)]
    pub group: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    pub password: Option<String>,
    #[serde(default)]
    pub keep_password: bool,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub redis_db: u8,
    #[serde(default)]
    pub use_tls: bool,
    #[serde(default)]
    pub tls_insecure: bool,
    #[serde(default = "default_timeout_secs")]
    pub connect_timeout_secs: u64,
    #[serde(default)]
    pub read_only: bool,
}

fn default_timeout_secs() -> u64 {
    8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionOrderEntry {
    pub id: String,
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredConnection {
    pub id: String,
    pub name: String,
    pub db_type: DbType,
    pub env: EnvType,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub encrypted_password: Option<String>,
    pub database: String,
    pub redis_db: u8,
    pub use_tls: bool,
    pub tls_insecure: bool,
    pub connect_timeout_secs: u64,
    pub read_only: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDto {
    pub id: String,
    pub name: String,
    pub db_type: DbType,
    pub env: EnvType,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub has_password: bool,
    pub database: String,
    pub redis_db: u8,
    pub use_tls: bool,
    pub tls_insecure: bool,
    pub connect_timeout_secs: u64,
    pub read_only: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&StoredConnection> for ConnectionDto {
    fn from(c: &StoredConnection) -> Self {
        Self {
            id: c.id.clone(),
            name: c.name.clone(),
            db_type: c.db_type.clone(),
            env: c.env.clone(),
            group: c.group.clone(),
            host: c.host.clone(),
            port: c.port,
            username: c.username.clone(),
            has_password: c.encrypted_password.as_ref().is_some_and(|p| !p.is_empty()),
            database: c.database.clone(),
            redis_db: c.redis_db,
            use_tls: c.use_tls,
            tls_insecure: c.tls_insecure,
            connect_timeout_secs: c.connect_timeout_secs,
            read_only: c.read_only,
            created_at: c.created_at.clone(),
            updated_at: c.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub server_version: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlTableMeta {
    pub name: String,
    pub table_type: String,
    pub rows_approx: Option<u64>,
    pub data_length: Option<u64>,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlRoutineMeta {
    pub name: String,
    pub routine_type: String,
    pub definer: String,
    pub comment: String,
    pub modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlRoutineDetail {
    pub database: String,
    pub name: String,
    pub routine_type: String,
    pub definer: String,
    pub comment: String,
    pub modified: String,
    pub create_sql: String,
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableColumnInfo {
    pub name: String,
    pub column_type: String,
    pub nullable: bool,
    pub key: String,
    pub default_value: Option<String>,
    pub extra: String,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableIndexInfo {
    pub index_name: String,
    pub non_unique: bool,
    pub column_name: String,
    pub seq_in_index: u64,
    pub index_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableStructure {
    pub database: String,
    pub table: String,
    pub columns: Vec<TableColumnInfo>,
    pub indexes: Vec<TableIndexInfo>,
    pub create_ddl: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlColumnMeta {
    pub name: String,
    pub type_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlQueryResult {
    pub columns: Vec<MysqlColumnMeta>,
    pub rows: Vec<Vec<Value>>,
    pub affected_rows: u64,
    pub last_insert_id: Option<u64>,
    pub total_count: Option<u64>,
    #[serde(default)]
    pub total_is_approx: bool,
    pub elapsed_ms: u64,
    pub truncated: bool,
    #[serde(default)]
    pub has_more: bool,
    pub is_result_set: bool,
    pub requires_confirm: bool,
    pub danger_reason: Option<String>,
    pub primary_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlOpenTableLock {
    pub database: String,
    pub table: String,
    pub in_use: u64,
    pub name_locked: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlLockWaitItem {
    pub waiting_thread_id: u64,
    pub waiting_trx_id: String,
    pub waiting_query: String,
    pub blocking_thread_id: u64,
    pub blocking_trx_id: String,
    pub blocking_query: String,
    pub lock_schema: String,
    pub lock_table: String,
    pub index_name: String,
    pub lock_type: String,
    pub lock_mode: String,
    pub lock_data: String,
    pub wait_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlTrxItem {
    pub trx_id: String,
    pub trx_state: String,
    pub trx_started: String,
    pub duration_secs: i64,
    pub thread_id: u64,
    pub db: String,
    pub query: String,
    pub tables_locked: u64,
    pub rows_locked: u64,
    pub rows_modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlProcessItem {
    pub id: u64,
    pub user: String,
    pub host: String,
    pub db: String,
    pub command: String,
    pub time_secs: i64,
    pub state: String,
    pub info: String,
    pub is_lock_waiting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MysqlLockSnapshot {
    pub database: String,
    pub scope_all: bool,
    pub server_version: String,
    pub elapsed_ms: u64,
    pub open_tables: Vec<MysqlOpenTableLock>,
    pub lock_waits: Vec<MysqlLockWaitItem>,
    pub active_trx: Vec<MysqlTrxItem>,
    pub processes: Vec<MysqlProcessItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisDbInfo {
    pub db: u8,
    pub keys: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisKeySummary {
    pub key: String,
    pub key_type: String,
    pub ttl: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScanResult {
    pub cursor: String,
    pub finished: bool,
    pub keys: Vec<RedisKeySummary>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisHashEntry {
    pub field: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisZSetEntry {
    pub member: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisKeyDetail {
    pub key: String,
    pub key_type: String,
    pub ttl: i64,
    pub length: usize,
    pub truncated: bool,
    pub string_value: Option<String>,
    pub hash_entries: Vec<RedisHashEntry>,
    pub list_items: Vec<String>,
    pub set_members: Vec<String>,
    pub zset_entries: Vec<RedisZSetEntry>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisCommandResult {
    pub output: String,
    pub elapsed_ms: u64,
    pub requires_confirm: bool,
    pub danger_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: String,
    pub connection_id: String,
    pub connection_name: String,
    pub db_type: DbType,
    pub env: EnvType,
    pub target: String,
    pub command: String,
    pub elapsed_ms: u64,
    pub ok: bool,
    pub error_message: Option<String>,
    pub created_at: String,
}
