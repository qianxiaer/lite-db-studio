use crate::models::{
    ConnectionInput, DbType, EnvType, HistoryItem, RedisCommandResult, RedisDbInfo,
    RedisHashEntry, RedisKeyDetail, RedisKeySummary, RedisScanResult, RedisZSetEntry,
    SqlRiskLevel, TestConnectionResult,
};
use crate::pool::AppState;
use crate::safety::analyze_redis_command;
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use redis::aio::MultiplexedConnection;
use redis::Value as RValue;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use uuid::Uuid;

fn bytes_to_display(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let preview: String = bytes.iter().take(24).map(|b| format!("{b:02x}")).collect();
            let suffix = if bytes.len() > 24 { "..." } else { "" };
            format!("[BINARY {} bytes] 0x{}{}", bytes.len(), preview, suffix)
        }
    }
}

fn rvalue_to_string(v: &RValue) -> String {
    match v {
        RValue::BulkString(bytes) => bytes_to_display(bytes),
        other => format_redis_value(other, 0),
    }
}

fn is_conn_error(err: &redis::RedisError) -> bool {
    err.is_io_error() || err.is_connection_dropped() || err.is_unrecoverable_error()
}

fn parse_scan_items(val: RValue) -> Vec<RValue> {
    if let RValue::Array(mut top) = val {
        if top.len() >= 2 {
            if let RValue::Array(items) = top.swap_remove(1) {
                return items;
            }
        }
    }
    Vec::new()
}

async fn open_redis_conn(
    client: &redis::Client,
    timeout_secs: u64,
    db: Option<u8>,
) -> Result<MultiplexedConnection> {
    let timeout = Duration::from_secs(timeout_secs.clamp(2, 60));
    let mut conn = tokio::time::timeout(timeout, client.get_multiplexed_async_connection())
        .await
        .map_err(|_| anyhow!("连接 Redis 超时（{} 秒），请检查 VPN 或端口", timeout.as_secs()))?
        .context("建立 Redis 连接失败")?;

    if let Some(target_db) = db {
        let _: () = redis::cmd("SELECT")
            .arg(target_db)
            .query_async(&mut conn)
            .await
            .with_context(|| format!("切换 Redis DB {target_db} 失败"))?;
    }
    Ok(conn)
}

fn format_redis_value(v: &RValue, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    match v {
        RValue::Nil => "(nil)".into(),
        RValue::Int(i) => format!("(integer) {i}"),
        RValue::BulkString(bytes) => bytes_to_display(bytes),
        RValue::SimpleString(s) => s.clone(),
        RValue::Okay => "OK".into(),
        RValue::Array(items) => {
            if items.is_empty() {
                "(empty array)".into()
            } else {
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| format!("{pad}{}) {}", i + 1, format_redis_value(item, indent + 1)))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        RValue::Map(pairs) => pairs
            .iter()
            .map(|(k, val)| {
                format!(
                    "{pad}{} => {}",
                    format_redis_value(k, 0),
                    format_redis_value(val, indent + 1)
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        RValue::Double(d) => d.to_string(),
        RValue::Boolean(b) => b.to_string(),
        RValue::VerbatimString { text, .. } => text.clone(),
        RValue::BigNumber(n) => n.to_string(),
        RValue::Set(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| format!("{pad}{}) {}", i + 1, format_redis_value(item, indent + 1)))
            .collect::<Vec<_>>()
            .join("\n"),
        RValue::Attribute { data, .. } => format_redis_value(data, indent),
        RValue::Push { data, .. } => data
            .iter()
            .map(|item| format_redis_value(item, indent))
            .collect::<Vec<_>>()
            .join("\n"),
        RValue::ServerError(e) => format!("(error) {e:?}"),
    }
}

pub fn split_redis_args(raw: &str) -> Result<Vec<String>> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.trim().chars().peekable();
    let mut has_token = false;

    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    match next {
                        'n' => current.push('\n'),
                        'r' => current.push('\r'),
                        't' => current.push('\t'),
                        other => current.push(other),
                    }
                }
            } else if c == q {
                quote = None;
            } else {
                current.push(c);
            }
            has_token = true;
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            has_token = true;
        } else if c.is_whitespace() {
            if has_token {
                args.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(c);
            has_token = true;
        }
    }

    if quote.is_some() {
        return Err(anyhow!("命令中存在未闭合的引号"));
    }
    if has_token {
        args.push(current);
    }
    Ok(args)
}

