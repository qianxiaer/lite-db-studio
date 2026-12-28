use crate::models::{
    ConnectionInput, DbType, HistoryItem, MysqlColumnMeta, MysqlLockSnapshot, MysqlLockWaitItem,
    MysqlOpenTableLock, MysqlProcessItem, MysqlQueryResult, MysqlRoutineDetail, MysqlRoutineMeta,
    MysqlTableMeta, MysqlTrxItem, SqlRiskLevel, TableColumnInfo, TableIndexInfo, TableStructure,
    TestConnectionResult,
};
use crate::pool::AppState;
use crate::safety::{analyze_sql, audit_table_clause};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use futures_util::StreamExt;
use mysql_async::prelude::*;
use mysql_async::{Column, Conn, Row, Value as MyValue};
use serde_json::{Number, Value as JsonValue};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const JS_MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
const JS_MAX_SAFE_UINT: u64 = 9_007_199_254_740_991;

pub fn quote_ident(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

pub fn quote_sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

pub fn normalize_routine_type(routine_type: &str) -> Result<&'static str> {
    if routine_type.eq_ignore_ascii_case("PROCEDURE") {
        Ok("PROCEDURE")
    } else if routine_type.eq_ignore_ascii_case("FUNCTION") {
        Ok("FUNCTION")
    } else {
        Err(anyhow!("不支持的存储过程/函数类型: {routine_type}"))
    }
}

pub fn build_table_data_sql(
    database: &str,
    table: &str,
    filter_sql: &str,
    order_sql: &str,
    offset: u64,
    fetch_limit: u64,
    max_execution_ms: u64,
) -> String {
    let full_table = format!("{}.{}", quote_ident(database), quote_ident(table));
    format!(
        "SELECT /*+ MAX_EXECUTION_TIME({max_execution_ms}) */ * FROM {full_table}{filter_sql}{order_sql} LIMIT {offset}, {fetch_limit}"
    )
}

fn myvalue_to_string(val: MyValue) -> Option<String> {
    match val {
        MyValue::NULL => None,
        MyValue::Bytes(bytes) => Some(match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(err) => String::from_utf8_lossy(&err.into_bytes()).into_owned(),
        }),
        MyValue::Int(i) => Some(i.to_string()),
        MyValue::UInt(u) => Some(u.to_string()),
        MyValue::Float(f) => Some(f.to_string()),
        MyValue::Double(d) => Some(d.to_string()),
        MyValue::Date(y, m, d, hh, mm, ss, us) => {
            if hh == 0 && mm == 0 && ss == 0 && us == 0 {
                Some(format!("{y:04}-{m:02}-{d:02}"))
            } else if us == 0 {
                Some(format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}"))
            } else {
                Some(format!(
                    "{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}.{us:06}"
                ))
            }
        }
        MyValue::Time(is_neg, days, hours, minutes, seconds, micros) => {
            let sign = if is_neg { "-" } else { "" };
            let total_hours = days * 24 + hours as u32;
            if micros == 0 {
                Some(format!("{sign}{total_hours:02}:{minutes:02}:{seconds:02}"))
            } else {
                Some(format!(
                    "{sign}{total_hours:02}:{minutes:02}:{seconds:02}.{micros:06}"
                ))
            }
        }
    }
}

fn row_cell_str(row: &mut Row, idx: usize) -> Option<String> {
    row.take::<MyValue, _>(idx).and_then(myvalue_to_string)
}

fn mysql_val_to_json(val: MyValue) -> JsonValue {
    match val {
        MyValue::NULL => JsonValue::Null,
        MyValue::Int(i) => {
            if (-JS_MAX_SAFE_INT..=JS_MAX_SAFE_INT).contains(&i) {
                JsonValue::Number(Number::from(i))
            } else {
                // 超出 JS Number 安全精度（如雪花 ID），以字符串保留完整精度
                JsonValue::String(i.to_string())
            }
        }
        MyValue::UInt(u) => {
            if u <= JS_MAX_SAFE_UINT {
                JsonValue::Number(Number::from(u))
            } else {
                JsonValue::String(u.to_string())
            }
        }
        MyValue::Float(f) => Number::from_f64(f as f64)
            .map(JsonValue::Number)
            .unwrap_or_else(|| JsonValue::String(f.to_string())),
        MyValue::Double(d) => Number::from_f64(d)
            .map(JsonValue::Number)
            .unwrap_or_else(|| JsonValue::String(d.to_string())),
        MyValue::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(s) => JsonValue::String(s),
            Err(err) => {
                let raw = err.into_bytes();
                let preview: String = raw
                    .iter()
                    .take(24)
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let suffix = if raw.len() > 24 { "..." } else { "" };
                JsonValue::String(format!("[BLOB {} bytes] 0x{}{}", raw.len(), preview, suffix))
            }
        },
        MyValue::Date(year, month, day, hour, minute, second, micros) => {
            if hour == 0 && minute == 0 && second == 0 && micros == 0 {
                JsonValue::String(format!("{year:04}-{month:02}-{day:02}"))
            } else if micros == 0 {
                JsonValue::String(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
                ))
            } else {
                JsonValue::String(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{micros:06}"
                ))
            }
        }
        MyValue::Time(is_neg, days, hours, minutes, seconds, micros) => {
            let sign = if is_neg { "-" } else { "" };
            let total_hours = days * 24 + hours as u32;
            if micros == 0 {
                JsonValue::String(format!("{sign}{total_hours:02}:{minutes:02}:{seconds:02}"))
            } else {
                JsonValue::String(format!(
                    "{sign}{total_hours:02}:{minutes:02}:{seconds:02}.{micros:06}"
                ))
            }
        }
    }
}

fn col_type_label(col: &Column) -> String {
    format!("{:?}", col.column_type())
}

pub async fn test_mysql_connection(state: &AppState, input: ConnectionInput) -> TestConnectionResult {
    let start = Instant::now();
    let password = match state.resolve_input_password(&input) {
        Ok(p) => p,
        Err(e) => {
            return TestConnectionResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                server_version: None,
                message: e.to_string(),
            }
        }
    };

    let opts = AppState::build_mysql_opts(
        input.host.trim(),
        input.port,
        input.username.trim(),
        &password,
        input.database.trim(),
        input.use_tls,
        input.tls_insecure,
        input.connect_timeout_secs,
    );

    let timeout = Duration::from_secs(input.connect_timeout_secs.clamp(2, 60));
    let fut = async {
        let mut conn = Conn::new(opts).await.context("建立 MySQL 连接失败")?;
        let ver: Option<String> = conn.query_first("SELECT VERSION()").await?;
        let _ = conn.disconnect().await;
        Ok::<Option<String>, anyhow::Error>(ver)
    };

    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(ver)) => TestConnectionResult {
            ok: true,
            latency_ms: start.elapsed().as_millis() as u64,
            server_version: ver.clone(),
            message: format!(
                "连接成功（MySQL {}）",
                ver.unwrap_or_else(|| "未知版本".into())
            ),
        },
        Ok(Err(e)) => TestConnectionResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            server_version: None,
            message: format!("{e:#}"),
        },
        Err(_) => TestConnectionResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            server_version: None,
            message: format!("连接超时（{} 秒），请检查 VPN 或端口可达性", timeout.as_secs()),
        },
    }
}

