use crate::models::{ConnectionInput, DbType, StoredConnection};
use crate::storage::Storage;
use anyhow::{anyhow, Context, Result};
use mysql_async::{OptsBuilder, Pool, PoolConstraints, PoolOpts, SslOpts};
use redis::aio::MultiplexedConnection;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::Mutex;

pub struct AppState {
    pub storage: Storage,
    mysql_pools: Mutex<HashMap<String, Pool>>,
    redis_clients: Mutex<HashMap<String, redis::Client>>,
    redis_conns: Mutex<HashMap<(String, u8), MultiplexedConnection>>,
    running_mysql_queries: Mutex<HashMap<String, (String, u32)>>,
}

impl AppState {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            mysql_pools: Mutex::new(HashMap::new()),
            redis_clients: Mutex::new(HashMap::new()),
            redis_conns: Mutex::new(HashMap::new()),
            running_mysql_queries: Mutex::new(HashMap::new()),
        }
    }

    pub async fn evict_connection(&self, conn_id: &str) {
        let old_pool = {
            let mut map = self.mysql_pools.lock().await;
            map.remove(conn_id)
        };
        if let Some(pool) = old_pool {
            let _ = pool.disconnect().await;
        }
        {
            let mut rmap = self.redis_clients.lock().await;
            rmap.remove(conn_id);
        }
        {
            let mut conns = self.redis_conns.lock().await;
            conns.retain(|(cid, _), _| cid != conn_id);
        }
    }

    pub fn build_mysql_opts(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
        database: &str,
        use_tls: bool,
        tls_insecure: bool,
        _timeout_secs: u64,
    ) -> OptsBuilder {
        let pool_opts = PoolOpts::default()
            .with_constraints(PoolConstraints::new(0, 3).expect("valid pool constraints"))
            .with_inactive_connection_ttl(Duration::from_secs(30))
            .with_reset_connection(true);

        let mut opts = OptsBuilder::default()
            .ip_or_hostname(host)
            .tcp_port(port)
            .user(if username.is_empty() { None } else { Some(username) })
            .pass(if password.is_empty() { None } else { Some(password) })
            .db_name(if database.is_empty() { None } else { Some(database) })
            .pool_opts(pool_opts)
            .tcp_keepalive(Some(30_000u32));

        if use_tls {
            let ssl = SslOpts::default()
                .with_danger_accept_invalid_certs(tls_insecure)
                .with_danger_skip_domain_validation(tls_insecure);
            opts = opts.ssl_opts(ssl);
        }
        opts
    }

    pub fn build_redis_url(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
        db: u8,
        use_tls: bool,
        tls_insecure: bool,
    ) -> String {
        let scheme = if use_tls { "rediss" } else { "redis" };
        let auth = match (username.is_empty(), password.is_empty()) {
            (true, true) => String::new(),
            (true, false) => format!(":{}@", urlencoding::encode(password)),
            (false, true) => format!("{}@", urlencoding::encode(username)),
            (false, false) => format!(
                "{}:{}@",
                urlencoding::encode(username),
                urlencoding::encode(password)
            ),
        };
        let suffix = if use_tls && tls_insecure {
            "#insecure"
        } else {
            ""
        };
        format!("{scheme}://{auth}{host}:{port}/{db}{suffix}")
    }

    pub async fn get_mysql_pool(&self, conn_id: &str) -> Result<(Pool, StoredConnection)> {
        let stored = self.storage.get_stored_connection(conn_id)?;
        if stored.db_type != DbType::Mysql {
            return Err(anyhow!("目标连接不是 MySQL 类型"));
        }
        let mut pools = self.mysql_pools.lock().await;
        if let Some(pool) = pools.get(conn_id) {
            return Ok((pool.clone(), stored));
        }

        let password = self.storage.decrypt_password(&stored)?;
        let opts = Self::build_mysql_opts(
            &stored.host,
            stored.port,
            &stored.username,
            &password,
            &stored.database,
            stored.use_tls,
            stored.tls_insecure,
            stored.connect_timeout_secs,
        );
        let pool = Pool::new(opts);
        pools.insert(conn_id.to_string(), pool.clone());
        Ok((pool, stored))
    }

    pub async fn get_redis_client(&self, conn_id: &str) -> Result<(redis::Client, StoredConnection)> {
        let stored = self.storage.get_stored_connection(conn_id)?;
        if stored.db_type != DbType::Redis {
            return Err(anyhow!("目标连接不是 Redis 类型"));
        }
        let mut clients = self.redis_clients.lock().await;
        if let Some(client) = clients.get(conn_id) {
            return Ok((client.clone(), stored));
        }

        let password = self.storage.decrypt_password(&stored)?;
        let url = Self::build_redis_url(
            &stored.host,
            stored.port,
            &stored.username,
            &password,
            stored.redis_db,
            stored.use_tls,
            stored.tls_insecure,
        );
        let client = redis::Client::open(url)?;
        clients.insert(conn_id.to_string(), client.clone());
        Ok((client, stored))
    }

    pub async fn get_redis_conn(
        &self,
        conn_id: &str,
        db: u8,
    ) -> Result<(MultiplexedConnection, StoredConnection)> {
        let (client, stored) = self.get_redis_client(conn_id).await?;
        {
            let conns = self.redis_conns.lock().await;
            if let Some(conn) = conns.get(&(conn_id.to_string(), db)) {
                return Ok((conn.clone(), stored));
            }
        }

        let timeout = Duration::from_secs(stored.connect_timeout_secs.clamp(2, 60));
        let mut conn = tokio::time::timeout(timeout, client.get_multiplexed_async_connection())
            .await
            .map_err(|_| anyhow!("连接 Redis 超时（{} 秒），请检查 VPN 或端口", timeout.as_secs()))?
            .context("建立 Redis 连接失败")?;

        let _: () = tokio::time::timeout(
            timeout,
            redis::cmd("SELECT").arg(db).query_async(&mut conn),
        )
        .await
        .map_err(|_| anyhow!("切换 Redis DB {db} 超时"))?
        .with_context(|| format!("切换 Redis DB {db} 失败"))?;

        let mut conns = self.redis_conns.lock().await;
        conns.insert((conn_id.to_string(), db), conn.clone());
        Ok((conn, stored))
    }

    pub async fn invalidate_redis_conn(&self, conn_id: &str, db: u8) {
        let mut conns = self.redis_conns.lock().await;
        conns.remove(&(conn_id.to_string(), db));
    }

    pub async fn register_mysql_query(&self, query_id: String, conn_id: String, thread_id: u32) {
        let mut map = self.running_mysql_queries.lock().await;
        map.insert(query_id, (conn_id, thread_id));
    }

    pub async fn unregister_mysql_query(&self, query_id: &str) {
        let mut map = self.running_mysql_queries.lock().await;
        map.remove(query_id);
    }

    pub async fn get_mysql_query_target(&self, query_id: &str) -> Option<(String, u32)> {
        let map = self.running_mysql_queries.lock().await;
        map.get(query_id).cloned()
    }

    pub fn resolve_input_password(&self, input: &ConnectionInput) -> Result<String> {
        match &input.password {
            Some(p) if !p.is_empty() => Ok(p.clone()),
            _ => {
                if input.keep_password {
                    if let Some(id) = &input.id {
                        let stored = self.storage.get_stored_connection(id)?;
                        return self.storage.decrypt_password(&stored);
                    }
                }
                Ok(String::new())
            }
        }
    }
}