pub async fn test_redis_connection(state: &AppState, input: ConnectionInput) -> TestConnectionResult {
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

    let url = AppState::build_redis_url(
        input.host.trim(),
        input.port,
        input.username.trim(),
        &password,
        input.redis_db,
        input.use_tls,
        input.tls_insecure,
    );

    let client = match redis::Client::open(url) {
        Ok(c) => c,
        Err(e) => {
            return TestConnectionResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                server_version: None,
                message: format!("构造连接地址失败: {e}"),
            }
        }
    };

    let fut = async {
        let mut conn = open_redis_conn(&client, input.connect_timeout_secs, Some(input.redis_db)).await?;
        let pong: String = redis::cmd("PING").query_async(&mut conn).await?;
        let info: String = redis::cmd("INFO")
            .arg("server")
            .query_async(&mut conn)
            .await
            .unwrap_or_default();
        let ver = info
            .lines()
            .find_map(|line| line.strip_prefix("redis_version:"))
            .map(|s| s.trim().to_string());
        Ok::<(String, Option<String>), anyhow::Error>((pong, ver))
    };

    match fut.await {
        Ok((pong, ver)) => TestConnectionResult {
            ok: true,
            latency_ms: start.elapsed().as_millis() as u64,
            server_version: ver.clone(),
            message: format!(
                "连接成功（{pong}，Redis {}）",
                ver.unwrap_or_else(|| "未知版本".into())
            ),
        },
        Err(e) => TestConnectionResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            server_version: None,
            message: format!("{e:#}"),
        },
    }
}

pub async fn list_redis_dbs(state: &AppState, conn_id: &str) -> Result<Vec<RedisDbInfo>> {
    let (mut conn, _) = state.get_redis_conn(conn_id, 0).await?;
    let info: String = match redis::cmd("INFO").arg("keyspace").query_async(&mut conn).await {
        Ok(s) => s,
        Err(err) if is_conn_error(&err) => {
            state.invalidate_redis_conn(conn_id, 0).await;
            let (mut retry_conn, _) = state.get_redis_conn(conn_id, 0).await?;
            redis::cmd("INFO")
                .arg("keyspace")
                .query_async(&mut retry_conn)
                .await
                .unwrap_or_default()
        }
        Err(_) => String::new(),
    };

    let mut counts: HashMap<u8, u64> = HashMap::new();
    for line in info.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("db") {
            if let Some((idx_str, metrics)) = rest.split_once(':') {
                if let Ok(db_idx) = idx_str.parse::<u8>() {
                    for part in metrics.split(',') {
                        if let Some(cnt_str) = part.strip_prefix("keys=") {
                            if let Ok(cnt) = cnt_str.parse::<u64>() {
                                counts.insert(db_idx, cnt);
                            }
                        }
                    }
                }
            }
        }
    }

    Ok((0..16)
        .map(|db| RedisDbInfo {
            db,
            keys: *counts.get(&db).unwrap_or(&0),
        })
        .collect())
}