pub async fn list_mysql_databases(state: &AppState, conn_id: &str) -> Result<Vec<String>> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 5);
    let dbs: Vec<String> = tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let rows: Vec<String> = conn.query("SHOW DATABASES").await?;
        Ok::<Vec<String>, anyhow::Error>(rows)
    })
    .await
    .map_err(|_| anyhow!("获取数据库列表超时"))??;
    Ok(dbs)
}

pub async fn list_mysql_tables(
    state: &AppState,
    conn_id: &str,
    database: &str,
) -> Result<Vec<MysqlTableMeta>> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 15);
    let db = database.to_string();

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let info_sql = format!(
            "SELECT TABLE_NAME, TABLE_TYPE, IFNULL(TABLE_COMMENT, '') \
             FROM information_schema.TABLES WHERE TABLE_SCHEMA = {} ORDER BY TABLE_NAME ASC",
            quote_sql_str(&db)
        );

        let mut list: Vec<MysqlTableMeta> = Vec::new();
        if let Ok(rows) = conn.query::<Row, _>(&info_sql).await {
            for mut row in rows {
                let name = row_cell_str(&mut row, 0).unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let table_type = row_cell_str(&mut row, 1).unwrap_or_else(|| "BASE TABLE".into());
                let comment = row_cell_str(&mut row, 2).unwrap_or_default();
                list.push(MysqlTableMeta {
                    name,
                    table_type,
                    rows_approx: None,
                    data_length: None,
                    comment,
                });
            }
        }

        // 若 information_schema 失败或返回空，自动降级为 SHOW FULL TABLES / SHOW TABLES
        if list.is_empty() {
            let full_sql = format!("SHOW FULL TABLES FROM {}", quote_ident(&db));
            match conn.query::<Row, _>(&full_sql).await {
                Ok(rows) => {
                    for mut row in rows {
                        let name = row_cell_str(&mut row, 0).unwrap_or_default();
                        if name.is_empty() {
                            continue;
                        }
                        let table_type =
                            row_cell_str(&mut row, 1).unwrap_or_else(|| "BASE TABLE".into());
                        list.push(MysqlTableMeta {
                            name,
                            table_type,
                            rows_approx: None,
                            data_length: None,
                            comment: String::new(),
                        });
                    }
                }
                Err(_) => {
                    let simple_sql = format!("SHOW TABLES FROM {}", quote_ident(&db));
                    let rows: Vec<Row> = conn.query(&simple_sql).await.context("读取数据表列表失败")?;
                    for mut row in rows {
                        let name = row_cell_str(&mut row, 0).unwrap_or_default();
                        if name.is_empty() {
                            continue;
                        }
                        list.push(MysqlTableMeta {
                            name,
                            table_type: "BASE TABLE".into(),
                            rows_approx: None,
                            data_length: None,
                            comment: String::new(),
                        });
                    }
                }
            }
        }

        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    })
    .await
    .map_err(|_| anyhow!("读取数据表列表超时"))?
}

pub async fn list_mysql_routines(
    state: &AppState,
    conn_id: &str,
    database: &str,
) -> Result<Vec<MysqlRoutineMeta>> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 15);
    let db = database.to_string();

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let info_sql = format!(
            "SELECT ROUTINE_NAME, ROUTINE_TYPE, IFNULL(DEFINER, ''), \
             IFNULL(ROUTINE_COMMENT, ''), IFNULL(LAST_ALTERED, '') \
             FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = {} \
             ORDER BY ROUTINE_TYPE ASC, ROUTINE_NAME ASC",
            quote_sql_str(&db)
        );

        let mut list: Vec<MysqlRoutineMeta> = Vec::new();
        match conn.query::<Row, _>(&info_sql).await {
            Ok(rows) => {
                for mut row in rows {
                    let name = row_cell_str(&mut row, 0).unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let routine_type = row_cell_str(&mut row, 1)
                        .unwrap_or_else(|| "PROCEDURE".into())
                        .to_ascii_uppercase();
                    let definer = row_cell_str(&mut row, 2).unwrap_or_default();
                    let comment = row_cell_str(&mut row, 3).unwrap_or_default();
                    let modified = row_cell_str(&mut row, 4).unwrap_or_default();
                    list.push(MysqlRoutineMeta {
                        name,
                        routine_type,
                        definer,
                        comment,
                        modified,
                    });
                }
            }
            Err(_) => {
                // information_schema.ROUTINES 失败时降级使用 SHOW PROCEDURE/FUNCTION STATUS
                for (stmt, fallback_type) in [
                    (format!("SHOW PROCEDURE STATUS WHERE Db = {}", quote_sql_str(&db)), "PROCEDURE"),
                    (format!("SHOW FUNCTION STATUS WHERE Db = {}", quote_sql_str(&db)), "FUNCTION"),
                ] {
                    if let Ok(rows) = conn.query::<Row, _>(&stmt).await {
                        for mut row in rows {
                            // SHOW PROCEDURE/FUNCTION STATUS: Db(0), Name(1), Type(2), Definer(3), Modified(4), Created(5), Security_type(6), Comment(7)
                            let name = row_cell_str(&mut row, 1).unwrap_or_default();
                            if name.is_empty() {
                                continue;
                            }
                            let routine_type = row_cell_str(&mut row, 2)
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| fallback_type.into())
                                .to_ascii_uppercase();
                            let definer = row_cell_str(&mut row, 3).unwrap_or_default();
                            let modified = row_cell_str(&mut row, 4).unwrap_or_default();
                            let comment = row_cell_str(&mut row, 7).unwrap_or_default();
                            list.push(MysqlRoutineMeta {
                                name,
                                routine_type,
                                definer,
                                comment,
                                modified,
                            });
                        }
                    }
                }
            }
        }

        list.sort_by(|a, b| a.routine_type.cmp(&b.routine_type).then_with(|| a.name.cmp(&b.name)));
        Ok(list)
    })
    .await
    .map_err(|_| anyhow!("读取存储过程列表超时"))?
}

