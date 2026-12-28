use crate::models::{EnvType, SqlRiskLevel};

#[derive(Debug, Clone)]
pub struct AuditResult {
    pub level: SqlRiskLevel,
    pub reason: Option<String>,
}

impl AuditResult {
    pub fn safe() -> Self {
        Self {
            level: SqlRiskLevel::Safe,
            reason: None,
        }
    }

    pub fn blocked(reason: impl Into<String>) -> Self {
        Self {
            level: SqlRiskLevel::ReadOnlyBlocked,
            reason: Some(reason.into()),
        }
    }

    pub fn dangerous(reason: impl Into<String>) -> Self {
        Self {
            level: SqlRiskLevel::Dangerous,
            reason: Some(reason.into()),
        }
    }
}

/// 剥离普通 SQL 注释（--、#、/* */），展开 MySQL 条件注释（/*!50000 ... */），
/// 并将字符串字面量替换为空占位符，防止绕过与误判
pub fn strip_sql_comments_and_strings(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut cond_depth: usize = 0;

    while i < len {
        let ch = chars[i];
        // Line comment: -- or #
        if (ch == '-' && i + 1 < len && chars[i + 1] == '-') || ch == '#' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Conditional comment closing */ when inside /*! ... */
        if cond_depth > 0 && ch == '*' && i + 1 < len && chars[i + 1] == '/' {
            cond_depth -= 1;
            i += 2;
            out.push(' ');
            continue;
        }
        // MySQL conditional comment /*! or /*!50000 ... */ -> 展开内部语句防止绕过
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            if i + 2 < len && chars[i + 2] == '!' {
                i += 3;
                let mut digits = 0;
                while i < len && digits < 6 && chars[i].is_ascii_digit() {
                    i += 1;
                    digits += 1;
                }
                cond_depth += 1;
                out.push(' ');
                continue;
            }
            // Normal block comment /* ... */
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(len);
            out.push(' ');
            continue;
        }
        // String literal '...' or "..."
        if ch == '\'' || ch == '"' {
            let quote = ch;
            i += 1;
            while i < len {
                if chars[i] == '\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    if i + 1 < len && chars[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(" '' ");
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

fn split_statements(cleaned: &str) -> Vec<&str> {
    cleaned
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn normalize_spaces_upper(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

fn tokenize_upper_words(upper: &str) -> Vec<&str> {
    upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .collect()
}

fn has_locking_or_outfile(normalized_upper: &str) -> bool {
    normalized_upper.contains("INTO OUTFILE")
        || normalized_upper.contains("INTO DUMPFILE")
        || normalized_upper.contains("FOR UPDATE")
        || normalized_upper.contains("FOR SHARE")
        || normalized_upper.contains("LOCK IN SHARE MODE")
}

fn has_trivial_where_true(stmt_upper: &str) -> bool {
    let compact: String = stmt_upper.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("WHERE1=1")
        || compact.contains("WHERETRUE")
        || compact.ends_with("WHERE1")
}

fn detect_cte_write_verb<'a>(words: &[&'a str]) -> Option<&'a str> {
    const WRITE_OR_DDL_KEYWORDS: &[&str] = &[
        "INSERT", "UPDATE", "DELETE", "REPLACE", "DROP", "TRUNCATE", "ALTER", "CREATE", "RENAME",
        "MERGE", "CALL", "LOAD", "GRANT", "REVOKE", "LOCK", "UNLOCK", "SET",
    ];
    words
        .iter()
        .copied()
        .find(|w| WRITE_OR_DDL_KEYWORDS.contains(w))
}

pub fn analyze_sql(sql: &str, read_only: bool, env: &EnvType) -> AuditResult {
    let cleaned = strip_sql_comments_and_strings(sql);
    let stmts = split_statements(&cleaned);
    if stmts.is_empty() {
        return AuditResult::safe();
    }

    const READ_ONLY_PREFIXES: &[&str] = &[
        "SELECT", "SHOW", "DESC", "DESCRIBE", "EXPLAIN", "USE", "HELP",
    ];

    for stmt in &stmts {
        let trimmed = stmt.trim_start_matches(|c: char| c == '(' || c.is_whitespace());
        let normalized = normalize_spaces_upper(trimmed);
        let words = tokenize_upper_words(&normalized);
        let first_word = words.first().copied().unwrap_or("");

        let cte_write = if first_word == "WITH" {
            detect_cte_write_verb(&words)
        } else {
            None
        };

        let is_read_only_stmt = if first_word == "WITH" {
            cte_write.is_none() && !has_locking_or_outfile(&normalized)
        } else {
            READ_ONLY_PREFIXES.contains(&first_word) && !has_locking_or_outfile(&normalized)
        };

        if read_only && !is_read_only_stmt {
            let blocked_verb = cte_write.unwrap_or(first_word);
            let reason = if has_locking_or_outfile(&normalized) {
                format!(
                    "当前连接已开启「只读保护」，已拦截含加锁读或导出子句的查询（{}）。",
                    blocked_verb
                )
            } else {
                format!(
                    "当前连接已开启「只读保护」，已拦截写操作（{}）。如需执行请先解除只读锁定。",
                    blocked_verb
                )
            };
            return AuditResult::blocked(reason);
        }
    }

    // 危险语句检测（即便关闭只读保护也要求二次确认）
    let mut danger_reasons: Vec<String> = Vec::new();
    for stmt in &stmts {
        let trimmed = stmt.trim_start_matches(|c: char| c == '(' || c.is_whitespace());
        let upper = normalize_spaces_upper(trimmed);
        let tokens = tokenize_upper_words(&upper);
        let first_word = tokens.first().copied().unwrap_or("");
        let effective_verb = if first_word == "WITH" {
            detect_cte_write_verb(&tokens).unwrap_or(first_word)
        } else {
            first_word
        };

        match effective_verb {
            "DROP" => danger_reasons.push("包含 DROP 删除库/表/对象操作（不可逆）".into()),
            "TRUNCATE" => danger_reasons.push("包含 TRUNCATE 清空整表操作（不可逆）".into()),
            "ALTER" => danger_reasons.push("包含 ALTER 修改表结构操作".into()),
            "RENAME" => danger_reasons.push("包含 RENAME 重命名表操作".into()),
            "DELETE" => {
                if !tokens.contains(&"WHERE") {
                    danger_reasons.push("DELETE 语句缺少 WHERE 条件，将删除整张表数据！".into());
                } else if has_trivial_where_true(&upper) {
                    danger_reasons.push("DELETE 语句疑似包含恒真条件 WHERE 1=1，将删除全表！".into());
                } else if *env == EnvType::Prod {
                    danger_reasons.push("正在对【生产环境】执行 DELETE 写入操作".into());
                }
            }
            "UPDATE" => {
                if !tokens.contains(&"WHERE") {
                    danger_reasons.push("UPDATE 语句缺少 WHERE 条件，将更新整张表数据！".into());
                } else if has_trivial_where_true(&upper) {
                    danger_reasons.push("UPDATE 语句疑似包含恒真条件 WHERE 1=1，将更新全表！".into());
                } else if *env == EnvType::Prod {
                    danger_reasons.push("正在对【生产环境】执行 UPDATE 写入操作".into());
                }
            }
            "INSERT" | "REPLACE" if *env == EnvType::Prod => {
                danger_reasons.push(format!("正在对【生产环境】执行 {} 写入操作", effective_verb));
            }
            _ => {}
        }
    }

    if !danger_reasons.is_empty() {
        danger_reasons.dedup();
        return AuditResult::dangerous(danger_reasons.join("；"));
    }

    AuditResult::safe()
}

pub fn audit_table_clause(full_select_sql: &str, env: &EnvType) -> AuditResult {
    let cleaned = strip_sql_comments_and_strings(full_select_sql);
    let stmts = split_statements(&cleaned);
    if stmts.len() != 1 {
        return AuditResult::blocked("查询子句不允许包含多条语句");
    }
    analyze_sql(full_select_sql, true, env)
}

pub fn analyze_redis_command(args: &[String], read_only: bool, env: &EnvType) -> AuditResult {
    if args.is_empty() {
        return AuditResult::safe();
    }
    let cmd = args[0].to_uppercase();
    let sub = args.get(1).map(|s| s.to_uppercase()).unwrap_or_default();

    const READ_ONLY_CMDS: &[&str] = &[
        "PING", "ECHO", "INFO", "DBSIZE", "TYPE", "TTL", "PTTL", "EXISTS", "GET", "MGET",
        "STRLEN", "GETRANGE", "HGET", "HMGET", "HGETALL", "HKEYS", "HVALS", "HLEN",
        "HEXISTS", "HSCAN", "LRANGE", "LLEN", "LINDEX", "SMEMBERS", "SCARD", "SISMEMBER",
        "SSCAN", "ZRANGE", "ZREVRANGE", "ZCARD", "ZSCORE", "ZRANK", "ZSCAN", "SCAN",
        "SELECT", "TIME", "OBJECT",
    ];

    let is_ro = READ_ONLY_CMDS.contains(&cmd.as_str())
        || (cmd == "CONFIG" && sub == "GET")
        || (cmd == "CLIENT" && sub == "LIST");

    if read_only && !is_ro {
        return AuditResult::blocked(format!(
            "当前 Redis 连接已开启「只读保护」，已拦截命令 `{cmd}`。如需执行请先解除只读锁定。"
        ));
    }

    match cmd.as_str() {
        "FLUSHDB" | "FLUSHALL" => AuditResult::dangerous(format!(
            "极高危命令 `{cmd}` 将清空 Redis 数据，请二次确认！"
        )),
        "SHUTDOWN" => AuditResult::dangerous("`SHUTDOWN` 将关闭远程 Redis 服务，请二次确认！"),
        "KEYS" => AuditResult::dangerous(
            "直接执行 `KEYS` 在大数据量下会阻塞线上 Redis 主线程，建议使用左侧 SCAN 扫描；确定要强制执行吗？",
        ),
        "DEL" | "UNLINK" if *env == EnvType::Prod => {
            AuditResult::dangerous(format!("正在对【生产环境】执行 `{cmd}` 删除 Key 操作"))
        }
        "SET" | "HSET" | "HDEL" | "LPUSH" | "RPUSH" | "SADD" | "SREM" | "ZADD" | "ZREM"
        | "EXPIRE" | "PERSIST" | "RENAME"
            if *env == EnvType::Prod =>
        {
            AuditResult::dangerous(format!("正在对【生产环境】执行 `{cmd}` 写入操作"))
        }
        _ => AuditResult::safe(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_blocks_writes_even_with_comments() {
        let res = analyze_sql(
            "/* select */ -- comment\nDELETE FROM users WHERE id = 1",
            true,
            &EnvType::Prod,
        );
        assert_eq!(res.level, SqlRiskLevel::ReadOnlyBlocked);
    }

    #[test]
    fn string_literal_does_not_trigger_false_positive() {
        let res = analyze_sql(
            "SELECT * FROM logs WHERE msg = 'DROP TABLE users; DELETE FROM orders'",
            true,
            &EnvType::Prod,
        );
        assert_eq!(res.level, SqlRiskLevel::Safe);
    }

    #[test]
    fn delete_without_where_is_dangerous() {
        let res = analyze_sql("DELETE FROM temp_items;", false, &EnvType::Test);
        assert_eq!(res.level, SqlRiskLevel::Dangerous);
    }

    #[test]
    fn delete_with_where_on_test_is_safe() {
        let res = analyze_sql("DELETE FROM temp_items WHERE id = 10;", false, &EnvType::Test);
        assert_eq!(res.level, SqlRiskLevel::Safe);
    }

    #[test]
    fn redis_read_only_and_flush_guards() {
        let ro = analyze_redis_command(&["SET".into(), "a".into(), "1".into()], true, &EnvType::Test);
        assert_eq!(ro.level, SqlRiskLevel::ReadOnlyBlocked);

        let flush = analyze_redis_command(&["FLUSHALL".into()], false, &EnvType::Test);
        assert_eq!(flush.level, SqlRiskLevel::Dangerous);

        let get_ro = analyze_redis_command(&["GET".into(), "a".into()], true, &EnvType::Prod);
        assert_eq!(get_ro.level, SqlRiskLevel::Safe);
    }

    #[test]
    fn conditional_comment_cannot_bypass_read_only() {
        let ro = analyze_sql("/*!50000 DROP TABLE users */", true, &EnvType::Prod);
        assert_eq!(ro.level, SqlRiskLevel::ReadOnlyBlocked);

        let danger = analyze_sql("/*!50000 DROP TABLE users */", false, &EnvType::Test);
        assert_eq!(danger.level, SqlRiskLevel::Dangerous);
    }

    #[test]
    fn cte_select_allowed_in_read_only() {
        let res = analyze_sql("WITH t AS (SELECT 1) SELECT * FROM t", true, &EnvType::Prod);
        assert_eq!(res.level, SqlRiskLevel::Safe);
    }

    #[test]
    fn cte_with_delete_blocked_in_read_only() {
        let res = analyze_sql(
            "WITH t AS (SELECT id FROM a) DELETE FROM a WHERE id IN (SELECT id FROM t)",
            true,
            &EnvType::Prod,
        );
        assert_eq!(res.level, SqlRiskLevel::ReadOnlyBlocked);
    }

    #[test]
    fn select_for_update_blocked_in_read_only() {
        let res = analyze_sql(
            "SELECT * FROM orders WHERE id = 1 FOR   UPDATE",
            true,
            &EnvType::Prod,
        );
        assert_eq!(res.level, SqlRiskLevel::ReadOnlyBlocked);
    }
}