pub async fn scan_redis_keys(
    state: &AppState,
    conn_id: &str,
    db: u8,
    pattern: &str,
    cursor: &str,
    count: u64,
) -> Result<RedisScanResult> {
    let start = Instant::now();
    let (mut conn, _) = state.get_redis_conn(conn_id, db).await?;

    let pat = if pattern.trim().is_empty() { "*" } else { pattern.trim() };
    let mut cur = if cursor.trim().is_empty() {
        "0".to_string()
    } else {
        cursor.trim().to_string()
    };
    let cnt = count.clamp(10, 500);
    let target_cnt = cnt as usize;

    let mut raw_keys: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut rounds = 0u8;

    loop {
        rounds += 1;
        let scan_res: std::result::Result<(String, Vec<String>), redis::RedisError> =
            redis::cmd("SCAN")
                .arg(&cur)
                .arg("MATCH")
                .arg(pat)
                .arg("COUNT")
                .arg(cnt)
                .query_async(&mut conn)
                .await;

        let (next_cursor, batch) = match scan_res {
            Ok(v) => v,
            Err(err) if rounds == 1 && is_conn_error(&err) => {
                state.invalidate_redis_conn(conn_id, db).await;
                let (retry_conn, _) = state.get_redis_conn(conn_id, db).await?;
                conn = retry_conn;
                redis::cmd("SCAN")
                    .arg(&cur)
                    .arg("MATCH")
                    .arg(pat)
                    .arg("COUNT")
                    .arg(cnt)
                    .query_async(&mut conn)
                    .await
                    .context("SCAN 扫描失败")?
            }
            Err(err) => return Err(err).context("SCAN 扫描失败"),
        };

        for k in batch {
            if seen.insert(k.clone()) {
                raw_keys.push(k);
            }
        }
        cur = next_cursor;

        if cur == "0"
            || raw_keys.len() >= target_cnt
            || rounds >= 10
            || start.elapsed() >= Duration::from_millis(3000)
        {
            break;
        }
    }

    let mut keys = Vec::with_capacity(raw_keys.len());
    if !raw_keys.is_empty() {
        // Pipeline 批量查 TYPE 和 TTL，减少 VPN 网络往返
        let mut pipe = redis::pipe();
        for k in &raw_keys {
            pipe.cmd("TYPE").arg(k);
            pipe.cmd("TTL").arg(k);
        }
        let meta_vals: Vec<RValue> = pipe.query_async(&mut conn).await.unwrap_or_default();
        for (idx, k) in raw_keys.into_iter().enumerate() {
            let key_type = meta_vals
                .get(idx * 2)
                .map(|v| format_redis_value(v, 0))
                .unwrap_or_else(|| "unknown".into());
            let ttl = match meta_vals.get(idx * 2 + 1) {
                Some(RValue::Int(t)) => *t,
                _ => -1,
            };
            keys.push(RedisKeySummary { key: k, key_type, ttl });
        }
    }

    keys.sort_by(|a, b| a.key.cmp(&b.key));

    Ok(RedisScanResult {
        finished: cur == "0",
        cursor: cur,
        keys,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

async fn read_key_detail_with_conn(conn: &mut MultiplexedConnection, key: &str) -> Result<RedisKeyDetail> {
    let key_type: String = redis::cmd("TYPE").arg(key).query_async(conn).await?;
    if key_type == "none" {
        return Err(anyhow!("Key `{key}` 不存在或已过期"));
    }
    let ttl: i64 = redis::cmd("TTL").arg(key).query_async(conn).await.unwrap_or(-1);

    let mut detail = RedisKeyDetail {
        key: key.to_string(),
        key_type: key_type.clone(),
        ttl,
        length: 0,
        truncated: false,
        string_value: None,
        hash_entries: vec![],
        list_items: vec![],
        set_members: vec![],
        zset_entries: vec![],
        elapsed_ms: 0,
    };

    match key_type.as_str() {
        "string" => {
            let val: Option<Vec<u8>> = redis::cmd("GET").arg(key).query_async(conn).await?;
            let text = match val {
                Some(bytes) => {
                    detail.length = bytes.len();
                    bytes_to_display(&bytes)
                }
                None => String::new(),
            };
            detail.string_value = Some(text);
        }
        "hash" => {
            let len: usize = redis::cmd("HLEN").arg(key).query_async(conn).await.unwrap_or(0);
            detail.length = len;
            let raw: RValue = redis::cmd("HSCAN")
                .arg(key)
                .arg(0)
                .arg("COUNT")
                .arg(200)
                .query_async(conn)
                .await?;
            let pairs = parse_scan_items(raw);
            for chunk in pairs.chunks(2) {
                if chunk.len() == 2 {
                    detail.hash_entries.push(RedisHashEntry {
                        field: rvalue_to_string(&chunk[0]),
                        value: rvalue_to_string(&chunk[1]),
                    });
                }
            }
            detail.truncated = detail.hash_entries.len() < len;
        }
        "list" => {
            let len: usize = redis::cmd("LLEN").arg(key).query_async(conn).await.unwrap_or(0);
            detail.length = len;
            let raw_items: Vec<Vec<u8>> = redis::cmd("LRANGE")
                .arg(key)
                .arg(0)
                .arg(199)
                .query_async(conn)
                .await?;
            detail.truncated = raw_items.len() < len;
            detail.list_items = raw_items.iter().map(|b| bytes_to_display(b)).collect();
        }
        "set" => {
            let len: usize = redis::cmd("SCARD").arg(key).query_async(conn).await.unwrap_or(0);
            detail.length = len;
            let raw: RValue = redis::cmd("SSCAN")
                .arg(key)
                .arg(0)
                .arg("COUNT")
                .arg(200)
                .query_async(conn)
                .await?;
            let members: Vec<String> = parse_scan_items(raw).iter().map(rvalue_to_string).collect();
            detail.truncated = members.len() < len;
            detail.set_members = members;
        }
        "zset" => {
            let len: usize = redis::cmd("ZCARD").arg(key).query_async(conn).await.unwrap_or(0);
            detail.length = len;
            let pairs: Vec<(Vec<u8>, f64)> = redis::cmd("ZRANGE")
                .arg(key)
                .arg(0)
                .arg(199)
                .arg("WITHSCORES")
                .query_async(conn)
                .await?;
            detail.truncated = pairs.len() < len;
            detail.zset_entries = pairs
                .into_iter()
                .map(|(member, score)| RedisZSetEntry {
                    member: bytes_to_display(&member),
                    score,
                })
                .collect();
        }
        _ => {}
    }

    Ok(detail)
}

pub async fn get_redis_key_detail(
    state: &AppState,
    conn_id: &str,
    db: u8,
    key: &str,
) -> Result<RedisKeyDetail> {
    let start = Instant::now();
    let (mut conn, _) = state.get_redis_conn(conn_id, db).await?;

    let mut detail = match read_key_detail_with_conn(&mut conn, key).await {
        Ok(d) => d,
        Err(err) => {
            let is_net = err
                .downcast_ref::<redis::RedisError>()
                .is_some_and(is_conn_error);
            if is_net {
                state.invalidate_redis_conn(conn_id, db).await;
                let (mut retry_conn, _) = state.get_redis_conn(conn_id, db).await?;
                read_key_detail_with_conn(&mut retry_conn, key).await?
            } else {
                return Err(err);
            }
        }
    };

    detail.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(detail)
}

fn ensure_writable(read_only: bool, env: &EnvType, force_prod: bool, op: &str) -> Result<()> {
    if read_only {
        return Err(anyhow!(
            "当前 Redis 连接已开启「只读保护」，已拦截写操作（{op}）。如需修改请先解除只读锁定。"
        ));
    }
    if *env == EnvType::Prod && !force_prod {
        return Err(anyhow!("CONFIRM_PROD:{op}"));
    }
    Ok(())
}

pub async fn set_redis_string(
    state: &AppState,
    conn_id: &str,
    db: u8,
    key: &str,
    value: &str,
    ttl: Option<i64>,
    force_prod: bool,
) -> Result<()> {
    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    ensure_writable(stored.read_only, &stored.env, force_prod, &format!("SET {key}"))?;

    let write_res: std::result::Result<(), redis::RedisError> =
        if let Some(secs) = ttl.filter(|&t| t > 0) {
            redis::cmd("SET")
                .arg(key)
                .arg(value)
                .arg("EX")
                .arg(secs)
                .query_async(&mut conn)
                .await
        } else {
            let res: std::result::Result<(), redis::RedisError> = redis::cmd("SET")
                .arg(key)
                .arg(value)
                .arg("KEEPTTL")
                .query_async(&mut conn)
                .await;
            match res {
                Ok(()) => Ok(()),
                Err(e) if e.to_string().to_ascii_lowercase().contains("syntax error") => {
                    // 兼容 Redis 5.x（不支持 KEEPTTL）：回退读取 PTTL 后按 PX 写回
                    let pttl: i64 = redis::cmd("PTTL")
                        .arg(key)
                        .query_async(&mut conn)
                        .await
                        .unwrap_or(-1);
                    if pttl > 0 {
                        redis::cmd("SET")
                            .arg(key)
                            .arg(value)
                            .arg("PX")
                            .arg(pttl)
                            .query_async(&mut conn)
                            .await
                    } else {
                        redis::cmd("SET").arg(key).arg(value).query_async(&mut conn).await
                    }
                }
                Err(e) => Err(e),
            }
        };

    if let Err(err) = write_res {
        if is_conn_error(&err) {
            state.invalidate_redis_conn(conn_id, db).await;
        }
        return Err(err).context("SET 写入失败");
    }
    Ok(())
}

pub async fn create_redis_key(
    state: &AppState,
    conn_id: &str,
    db: u8,
    key: &str,
    key_type: &str,
    value: &str,
    field: Option<String>,
    score: Option<f64>,
    ttl: Option<i64>,
    force_prod: bool,
) -> Result<()> {
    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    ensure_writable(stored.read_only, &stored.env, force_prod, &format!("新建 Key {key}"))?;

    let res: std::result::Result<(), redis::RedisError> = match key_type {
        "string" => redis::cmd("SET").arg(key).arg(value).query_async(&mut conn).await,
        "hash" => {
            let f = field.unwrap_or_else(|| "field1".into());
            redis::cmd("HSET")
                .arg(key)
                .arg(f)
                .arg(value)
                .query_async(&mut conn)
                .await
        }
        "list" => redis::cmd("RPUSH").arg(key).arg(value).query_async(&mut conn).await,
        "set" => redis::cmd("SADD").arg(key).arg(value).query_async(&mut conn).await,
        "zset" => {
            redis::cmd("ZADD")
                .arg(key)
                .arg(score.unwrap_or(1.0))
                .arg(value)
                .query_async(&mut conn)
                .await
        }
        other => return Err(anyhow!("不支持的 Redis 类型: {other}")),
    };

    if let Err(err) = res {
        if is_conn_error(&err) {
            state.invalidate_redis_conn(conn_id, db).await;
        }
        return Err(err).context("新建 Key 失败");
    }

    if let Some(secs) = ttl.filter(|&t| t > 0) {
        let _: () = redis::cmd("EXPIRE").arg(key).arg(secs).query_async(&mut conn).await?;
    }
    Ok(())
}

pub async fn update_redis_ttl(
    state: &AppState,
    conn_id: &str,
    db: u8,
    key: &str,
    ttl: i64,
    force_prod: bool,
) -> Result<()> {
    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    ensure_writable(stored.read_only, &stored.env, force_prod, &format!("修改 TTL {key}"))?;
    let res: std::result::Result<(), redis::RedisError> = if ttl < 0 {
        redis::cmd("PERSIST").arg(key).query_async(&mut conn).await
    } else {
        redis::cmd("EXPIRE").arg(key).arg(ttl).query_async(&mut conn).await
    };
    if let Err(err) = res {
        if is_conn_error(&err) {
            state.invalidate_redis_conn(conn_id, db).await;
        }
        return Err(err).context("更新 TTL 失败");
    }
    Ok(())
}

pub async fn delete_redis_keys(
    state: &AppState,
    conn_id: &str,
    db: u8,
    keys: Vec<String>,
    force_prod: bool,
) -> Result<u64> {
    if keys.is_empty() {
        return Ok(0);
    }
    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    ensure_writable(
        stored.read_only,
        &stored.env,
        force_prod,
        &format!("删除 {} 个 Key", keys.len()),
    )?;
    let mut cmd = redis::cmd("DEL");
    for k in &keys {
        cmd.arg(k);
    }
    match cmd.query_async::<u64>(&mut conn).await {
        Ok(deleted) => Ok(deleted),
        Err(err) => {
            if is_conn_error(&err) {
                state.invalidate_redis_conn(conn_id, db).await;
            }
            Err(err).context("删除 Key 失败")
        }
    }
}

pub async fn mutate_redis_collection(
    state: &AppState,
    conn_id: &str,
    db: u8,
    key: &str,
    op: &str,
    arg1: &str,
    arg2: Option<String>,
    score: Option<f64>,
    force_prod: bool,
) -> Result<()> {
    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    ensure_writable(stored.read_only, &stored.env, force_prod, &format!("{op} {key}"))?;

    let res: std::result::Result<(), redis::RedisError> = match op {
        "hset" => {
            redis::cmd("HSET")
                .arg(key)
                .arg(arg1)
                .arg(arg2.unwrap_or_default())
                .query_async(&mut conn)
                .await
        }
        "hdel" => redis::cmd("HDEL").arg(key).arg(arg1).query_async(&mut conn).await,
        "rpush" => redis::cmd("RPUSH").arg(key).arg(arg1).query_async(&mut conn).await,
        "lset" => {
            let idx: i64 = arg1.parse().context("List 索引无效")?;
            redis::cmd("LSET")
                .arg(key)
                .arg(idx)
                .arg(arg2.unwrap_or_default())
                .query_async(&mut conn)
                .await
        }
        "sadd" => redis::cmd("SADD").arg(key).arg(arg1).query_async(&mut conn).await,
        "srem" => redis::cmd("SREM").arg(key).arg(arg1).query_async(&mut conn).await,
        "zadd" => {
            redis::cmd("ZADD")
                .arg(key)
                .arg(score.unwrap_or(0.0))
                .arg(arg1)
                .query_async(&mut conn)
                .await
        }
        "zrem" => redis::cmd("ZREM").arg(key).arg(arg1).query_async(&mut conn).await,
        other => return Err(anyhow!("未知集合操作: {other}")),
    };
    if let Err(err) = res {
        if is_conn_error(&err) {
            state.invalidate_redis_conn(conn_id, db).await;
        }
        return Err(err).context("修改集合元素失败");
    }
    Ok(())
}

pub async fn execute_redis_command(
    state: &AppState,
    conn_id: &str,
    db: u8,
    raw_command: &str,
    force_dangerous: bool,
) -> Result<RedisCommandResult> {
    let start = Instant::now();
    let args = split_redis_args(raw_command)?;
    if args.is_empty() {
        return Err(anyhow!("请输入 Redis 命令"));
    }

    let (mut conn, stored) = state.get_redis_conn(conn_id, db).await?;
    let audit = analyze_redis_command(&args, stored.read_only, &stored.env);

    match audit.level {
        SqlRiskLevel::ReadOnlyBlocked => {
            return Err(anyhow!(audit.reason.unwrap_or_else(|| "只读模式拦截".into())));
        }
        SqlRiskLevel::Dangerous if !force_dangerous => {
            return Ok(RedisCommandResult {
                output: String::new(),
                elapsed_ms: 0,
                requires_confirm: true,
                danger_reason: audit.reason,
            });
        }
        _ => {}
    }

    let exec_res = async {
        let mut cmd = redis::cmd(&args[0]);
        for a in &args[1..] {
            cmd.arg(a);
        }
        match cmd.query_async::<RValue>(&mut conn).await {
            Ok(val) => Ok::<String, anyhow::Error>(format_redis_value(&val, 0)),
            Err(err) => {
                if is_conn_error(&err) {
                    state.invalidate_redis_conn(conn_id, db).await;
                }
                Err(err.into())
            }
        }
    }
    .await;

    let elapsed = start.elapsed().as_millis() as u64;
    let _ = state.storage.append_history(HistoryItem {
        id: Uuid::new_v4().to_string(),
        connection_id: stored.id.clone(),
        connection_name: stored.name.clone(),
        db_type: DbType::Redis,
        env: stored.env.clone(),
        target: format!("db{db}"),
        command: raw_command.trim().chars().take(1200).collect(),
        elapsed_ms: elapsed,
        ok: exec_res.is_ok(),
        error_message: exec_res.as_ref().err().map(|e| format!("{e:#}")),
        created_at: Utc::now().to_rfc3339(),
    });

    let output = exec_res?;
    Ok(RedisCommandResult {
        output,
        elapsed_ms: elapsed,
        requires_confirm: false,
        danger_reason: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_args_with_quotes_and_escapes() {
        let args = split_redis_args(r#"SET "user:1001" "{\"name\":\"Alice\"}""#).unwrap();
        assert_eq!(args, vec!["SET", "user:1001", r#"{"name":"Alice"}"#]);
    }

    #[test]
    fn bytes_to_display_handles_utf8_and_binary() {
        assert_eq!(bytes_to_display("你好 Redis".as_bytes()), "你好 Redis");
        let bin = vec![0xac, 0xed, 0x00, 0x05, 0xff];
        let out = bytes_to_display(&bin);
        assert!(out.starts_with("[BINARY 5 bytes] 0xaced0005ff"));
    }
}