pub async fn get_mysql_routine_detail(
    state: &AppState,
    conn_id: &str,
    database: &str,
    name: &str,
    routine_type: &str,
) -> Result<MysqlRoutineDetail> {
    let rt_kind = normalize_routine_type(routine_type)?;
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 15);

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let meta_sql = format!(
            "SELECT IFNULL(DEFINER, ''), IFNULL(ROUTINE_COMMENT, ''), IFNULL(LAST_ALTERED, ''), ROUTINE_DEFINITION \
             FROM information_schema.ROUTINES \
             WHERE ROUTINE_SCHEMA = {} AND ROUTINE_NAME = {} AND ROUTINE_TYPE = {} \
             LIMIT 1",
            quote_sql_str(database),
            quote_sql_str(name),
            quote_sql_str(rt_kind),
        );

        let mut definer = String::new();
        let mut comment = String::new();
        let mut modified = String::new();
        let mut fallback_def: Option<String> = None;

        if let Ok(Some(mut meta_row)) = conn.query_first::<Row, _>(&meta_sql).await {
            definer = row_cell_str(&mut meta_row, 0).unwrap_or_default();
            comment = row_cell_str(&mut meta_row, 1).unwrap_or_default();
            modified = row_cell_str(&mut meta_row, 2).unwrap_or_default();
            fallback_def = row_cell_str(&mut meta_row, 3).filter(|s| !s.trim().is_empty());
        }

        let show_sql = format!(
            "SHOW CREATE {rt_kind} {}.{}",
            quote_ident(database),
            quote_ident(name)
        );
        let mut create_sql = String::new();
        let mut partial = false;

        if let Ok(Some(mut row)) = conn.query_first::<Row, _>(&show_sql).await {
            // SHOW CREATE PROCEDURE/FUNCTION: Procedure/Function(0), sql_mode(1), Create Procedure/Function(2)
            if let Some(ddl) = row_cell_str(&mut row, 2).filter(|s| !s.trim().is_empty()) {
                create_sql = ddl;
            }
        }

        if create_sql.is_empty() {
            partial = true;
            if let Some(def) = fallback_def {
                create_sql = def;
            }
        }

        Ok(MysqlRoutineDetail {
            database: database.to_string(),
            name: name.to_string(),
            routine_type: rt_kind.to_string(),
            definer,
            comment,
            modified,
            create_sql,
            partial,
        })
    })
    .await
    .map_err(|_| anyhow!("读取存储过程源码超时"))?
}

pub async fn get_table_structure(
    state: &AppState,
    conn_id: &str,
    database: &str,
    table: &str,
) -> Result<TableStructure> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 5);

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let db_lit = quote_sql_str(database);
        let tbl_lit = quote_sql_str(table);

        let col_sql = format!(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, IFNULL(COLUMN_KEY, ''), \
             COLUMN_DEFAULT, IFNULL(EXTRA, ''), IFNULL(COLUMN_COMMENT, '') \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = {db_lit} AND TABLE_NAME = {tbl_lit} \
             ORDER BY ORDINAL_POSITION ASC"
        );

        let mut columns: Vec<TableColumnInfo> = Vec::new();
        if let Ok(col_rows) = conn.query::<Row, _>(&col_sql).await {
            for mut r in col_rows {
                let name = row_cell_str(&mut r, 0).unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let nullable_str = row_cell_str(&mut r, 2).unwrap_or_default();
                columns.push(TableColumnInfo {
                    name,
                    column_type: row_cell_str(&mut r, 1).unwrap_or_default(),
                    nullable: nullable_str.eq_ignore_ascii_case("YES"),
                    key: row_cell_str(&mut r, 3).unwrap_or_default(),
                    default_value: row_cell_str(&mut r, 4),
                    extra: row_cell_str(&mut r, 5).unwrap_or_default(),
                    comment: row_cell_str(&mut r, 6).unwrap_or_default(),
                });
            }
        }

        // 若 information_schema.COLUMNS 查询失败或返回空，降级 SHOW FULL COLUMNS
        if columns.is_empty() {
            let show_cols_sql = format!(
                "SHOW FULL COLUMNS FROM {}.{}",
                quote_ident(database),
                quote_ident(table)
            );
            if let Ok(rows) = conn.query::<Row, _>(&show_cols_sql).await {
                for mut r in rows {
                    // SHOW FULL COLUMNS: Field(0), Type(1), Collation(2), Null(3), Key(4), Default(5), Extra(6), Privileges(7), Comment(8)
                    let name = row_cell_str(&mut r, 0).unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let nullable_str = row_cell_str(&mut r, 3).unwrap_or_default();
                    columns.push(TableColumnInfo {
                        name,
                        column_type: row_cell_str(&mut r, 1).unwrap_or_default(),
                        nullable: nullable_str.eq_ignore_ascii_case("YES"),
                        key: row_cell_str(&mut r, 4).unwrap_or_default(),
                        default_value: row_cell_str(&mut r, 5),
                        extra: row_cell_str(&mut r, 6).unwrap_or_default(),
                        comment: row_cell_str(&mut r, 8).unwrap_or_default(),
                    });
                }
            }
        }

        let idx_sql = format!(
            "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME, SEQ_IN_INDEX, IFNULL(INDEX_TYPE, '') \
             FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = {db_lit} AND TABLE_NAME = {tbl_lit} \
             ORDER BY INDEX_NAME ASC, SEQ_IN_INDEX ASC"
        );
        let idx_rows: Vec<Row> = conn.query(&idx_sql).await.unwrap_or_default();

        let indexes = idx_rows
            .into_iter()
            .map(|mut r| {
                let non_unique_num: i64 = r.get(1).unwrap_or(1);
                TableIndexInfo {
                    index_name: row_cell_str(&mut r, 0).unwrap_or_default(),
                    non_unique: non_unique_num != 0,
                    column_name: row_cell_str(&mut r, 2).unwrap_or_default(),
                    seq_in_index: r.get(3).unwrap_or(1),
                    index_type: row_cell_str(&mut r, 4).unwrap_or_default(),
                }
            })
            .collect();

        let show_sql = format!(
            "SHOW CREATE TABLE {}.{}",
            quote_ident(database),
            quote_ident(table)
        );
        let ddl_row: Option<Row> = conn.query_first(show_sql).await?;
        let create_ddl = ddl_row
            .and_then(|mut r| row_cell_str(&mut r, 1))
            .unwrap_or_default();

        Ok(TableStructure {
            database: database.to_string(),
            table: table.to_string(),
            columns,
            indexes,
            create_ddl,
        })
    })
    .await
    .map_err(|_| anyhow!("读取表结构超时"))?
}

