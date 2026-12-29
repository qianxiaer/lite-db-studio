mod crypto;
mod models;
mod mysql_ops;
mod pool;
mod redis_ops;
mod safety;
mod storage;
mod updater;

pub use updater::maybe_run_internal_updater;

use models::{
    ConnectionDto, ConnectionInput, ConnectionOrderEntry, DbType, HistoryItem, MysqlLockSnapshot,
    MysqlQueryResult, MysqlRoutineDetail, MysqlRoutineMeta, MysqlTableMeta, RedisCommandResult,
    RedisDbInfo, RedisKeyDetail, RedisScanResult, TableStructure, TestConnectionResult,
};
use pool::AppState;
use std::collections::HashMap;
use storage::Storage;
use tauri::{AppHandle, State};
use updater::{UpdateApplyResult, UpdateCheckResult, UpdaterState};

fn err_str(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
async fn list_connections(state: State<'_, AppState>) -> Result<Vec<ConnectionDto>, String> {
    state.storage.list_connections().map_err(err_str)
}

#[tauri::command]
async fn save_connection(
    state: State<'_, AppState>,
    input: ConnectionInput,
) -> Result<ConnectionDto, String> {
    let saved = state.storage.save_connection(input).map_err(err_str)?;
    state.evict_connection(&saved.id).await;
    Ok(saved)
}

#[tauri::command]
async fn set_connection_read_only(
    state: State<'_, AppState>,
    id: String,
    read_only: bool,
) -> Result<ConnectionDto, String> {
    state.storage.set_read_only(&id, read_only).map_err(err_str)
}

#[tauri::command]
async fn delete_connection(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.evict_connection(&id).await;
    state.storage.delete_connection(&id).map_err(err_str)
}

#[tauri::command]
async fn reorder_connections(
    state: State<'_, AppState>,
    entries: Vec<ConnectionOrderEntry>,
) -> Result<Vec<ConnectionDto>, String> {
    state.storage.reorder_connections(entries).map_err(err_str)
}

#[tauri::command]
async fn reconnect_connection(state: State<'_, AppState>, id: String) -> Result<TestConnectionResult, String> {
    state.evict_connection(&id).await;
    let stored = state.storage.get_stored_connection(&id).map_err(err_str)?;
    let password = state.storage.decrypt_password(&stored).map_err(err_str)?;
    let input = ConnectionInput {
        id: Some(stored.id),
        name: stored.name,
        db_type: stored.db_type.clone(),
        env: stored.env,
        group: stored.group,
        host: stored.host,
        port: stored.port,
        username: stored.username,
        password: Some(password),
        keep_password: false,
        database: stored.database,
        redis_db: stored.redis_db,
        use_tls: stored.use_tls,
        tls_insecure: stored.tls_insecure,
        connect_timeout_secs: stored.connect_timeout_secs,
        read_only: stored.read_only,
    };
    match stored.db_type {
        DbType::Mysql => Ok(mysql_ops::test_mysql_connection(&state, input).await),
        DbType::Redis => Ok(redis_ops::test_redis_connection(&state, input).await),
    }
}

#[tauri::command]
async fn disconnect_connection(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.evict_connection(&id).await;
    Ok(())
}

#[tauri::command]
async fn test_connection(
    state: State<'_, AppState>,
    input: ConnectionInput,
) -> Result<TestConnectionResult, String> {
    match input.db_type {
        DbType::Mysql => Ok(mysql_ops::test_mysql_connection(&state, input).await),
        DbType::Redis => Ok(redis_ops::test_redis_connection(&state, input).await),
    }
}

#[tauri::command]
async fn list_mysql_databases(
    state: State<'_, AppState>,
    conn_id: String,
) -> Result<Vec<String>, String> {
    mysql_ops::list_mysql_databases(&state, &conn_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn list_mysql_tables(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
) -> Result<Vec<MysqlTableMeta>, String> {
    mysql_ops::list_mysql_tables(&state, &conn_id, &database)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn list_mysql_routines(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
) -> Result<Vec<MysqlRoutineMeta>, String> {
    mysql_ops::list_mysql_routines(&state, &conn_id, &database)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn get_mysql_routine_detail(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
    name: String,
    routine_type: String,
) -> Result<MysqlRoutineDetail, String> {
    mysql_ops::get_mysql_routine_detail(&state, &conn_id, &database, &name, &routine_type)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn get_table_structure(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
    table: String,
) -> Result<TableStructure, String> {
    mysql_ops::get_table_structure(&state, &conn_id, &database, &table)
        .await
        .map_err(err_str)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn query_table_data(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
    table: String,
    where_clause: Option<String>,
    order_by: Option<String>,
    page: u64,
    page_size: u64,
    is_view: Option<bool>,
    query_id: Option<String>,
    timeout_secs: Option<u64>,
) -> Result<MysqlQueryResult, String> {
    mysql_ops::query_table_data(
        &state,
        &conn_id,
        &database,
        &table,
        where_clause,
        order_by,
        page,
        page_size,
        is_view.unwrap_or(false),
        query_id,
        timeout_secs,
    )
    .await
    .map_err(err_str)
}

#[tauri::command]
async fn execute_mysql_sql(
    state: State<'_, AppState>,
    conn_id: String,
    database: Option<String>,
    sql: String,
    force_dangerous: bool,
    max_rows: Option<usize>,
    query_id: Option<String>,
) -> Result<MysqlQueryResult, String> {
    mysql_ops::execute_mysql_sql(
        &state,
        &conn_id,
        database,
        &sql,
        force_dangerous,
        max_rows,
        query_id,
    )
    .await
    .map_err(err_str)
}

#[tauri::command]
async fn cancel_mysql_query(state: State<'_, AppState>, query_id: String) -> Result<bool, String> {
    mysql_ops::cancel_mysql_query(&state, &query_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn count_table_rows(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
    table: String,
    where_clause: Option<String>,
) -> Result<u64, String> {
    mysql_ops::count_table_rows(&state, &conn_id, &database, &table, where_clause)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn list_database_columns(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
) -> Result<HashMap<String, Vec<String>>, String> {
    mysql_ops::list_database_columns(&state, &conn_id, &database)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn inspect_mysql_locks(
    state: State<'_, AppState>,
    conn_id: String,
    database: String,
    scope_all: bool,
) -> Result<MysqlLockSnapshot, String> {
    mysql_ops::inspect_mysql_locks(&state, &conn_id, &database, scope_all)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn kill_mysql_session(
    state: State<'_, AppState>,
    conn_id: String,
    thread_id: u64,
    kill_connection: bool,
    database: Option<String>,
) -> Result<(), String> {
    mysql_ops::kill_mysql_session(&state, &conn_id, thread_id, kill_connection, database)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn list_redis_dbs(
    state: State<'_, AppState>,
    conn_id: String,
) -> Result<Vec<RedisDbInfo>, String> {
    redis_ops::list_redis_dbs(&state, &conn_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn scan_redis_keys(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    pattern: String,
    cursor: String,
    count: u64,
) -> Result<RedisScanResult, String> {
    redis_ops::scan_redis_keys(&state, &conn_id, db, &pattern, &cursor, count)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn get_redis_key_detail(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    key: String,
) -> Result<RedisKeyDetail, String> {
    redis_ops::get_redis_key_detail(&state, &conn_id, db, &key)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn set_redis_string(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    key: String,
    value: String,
    ttl: Option<i64>,
    force_prod: bool,
) -> Result<(), String> {
    redis_ops::set_redis_string(&state, &conn_id, db, &key, &value, ttl, force_prod)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn create_redis_key(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    key: String,
    key_type: String,
    value: String,
    field: Option<String>,
    score: Option<f64>,
    ttl: Option<i64>,
    force_prod: bool,
) -> Result<(), String> {
    redis_ops::create_redis_key(
        &state,
        &conn_id,
        db,
        &key,
        &key_type,
        &value,
        field,
        score,
        ttl,
        force_prod,
    )
    .await
    .map_err(err_str)
}

#[tauri::command]
async fn update_redis_ttl(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    key: String,
    ttl: i64,
    force_prod: bool,
) -> Result<(), String> {
    redis_ops::update_redis_ttl(&state, &conn_id, db, &key, ttl, force_prod)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn delete_redis_keys(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    keys: Vec<String>,
    force_prod: bool,
) -> Result<u64, String> {
    redis_ops::delete_redis_keys(&state, &conn_id, db, keys, force_prod)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn mutate_redis_collection(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    key: String,
    op: String,
    arg1: String,
    arg2: Option<String>,
    score: Option<f64>,
    force_prod: bool,
) -> Result<(), String> {
    redis_ops::mutate_redis_collection(&state, &conn_id, db, &key, &op, &arg1, arg2, score, force_prod)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn execute_redis_command(
    state: State<'_, AppState>,
    conn_id: String,
    db: u8,
    raw_command: String,
    force_dangerous: bool,
) -> Result<RedisCommandResult, String> {
    redis_ops::execute_redis_command(&state, &conn_id, db, &raw_command, force_dangerous)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn list_history(
    state: State<'_, AppState>,
    connection_id: Option<String>,
) -> Result<Vec<HistoryItem>, String> {
    state
        .storage
        .list_history(connection_id.as_deref())
        .map_err(err_str)
}

#[tauri::command]
async fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    state.storage.clear_history().map_err(err_str)
}

#[tauri::command]
async fn check_for_update() -> Result<UpdateCheckResult, String> {
    updater::check_for_update().await.map_err(err_str)
}

#[tauri::command]
async fn download_and_apply_update(
    app: AppHandle,
    state: State<'_, UpdaterState>,
    target_version: Option<String>,
) -> Result<UpdateApplyResult, String> {
    updater::download_and_apply_update(&app, &state, target_version)
        .await
        .map_err(err_str)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    updater::spawn_startup_cleanup();
    let storage = Storage::init_default().expect("初始化本地配置存储失败");
    let app_state = AppState::new(storage);

    tauri::Builder::default()
        .manage(app_state)
        .manage(UpdaterState::default())
        .invoke_handler(tauri::generate_handler![
            list_connections,
            save_connection,
            set_connection_read_only,
            delete_connection,
            reorder_connections,
            reconnect_connection,
            disconnect_connection,
            test_connection,
            list_mysql_databases,
            list_mysql_tables,
            list_mysql_routines,
            get_mysql_routine_detail,
            get_table_structure,
            query_table_data,
            execute_mysql_sql,
            cancel_mysql_query,
            count_table_rows,
            list_database_columns,
            inspect_mysql_locks,
            kill_mysql_session,
            list_redis_dbs,
            scan_redis_keys,
            get_redis_key_detail,
            set_redis_string,
            create_redis_key,
            update_redis_ttl,
            delete_redis_keys,
            mutate_redis_collection,
            execute_redis_command,
            list_history,
            clear_history,
            check_for_update,
            download_and_apply_update,
        ])
        .run(tauri::generate_context!())
        .expect("启动 LiteDB Studio 失败");
}

#[cfg(test)]
mod tests {
    #[test]
    fn rustls_default_provider_initializes_without_panic() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let _ = rustls::ClientConfig::builder();
    }
}