async fn fetch_primary_keys(conn: &mut Conn, database: &str, table: &str) -> Vec<String> {
    let sql = format!(
        "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
         WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} AND CONSTRAINT_NAME = 'PRIMARY' \
         ORDER BY ORDINAL_POSITION ASC",
        quote_sql_str(database),
        quote_sql_str(table)
    );
    let rows: Result<Vec<Row>, _> = conn.query(&sql).await;
    match rows {
        Ok(list) => list
            .into_iter()
            .filter_map(|mut r| row_cell_str(&mut r, 0))
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn query_table_data(
    state: &AppState,
    conn_id: &str,
    database: &str,
    table: &str,
    where_clause: Option<String>,
    order_by: Option<String>,
    page: u64,
    page_size: u64,
    is_view: bool,
    query_id: Option<String>,
    timeout_secs: Option<u64>,
) -> Result<MysqlQueryResult> {
    let start = Instant::now();
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let page = page.max(1);
    let page_size = page_size.clamp(1, 1000);
    let offset = (page - 1) * page_size;
    let fetch_limit = page_size + 1;

    let mut filter_sql = String::new();
    let mut has_where = false;
    if let Some(w) = where_clause.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if w.contains(';') {
            return Err(anyhow!("WHERE 条件不允许包含分号 `;`"));
        }
        has_where = true;
        filter_sql.push_str(" WHERE ");
        filter_sql.push_str(w);
    }

    let mut order_sql = String::new();
    if let Some(o) = order_by.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if o.contains(';') {
            return Err(anyhow!("ORDER BY 子句不允许包含分号 `;`"));
        }
        order_sql.push_str(" ORDER BY ");
        order_sql.push_str(o);
    }

    let effective_timeout_secs = match timeout_secs {
        Some(t) => t.clamp(3, 180),
        None if is_view => 15,
        None => stored.connect_timeout_secs.clamp(2, 60) + 15,
    };
    let timeout = Duration::from_secs(effective_timeout_secs);
    let max_exec_ms = timeout.as_millis() as u64;

    let data_sql = build_table_data_sql(
        database,
        table,
        &filter_sql,
        &order_sql,
        offset,
        fetch_limit,
        max_exec_ms,
    );
    let clause_audit = audit_table_clause(&data_sql, &stored.env);
    if clause_audit.level != SqlRiskLevel::Safe {
        return Err(anyhow!(
            clause_audit
                .reason
                .unwrap_or_else(|| "筛选或排序子句包含不安全语法".into())
        ));
    }

    let full_table = format!("{}.{}", quote_ident(database), quote_ident(table));
    let count_sql = format!("SELECT COUNT(*) FROM {full_table}{filter_sql}");
    let running_tid = Arc::new(AtomicU32::new(0));
    let running_tid_inner = Arc::clone(&running_tid);

    let exec_res = tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let tid = conn.id();
        running_tid_inner.store(tid, Ordering::Relaxed);
        if let Some(ref qid) = query_id {
            state
                .register_mysql_query(qid.clone(), conn_id.to_string(), tid)
                .await;
        }

        let primary_keys = if is_view {
            Vec::new()
        } else {
            fetch_primary_keys(&mut conn, database, table).await
        };

        let mut result = conn.query_iter(&data_sql).await.context("执行表分页查询失败")?;
        let col_metas: Vec<MysqlColumnMeta> = result
            .columns_ref()
            .iter()
            .map(|c| MysqlColumnMeta {
                name: c.name_str().into_owned(),
                type_name: col_type_label(c),
            })
            .collect();

        let mut rows = Vec::with_capacity(page_size as usize);
        let mut has_more = false;
        if let Some(mut stream) = result.stream::<Row>().await? {
            while let Some(row_res) = stream.next().await {
                let mut row = row_res?;
                if rows.len() >= page_size as usize {
                    has_more = true;
                    continue;
                }
                let mut cells = Vec::with_capacity(col_metas.len());
                for i in 0..col_metas.len() {
                    let val = row.take::<MyValue, _>(i).unwrap_or(MyValue::NULL);
                    cells.push(mysql_val_to_json(val));
                }
                rows.push(cells);
            }
        }
        drop(result);

        let (total_count, total_is_approx) = if is_view {
            // 视图不查 TABLE_ROWS，也不自动跑第二次 SELECT COUNT(*)
            (None, false)
        } else if has_where {
            if page == 1 && !has_more {
                (Some(rows.len() as u64), false)
            } else {
                (conn.query_first(&count_sql).await.ok().flatten(), false)
            }
        } else {
            let approx_sql = format!(
                "SELECT TABLE_ROWS FROM information_schema.TABLES WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {}",
                quote_sql_str(database),
                quote_sql_str(table)
            );
            let approx: Option<u64> = conn.query_first(&approx_sql).await.ok().flatten();
            (approx, approx.is_some())
        };

        Ok::<MysqlQueryResult, anyhow::Error>(MysqlQueryResult {
            columns: col_metas,
            rows,
            affected_rows: 0,
            last_insert_id: None,
            total_count,
            total_is_approx,
            elapsed_ms: start.elapsed().as_millis() as u64,
            truncated: false,
            has_more,
            is_result_set: true,
            requires_confirm: false,
            danger_reason: None,
            primary_keys,
        })
    })
    .await;

    if let Some(ref qid) = query_id {
        state.unregister_mysql_query(qid).await;
    }

    match exec_res {
        Ok(inner) => inner,
        Err(_) => {
            // 超时后主动发送 KILL QUERY 防止生产/测试库继续挂起慢查询
            let tid = running_tid.load(Ordering::Relaxed);
            if tid != 0 {
                if let Ok(Ok(mut ctrl)) =
                    tokio::time::timeout(Duration::from_secs(3), pool.get_conn()).await
                {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        ctrl.query_drop(format!("KILL QUERY {tid}")),
                    )
                    .await;
                }
            }
            if is_view {
                Err(anyhow!(
                    "查询视图数据超时（{} 秒，已尝试终止服务端查询）。复杂视图建议先点击「查看视图定义 SQL」，补充 WHERE 过滤条件或放宽超时后重试。",
                    effective_timeout_secs
                ))
            } else {
                Err(anyhow!(
                    "查询表数据超时（{} 秒，已尝试终止服务端查询）",
                    effective_timeout_secs
                ))
            }
        }
    }
}

pub async fn count_table_rows(
    state: &AppState,
    conn_id: &str,
    database: &str,
    table: &str,
    where_clause: Option<String>,
) -> Result<u64> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let mut filter_sql = String::new();
    if let Some(w) = where_clause.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if w.contains(';') {
            return Err(anyhow!("WHERE 条件不允许包含分号 `;`"));
        }
        filter_sql.push_str(" WHERE ");
        filter_sql.push_str(w);
    }
    let full_table = format!("{}.{}", quote_ident(database), quote_ident(table));
    let count_sql = format!("SELECT COUNT(*) FROM {full_table}{filter_sql}");
    let clause_audit = audit_table_clause(&count_sql, &stored.env);
    if clause_audit.level != SqlRiskLevel::Safe {
        return Err(anyhow!(
            clause_audit
                .reason
                .unwrap_or_else(|| "WHERE 子句包含不安全语法".into())
        ));
    }

    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 30);
    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let count: u64 = conn
            .query_first(&count_sql)
            .await
            .context("统计精确行数失败")?
            .unwrap_or(0);
        Ok(count)
    })
    .await
    .map_err(|_| anyhow!("统计精确行数超时"))?
}

pub async fn list_database_columns(
    state: &AppState,
    conn_id: &str,
    database: &str,
) -> Result<HashMap<String, Vec<String>>> {
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 5);
    let db = database.to_string();

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let sql = format!(
            "SELECT TABLE_NAME, COLUMN_NAME FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = {} ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC",
            quote_sql_str(&db)
        );
        let rows: Vec<Row> = conn.query(&sql).await?;

        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for mut row in rows {
            if let (Some(tbl), Some(col)) = (row_cell_str(&mut row, 0), row_cell_str(&mut row, 1)) {
                map.entry(tbl).or_default().push(col);
            }
        }
        Ok(map)
    })
    .await
    .map_err(|_| anyhow!("读取字段元数据超时"))?
}

pub async fn cancel_mysql_query(state: &AppState, query_id: &str) -> Result<bool> {
    let Some((conn_id, thread_id)) = state.get_mysql_query_target(query_id).await else {
        return Ok(false);
    };
    let (pool, stored) = state.get_mysql_pool(&conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60));
    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 控制连接失败")?;
        conn.query_drop(format!("KILL QUERY {thread_id}"))
            .await
            .context("发送 KILL QUERY 指令失败")?;
        Ok(true)
    })
    .await
    .map_err(|_| anyhow!("取消查询超时"))?
}

pub async fn execute_mysql_sql(
    state: &AppState,
    conn_id: &str,
    database: Option<String>,
    sql: &str,
    force_dangerous: bool,
    max_rows: Option<usize>,
    query_id: Option<String>,
) -> Result<MysqlQueryResult> {
    let start = Instant::now();
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("SQL 不能为空"));
    }

    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let audit = analyze_sql(trimmed, stored.read_only, &stored.env);

    match audit.level {
        SqlRiskLevel::ReadOnlyBlocked => {
            return Err(anyhow!(audit.reason.unwrap_or_else(|| "只读模式拦截".into())));
        }
        SqlRiskLevel::Dangerous if !force_dangerous => {
            return Ok(MysqlQueryResult {
                columns: vec![],
                rows: vec![],
                affected_rows: 0,
                last_insert_id: None,
                total_count: None,
                total_is_approx: false,
                elapsed_ms: 0,
                truncated: false,
                has_more: false,
                is_result_set: false,
                requires_confirm: true,
                danger_reason: audit.reason,
                primary_keys: vec![],
            });
        }
        _ => {}
    }

    let row_limit = max_rows.unwrap_or(2000).clamp(10, 10000);
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 30);

    let exec_res = tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        if let Some(ref qid) = query_id {
            state
                .register_mysql_query(qid.clone(), conn_id.to_string(), conn.id())
                .await;
        }
        if let Some(db) = database.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            conn.query_drop(format!("USE {}", quote_ident(db)))
                .await
                .with_context(|| format!("切换数据库 `{db}` 失败"))?;
        }

        let mut result = conn.query_iter(trimmed).await?;
        let col_metas: Vec<MysqlColumnMeta> = result
            .columns_ref()
            .iter()
            .map(|c| MysqlColumnMeta {
                name: c.name_str().into_owned(),
                type_name: col_type_label(c),
            })
            .collect();

        let is_result_set = !col_metas.is_empty();
        let mut rows = Vec::new();
        let mut truncated = false;

        if is_result_set {
            if let Some(mut stream) = result.stream::<Row>().await? {
                while let Some(row_res) = stream.next().await {
                    let mut row = row_res?;
                    if rows.len() >= row_limit {
                        truncated = true;
                        break;
                    }
                    let mut cells = Vec::with_capacity(col_metas.len());
                    for i in 0..col_metas.len() {
                        let val = row.take::<MyValue, _>(i).unwrap_or(MyValue::NULL);
                        cells.push(mysql_val_to_json(val));
                    }
                    rows.push(cells);
                }
            }
        }

        let (affected_rows, last_insert_id) = if truncated {
            drop(result);
            let _ = conn.disconnect().await;
            (0, None)
        } else {
            let aff = result.affected_rows();
            let lid = result.last_insert_id();
            drop(result);
            (aff, lid)
        };

        Ok::<MysqlQueryResult, anyhow::Error>(MysqlQueryResult {
            columns: col_metas,
            rows,
            affected_rows,
            last_insert_id,
            total_count: None,
            total_is_approx: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
            truncated,
            has_more: false,
            is_result_set,
            requires_confirm: false,
            danger_reason: None,
            primary_keys: vec![],
        })
    })
    .await
    .map_err(|_| anyhow!("SQL 执行超时"));

    if let Some(ref qid) = query_id {
        state.unregister_mysql_query(qid).await;
    }

    let exec_res = exec_res.and_then(|inner| inner);

    let elapsed = start.elapsed().as_millis() as u64;
    let _ = state.storage.append_history(HistoryItem {
        id: Uuid::new_v4().to_string(),
        connection_id: stored.id.clone(),
        connection_name: stored.name.clone(),
        db_type: DbType::Mysql,
        env: stored.env.clone(),
        target: database.unwrap_or_default(),
        command: trimmed.chars().take(1200).collect(),
        elapsed_ms: elapsed,
        ok: exec_res.is_ok(),
        error_message: exec_res.as_ref().err().map(|e| format!("{e:#}")),
        created_at: Utc::now().to_rfc3339(),
    });

    exec_res
}

pub fn is_lock_related_state(state: &str) -> bool {
    let lower = state.to_ascii_lowercase();
    lower.contains("lock")
        || lower.contains("waiting for table")
        || lower.contains("waiting for global read")
        || lower.contains("waiting for flush")
        || lower.contains("waiting for commit")
}

pub fn is_mysql_8_or_newer(version: &str) -> bool {
    let lower = version.trim().to_ascii_lowercase();
    if lower.is_empty() || lower.contains("mariadb") {
        return false;
    }
    lower
        .split('.')
        .next()
        .and_then(|major| {
            let digits: String = major.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u32>().ok()
        })
        .is_some_and(|m| m >= 8)
}

pub fn extract_schema_from_lock_table(lock_table: &str) -> Option<String> {
    let s = lock_table.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('`') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '`' {
                if chars.peek() == Some(&'`') {
                    chars.next();
                    out.push('`');
                    continue;
                }
                return (!out.is_empty()).then_some(out);
            }
            out.push(c);
        }
        return None;
    }
    s.split('.').next().map(str::trim).filter(|d| !d.is_empty()).map(ToString::to_string)
}

fn parse_u64_cell(row: &mut Row, idx: usize) -> u64 {
    row_cell_str(row, idx)
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn parse_i64_cell(row: &mut Row, idx: usize) -> i64 {
    row_cell_str(row, idx)
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

pub async fn inspect_mysql_locks(
    state: &AppState,
    conn_id: &str,
    database: &str,
    scope_all: bool,
) -> Result<MysqlLockSnapshot> {
    let start = Instant::now();
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60) + 15);
    let target_db = database.trim().to_string();
    let inspect_all = scope_all || target_db.is_empty();

    tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        let self_tid = conn.id() as u64;
        let mut warnings: Vec<String> = Vec::new();

        let server_version = conn
            .query_first::<String, _>("SELECT VERSION()")
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        // 1. 表级锁/占用情况（SHOW OPEN TABLES）
        let open_sql = if inspect_all {
            "SHOW OPEN TABLES WHERE In_use > 0".to_string()
        } else {
            format!("SHOW OPEN TABLES FROM {} WHERE In_use > 0", quote_ident(&target_db))
        };
        let mut open_tables: Vec<MysqlOpenTableLock> = Vec::new();
        match conn.query::<Row, _>(&open_sql).await {
            Ok(rows) => {
                for mut row in rows {
                    let db = row_cell_str(&mut row, 0).unwrap_or_default();
                    let table = row_cell_str(&mut row, 1).unwrap_or_default();
                    if table.is_empty() {
                        continue;
                    }
                    let in_use = parse_u64_cell(&mut row, 2);
                    let name_locked = parse_u64_cell(&mut row, 3);
                    open_tables.push(MysqlOpenTableLock {
                        database: db,
                        table,
                        in_use,
                        name_locked,
                    });
                }
            }
            Err(e) => warnings.push(format!("读取表占用状态 (SHOW OPEN TABLES) 失败：{e}")),
        }

        // 2. InnoDB 锁等待阻塞链（按实际 MySQL 版本决定 8.x vs 5.7 查询，避免掩盖 8.x 权限报错）
        let waits_sql_8 = "SELECT \
            IFNULL(r_trx.trx_mysql_thread_id, 0), \
            CAST(w.REQUESTING_ENGINE_TRANSACTION_ID AS CHAR), \
            IFNULL(r_trx.trx_query, ''), \
            IFNULL(b_trx.trx_mysql_thread_id, 0), \
            CAST(w.BLOCKING_ENGINE_TRANSACTION_ID AS CHAR), \
            IFNULL(b_trx.trx_query, ''), \
            IFNULL(dl.OBJECT_SCHEMA, ''), \
            IFNULL(dl.OBJECT_NAME, ''), \
            IFNULL(dl.INDEX_NAME, ''), \
            IFNULL(dl.LOCK_TYPE, ''), \
            IFNULL(dl.LOCK_MODE, ''), \
            IFNULL(dl.LOCK_DATA, ''), \
            IFNULL(TIMESTAMPDIFF(SECOND, COALESCE(r_trx.trx_wait_started, r_trx.trx_started), NOW()), 0) \
            FROM performance_schema.data_lock_waits w \
            LEFT JOIN information_schema.INNODB_TRX r_trx ON r_trx.trx_id = w.REQUESTING_ENGINE_TRANSACTION_ID \
            LEFT JOIN information_schema.INNODB_TRX b_trx ON b_trx.trx_id = w.BLOCKING_ENGINE_TRANSACTION_ID \
            LEFT JOIN performance_schema.data_locks dl ON dl.ENGINE_LOCK_ID = w.REQUESTING_ENGINE_LOCK_ID \
            ORDER BY w.REQUESTING_ENGINE_TRANSACTION_ID ASC LIMIT 200";

        let waits_sql_57 = "SELECT \
            IFNULL(r_trx.trx_mysql_thread_id, 0), \
            CAST(w.requesting_trx_id AS CHAR), \
            IFNULL(r_trx.trx_query, ''), \
            IFNULL(b_trx.trx_mysql_thread_id, 0), \
            CAST(w.blocking_trx_id AS CHAR), \
            IFNULL(b_trx.trx_query, ''), \
            '', \
            IFNULL(l.lock_table, ''), \
            IFNULL(l.lock_index, ''), \
            IFNULL(l.lock_type, ''), \
            IFNULL(l.lock_mode, ''), \
            IFNULL(l.lock_data, ''), \
            IFNULL(TIMESTAMPDIFF(SECOND, COALESCE(r_trx.trx_wait_started, r_trx.trx_started), NOW()), 0) \
            FROM information_schema.INNODB_LOCK_WAITS w \
            LEFT JOIN information_schema.INNODB_TRX r_trx ON r_trx.trx_id = w.requesting_trx_id \
            LEFT JOIN information_schema.INNODB_TRX b_trx ON b_trx.trx_id = w.blocking_trx_id \
            LEFT JOIN information_schema.INNODB_LOCKS l ON l.lock_id = w.requested_lock_id \
            ORDER BY w.requesting_trx_id ASC LIMIT 200";

        let mut lock_waits: Vec<MysqlLockWaitItem> = Vec::new();
        let is_v8 = is_mysql_8_or_newer(&server_version);
        let wait_rows_res = if is_v8 {
            conn.query::<Row, _>(waits_sql_8).await
        } else if !server_version.trim().is_empty() {
            conn.query::<Row, _>(waits_sql_57).await
        } else {
            match conn.query::<Row, _>(waits_sql_8).await {
                Ok(rows) => Ok(rows),
                Err(_) => conn.query::<Row, _>(waits_sql_57).await,
            }
        };
        match wait_rows_res {
            Ok(rows) => {
                for mut row in rows {
                    lock_waits.push(MysqlLockWaitItem {
                        waiting_thread_id: parse_u64_cell(&mut row, 0),
                        waiting_trx_id: row_cell_str(&mut row, 1).unwrap_or_default(),
                        waiting_query: row_cell_str(&mut row, 2).unwrap_or_default(),
                        blocking_thread_id: parse_u64_cell(&mut row, 3),
                        blocking_trx_id: row_cell_str(&mut row, 4).unwrap_or_default(),
                        blocking_query: row_cell_str(&mut row, 5).unwrap_or_default(),
                        lock_schema: row_cell_str(&mut row, 6).unwrap_or_default(),
                        lock_table: row_cell_str(&mut row, 7).unwrap_or_default(),
                        index_name: row_cell_str(&mut row, 8).unwrap_or_default(),
                        lock_type: row_cell_str(&mut row, 9).unwrap_or_default(),
                        lock_mode: row_cell_str(&mut row, 10).unwrap_or_default(),
                        lock_data: row_cell_str(&mut row, 11).unwrap_or_default(),
                        wait_seconds: parse_i64_cell(&mut row, 12),
                    });
                }
            }
            Err(e) => warnings.push(format!(
                "读取行锁/阻塞链失败（可能缺少 performance_schema 或 PROCESS 权限）：{e}"
            )),
        }

        // 2b. MDL 元数据锁等待链（排查 ALTER/DROP/FLUSH TABLES 被长事务卡住的场景）
        let mdl_sql = "SELECT \
            IFNULL(wt.PROCESSLIST_ID, 0), \
            IFNULL(wt.PROCESSLIST_INFO, ''), \
            IFNULL(ht.PROCESSLIST_ID, 0), \
            IFNULL(ht.PROCESSLIST_INFO, ''), \
            IFNULL(w_ml.OBJECT_SCHEMA, ''), \
            IFNULL(w_ml.OBJECT_NAME, ''), \
            IFNULL(w_ml.LOCK_TYPE, ''), \
            IFNULL(h_ml.LOCK_TYPE, ''), \
            IFNULL(wt.PROCESSLIST_TIME, 0) \
            FROM performance_schema.metadata_locks w_ml \
            INNER JOIN performance_schema.metadata_locks h_ml \
              ON h_ml.OBJECT_TYPE = w_ml.OBJECT_TYPE \
             AND IFNULL(h_ml.OBJECT_SCHEMA, '') = IFNULL(w_ml.OBJECT_SCHEMA, '') \
             AND IFNULL(h_ml.OBJECT_NAME, '') = IFNULL(w_ml.OBJECT_NAME, '') \
             AND h_ml.LOCK_STATUS = 'GRANTED' \
             AND h_ml.OWNER_THREAD_ID <> w_ml.OWNER_THREAD_ID \
            LEFT JOIN performance_schema.threads wt ON wt.THREAD_ID = w_ml.OWNER_THREAD_ID \
            LEFT JOIN performance_schema.threads ht ON ht.THREAD_ID = h_ml.OWNER_THREAD_ID \
            WHERE w_ml.LOCK_STATUS = 'PENDING' AND w_ml.OBJECT_TYPE = 'TABLE' \
            LIMIT 200";
        let mut mdl_found = false;
        let mut mdl_query_ok = false;
        if let Ok(mdl_rows) = conn.query::<Row, _>(mdl_sql).await {
            mdl_query_ok = true;
            for mut row in mdl_rows {
                let waiting_tid = parse_u64_cell(&mut row, 0);
                let blocking_tid = parse_u64_cell(&mut row, 2);
                if waiting_tid == 0 || blocking_tid == 0 {
                    continue;
                }
                mdl_found = true;
                let w_type = row_cell_str(&mut row, 6).unwrap_or_default();
                let h_type = row_cell_str(&mut row, 7).unwrap_or_default();
                lock_waits.push(MysqlLockWaitItem {
                    waiting_thread_id: waiting_tid,
                    waiting_trx_id: String::new(),
                    waiting_query: row_cell_str(&mut row, 1).unwrap_or_default(),
                    blocking_thread_id: blocking_tid,
                    blocking_trx_id: String::new(),
                    blocking_query: row_cell_str(&mut row, 3).unwrap_or_default(),
                    lock_schema: row_cell_str(&mut row, 4).unwrap_or_default(),
                    lock_table: row_cell_str(&mut row, 5).unwrap_or_default(),
                    index_name: String::new(),
                    lock_type: "METADATA".into(),
                    lock_mode: format!("MDL {w_type} <- {h_type}"),
                    lock_data: String::new(),
                    wait_seconds: parse_i64_cell(&mut row, 8),
                });
            }
        }

        // 3. InnoDB 活跃未提交事务
        let trx_sql = "SELECT \
            CAST(trx_id AS CHAR), \
            IFNULL(trx_state, ''), \
            IFNULL(DATE_FORMAT(trx_started, '%Y-%m-%d %H:%i:%s'), ''), \
            IFNULL(TIMESTAMPDIFF(SECOND, trx_started, NOW()), 0), \
            IFNULL(trx_mysql_thread_id, 0), \
            IFNULL(trx_query, ''), \
            IFNULL(trx_tables_locked, 0), \
            IFNULL(trx_rows_locked, 0), \
            IFNULL(trx_rows_modified, 0) \
            FROM information_schema.INNODB_TRX \
            ORDER BY trx_started ASC LIMIT 200";
        let mut active_trx: Vec<MysqlTrxItem> = Vec::new();
        match conn.query::<Row, _>(trx_sql).await {
            Ok(rows) => {
                for mut row in rows {
                    active_trx.push(MysqlTrxItem {
                        trx_id: row_cell_str(&mut row, 0).unwrap_or_default(),
                        trx_state: row_cell_str(&mut row, 1).unwrap_or_default(),
                        trx_started: row_cell_str(&mut row, 2).unwrap_or_default(),
                        duration_secs: parse_i64_cell(&mut row, 3),
                        thread_id: parse_u64_cell(&mut row, 4),
                        db: String::new(),
                        query: row_cell_str(&mut row, 5).unwrap_or_default(),
                        tables_locked: parse_u64_cell(&mut row, 6),
                        rows_locked: parse_u64_cell(&mut row, 7),
                        rows_modified: parse_u64_cell(&mut row, 8),
                    });
                }
            }
            Err(e) => warnings.push(format!("读取活跃事务 (INNODB_TRX) 失败：{e}")),
        }

        // 4. 当前会话列表（SHOW FULL PROCESSLIST）
        let mut processes: Vec<MysqlProcessItem> = Vec::new();
        let mut thread_db_map: HashMap<u64, String> = HashMap::new();
        match conn.query::<Row, _>("SHOW FULL PROCESSLIST").await {
            Ok(rows) => {
                for mut row in rows {
                    let id = parse_u64_cell(&mut row, 0);
                    if id == 0 || id == self_tid {
                        continue;
                    }
                    let user = row_cell_str(&mut row, 1).unwrap_or_default();
                    let host = row_cell_str(&mut row, 2).unwrap_or_default();
                    let db = row_cell_str(&mut row, 3).unwrap_or_default();
                    let command = row_cell_str(&mut row, 4).unwrap_or_default();
                    let time_secs = parse_i64_cell(&mut row, 5);
                    let proc_state = row_cell_str(&mut row, 6).unwrap_or_default();
                    let info = row_cell_str(&mut row, 7).unwrap_or_default();
                    let is_lock_waiting = is_lock_related_state(&proc_state);
                    thread_db_map.insert(id, db.clone());
                    processes.push(MysqlProcessItem {
                        id,
                        user,
                        host,
                        db,
                        command,
                        time_secs,
                        state: proc_state,
                        info,
                        is_lock_waiting,
                    });
                }
            }
            Err(e) => warnings.push(format!("读取会话列表 (SHOW FULL PROCESSLIST) 失败：{e}")),
        }

        // 回填活跃事务所属数据库，若出现 MDL 等待但未能读取 metadata_locks 则补充友好提示
        let has_mdl_waiting = processes
            .iter()
            .any(|p| p.state.to_ascii_lowercase().contains("metadata lock"));
        if has_mdl_waiting && !mdl_found && !mdl_query_ok {
            warnings.push(
                "检测到 MDL 元数据锁等待（Waiting for table metadata lock），但当前实例未开启 performance_schema.metadata_locks 或缺少权限，请在「活跃事务」与「会话列表」中排查长耗时/未提交线程。".into(),
            );
        }

        for trx in &mut active_trx {
            if let Some(d) = thread_db_map.get(&trx.thread_id) {
                trx.db = d.clone();
            }
        }

        // 按库范围收敛（通过不动点扩散保留多跳级联阻塞链 A -> B -> C）
        if !inspect_all {
            let mut related_threads: std::collections::HashSet<u64> = processes
                .iter()
                .filter(|p| p.db.eq_ignore_ascii_case(&target_db) || p.is_lock_waiting)
                .map(|p| p.id)
                .collect();

            let is_wait_in_scope = |w: &MysqlLockWaitItem, threads: &std::collections::HashSet<u64>| {
                let schema_match = if !w.lock_schema.is_empty() {
                    w.lock_schema.eq_ignore_ascii_case(&target_db)
                } else {
                    extract_schema_from_lock_table(&w.lock_table)
                        .is_some_and(|s| s.eq_ignore_ascii_case(&target_db))
                };
                schema_match
                    || threads.contains(&w.waiting_thread_id)
                    || threads.contains(&w.blocking_thread_id)
            };

            loop {
                let mut added = false;
                for w in &lock_waits {
                    if is_wait_in_scope(w, &related_threads) {
                        if w.waiting_thread_id > 0 && related_threads.insert(w.waiting_thread_id) {
                            added = true;
                        }
                        if w.blocking_thread_id > 0 && related_threads.insert(w.blocking_thread_id) {
                            added = true;
                        }
                    }
                }
                if !added {
                    break;
                }
            }

            lock_waits.retain(|w| is_wait_in_scope(w, &related_threads));

            active_trx.retain(|t| {
                t.db.eq_ignore_ascii_case(&target_db)
                    || t.trx_state.eq_ignore_ascii_case("LOCK WAIT")
                    || related_threads.contains(&t.thread_id)
                    || (t.db.is_empty() && (t.tables_locked > 0 || t.rows_locked > 0))
            });
            for t in &active_trx {
                if t.thread_id > 0 {
                    related_threads.insert(t.thread_id);
                }
            }

            processes.retain(|p| {
                p.db.eq_ignore_ascii_case(&target_db)
                    || p.is_lock_waiting
                    || related_threads.contains(&p.id)
            });
        }

        // 优先置顶正在等锁的会话，再按耗时倒序排列
        processes.sort_by(|a, b| {
            b.is_lock_waiting
                .cmp(&a.is_lock_waiting)
                .then_with(|| b.time_secs.cmp(&a.time_secs))
        });

        Ok(MysqlLockSnapshot {
            database: target_db,
            scope_all: inspect_all,
            server_version,
            elapsed_ms: start.elapsed().as_millis() as u64,
            open_tables,
            lock_waits,
            active_trx,
            processes,
            warnings,
        })
    })
    .await
    .map_err(|_| anyhow!("查询锁表状态超时"))?
}

pub async fn kill_mysql_session(
    state: &AppState,
    conn_id: &str,
    thread_id: u64,
    kill_connection: bool,
    database: Option<String>,
) -> Result<()> {
    let start = Instant::now();
    if thread_id == 0 {
        return Err(anyhow!("无效的 MySQL 线程 ID"));
    }
    let (pool, stored) = state.get_mysql_pool(conn_id).await?;
    if stored.read_only {
        return Err(anyhow!(
            "当前连接处于只读保护模式，禁止执行 KILL 操作，请先在顶部解锁只读"
        ));
    }

    let sql = if kill_connection {
        format!("KILL {thread_id}")
    } else {
        format!("KILL QUERY {thread_id}")
    };

    let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60));
    let res = tokio::time::timeout(timeout, async {
        let mut conn = pool.get_conn().await.context("获取 MySQL 连接失败")?;
        conn.query_drop(&sql).await.with_context(|| format!("执行 `{sql}` 失败"))?;
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| anyhow!("执行 `{sql}` 超时"))
    .and_then(|r| r);

    let history_target = database
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            (!stored.database.trim().is_empty()).then(|| stored.database.clone())
        })
        .unwrap_or_else(|| format!("thread:{thread_id}"));

    let _ = state.storage.append_history(HistoryItem {
        id: Uuid::new_v4().to_string(),
        connection_id: stored.id.clone(),
        connection_name: stored.name.clone(),
        db_type: DbType::Mysql,
        env: stored.env.clone(),
        target: history_target,
        command: sql,
        elapsed_ms: start.elapsed().as_millis() as u64,
        ok: res.is_ok(),
        error_message: res.as_ref().err().map(|e| format!("{e:#}")),
        created_at: Utc::now().to_rfc3339(),
    });

    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_sql_str_escapes_quotes_and_backslashes() {
        assert_eq!(quote_sql_str("supply_chain_825918"), "'supply_chain_825918'");
        assert_eq!(quote_sql_str(r"a'b\c"), r"'a''b\\c'");
    }

    #[test]
    fn myvalue_to_string_handles_variants() {
        assert_eq!(myvalue_to_string(MyValue::NULL), None);
        assert_eq!(
            myvalue_to_string(MyValue::Bytes(b"BASE TABLE".to_vec())),
            Some("BASE TABLE".into())
        );
        assert_eq!(myvalue_to_string(MyValue::Int(42)), Some("42".into()));
    }

    #[test]
    fn normalize_routine_type_validates_strictly() {
        assert_eq!(normalize_routine_type("procedure").unwrap(), "PROCEDURE");
        assert_eq!(normalize_routine_type("FUNCTION").unwrap(), "FUNCTION");
        assert!(normalize_routine_type("EVENT").is_err());
        assert!(normalize_routine_type("PROCEDURE; DROP TABLE x").is_err());
    }

    #[test]
    fn build_table_data_sql_adds_max_execution_time_and_probe_limit() {
        let sql = build_table_data_sql(
            "kjsh-group-meal",
            "v_dm_dwd_jyt_lyjlb",
            " WHERE id > 10",
            " ORDER BY id DESC",
            0,
            51,
            15_000,
        );
        assert_eq!(
            sql,
            "SELECT /*+ MAX_EXECUTION_TIME(15000) */ * FROM `kjsh-group-meal`.`v_dm_dwd_jyt_lyjlb` WHERE id > 10 ORDER BY id DESC LIMIT 0, 51"
        );
        let audit = audit_table_clause(&sql, &crate::models::EnvType::Prod);
        assert_eq!(audit.level, SqlRiskLevel::Safe);
    }

    #[test]
    fn is_lock_related_state_detects_mdl_and_table_locks() {
        assert!(is_lock_related_state("Waiting for table metadata lock"));
        assert!(is_lock_related_state("Waiting for table flush"));
        assert!(is_lock_related_state("System lock"));
        assert!(is_lock_related_state("Locked"));
        assert!(!is_lock_related_state("Sending data"));
        assert!(!is_lock_related_state(""));
    }

    #[test]
    fn is_mysql_8_or_newer_handles_versions() {
        assert!(is_mysql_8_or_newer("8.0.36"));
        assert!(is_mysql_8_or_newer("8.4.5-commercial"));
        assert!(is_mysql_8_or_newer("9.0.1"));
        assert!(!is_mysql_8_or_newer("5.7.44-log"));
        assert!(!is_mysql_8_or_newer("10.6.16-MariaDB"));
        assert!(!is_mysql_8_or_newer(""));
    }

    #[test]
    fn extract_schema_from_lock_table_matches_exact_schema() {
        assert_eq!(
            extract_schema_from_lock_table("`supply_chain`.`orders`").as_deref(),
            Some("supply_chain")
        );
        assert_eq!(
            extract_schema_from_lock_table("`supply_chain_825918`.`orders`").as_deref(),
            Some("supply_chain_825918")
        );
        assert_eq!(
            extract_schema_from_lock_table("kjsh_meal.sys_user").as_deref(),
            Some("kjsh_meal")
        );
        assert_eq!(extract_schema_from_lock_table(""), None);
    }
}
