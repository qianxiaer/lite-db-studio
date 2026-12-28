use crate::crypto::{decrypt_with_key, encrypt_with_key, get_or_create_key_in};
use crate::models::{
    ConnectionDto, ConnectionInput, ConnectionOrderEntry, HistoryItem, StoredConnection,
};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

const MAX_HISTORY_ITEMS: usize = 200;

pub struct Storage {
    dir: PathBuf,
    key: [u8; 32],
    lock: Mutex<()>,
}

impl Storage {
    pub fn init_default() -> Result<Self> {
        let base = dirs::config_dir()
            .ok_or_else(|| anyhow!("无法定位系统配置目录"))?
            .join("LiteDBStudio");
        Self::init_in(base)
    }

    pub fn init_in(dir: PathBuf) -> Result<Self> {
        let key = get_or_create_key_in(&dir)?;
        Ok(Self {
            dir,
            key,
            lock: Mutex::new(()),
        })
    }

    fn connections_path(&self) -> PathBuf {
        self.dir.join("connections.json")
    }

    fn history_path(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    fn write_atomic(path: &Path, content: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("创建存储目录失败")?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, content).context("写入临时文件失败")?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp, path).context("提交配置文件失败")?;
        Ok(())
    }

    fn load_stored_connections(&self) -> Result<Vec<StoredConnection>> {
        let p = self.connections_path();
        if !p.exists() {
            return Ok(Vec::new());
        }
        let txt = fs::read_to_string(&p).context("读取连接配置失败")?;
        if txt.trim().is_empty() {
            return Ok(Vec::new());
        }
        let items: Vec<StoredConnection> =
            serde_json::from_str(&txt).context("解析 connections.json 失败")?;
        Ok(items)
    }

    pub fn list_connections(&self) -> Result<Vec<ConnectionDto>> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let items = self.load_stored_connections()?;
        Ok(items.iter().map(ConnectionDto::from).collect())
    }

    pub fn get_stored_connection(&self, id: &str) -> Result<StoredConnection> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let items = self.load_stored_connections()?;
        items
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| anyhow!("未找到指定连接: {id}"))
    }

    pub fn decrypt_password(&self, conn: &StoredConnection) -> Result<String> {
        match &conn.encrypted_password {
            Some(enc) if !enc.is_empty() => decrypt_with_key(&self.key, enc),
            _ => Ok(String::new()),
        }
    }

    pub fn save_connection(&self, input: ConnectionInput) -> Result<ConnectionDto> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let mut items = self.load_stored_connections()?;
        let now = Utc::now().to_rfc3339();

        let id = input
            .id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let existing_idx = items.iter().position(|c| c.id == id);
        let encrypted_password = match input.password {
            Some(ref pwd) if !pwd.is_empty() => Some(encrypt_with_key(&self.key, pwd)?),
            _ => {
                if input.keep_password {
                    existing_idx.and_then(|idx| items[idx].encrypted_password.clone())
                } else {
                    None
                }
            }
        };

        let created_at = existing_idx
            .map(|idx| items[idx].created_at.clone())
            .unwrap_or_else(|| now.clone());

        let stored = StoredConnection {
            id: id.clone(),
            name: input.name.trim().to_string(),
            db_type: input.db_type,
            env: input.env,
            group: input.group.trim().to_string(),
            host: input.host.trim().to_string(),
            port: input.port,
            username: input.username.trim().to_string(),
            encrypted_password,
            database: input.database.trim().to_string(),
            redis_db: input.redis_db,
            use_tls: input.use_tls,
            tls_insecure: input.tls_insecure,
            connect_timeout_secs: input.connect_timeout_secs.clamp(2, 60),
            read_only: input.read_only,
            created_at,
            updated_at: now,
        };

        let dto = ConnectionDto::from(&stored);
        if let Some(idx) = existing_idx {
            items[idx] = stored;
        } else {
            items.push(stored);
        }

        let json = serde_json::to_string_pretty(&items)?;
        Self::write_atomic(&self.connections_path(), &json)?;
        Ok(dto)
    }

    pub fn set_read_only(&self, id: &str, read_only: bool) -> Result<ConnectionDto> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let mut items = self.load_stored_connections()?;
        let target = items
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| anyhow!("未找到指定连接: {id}"))?;
        target.read_only = read_only;
        target.updated_at = Utc::now().to_rfc3339();
        let dto = ConnectionDto::from(&*target);
        let json = serde_json::to_string_pretty(&items)?;
        Self::write_atomic(&self.connections_path(), &json)?;
        Ok(dto)
    }

    pub fn delete_connection(&self, id: &str) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let mut items = self.load_stored_connections()?;
        let before = items.len();
        items.retain(|c| c.id != id);
        if items.len() == before {
            return Err(anyhow!("未找到指定连接: {id}"));
        }
        let json = serde_json::to_string_pretty(&items)?;
        Self::write_atomic(&self.connections_path(), &json)?;
        Ok(())
    }

    pub fn reorder_connections(
        &self,
        entries: Vec<ConnectionOrderEntry>,
    ) -> Result<Vec<ConnectionDto>> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let items = self.load_stored_connections()?;
        let original_ids: Vec<String> = items.iter().map(|c| c.id.clone()).collect();
        let mut by_id: HashMap<String, StoredConnection> =
            items.into_iter().map(|c| (c.id.clone(), c)).collect();

        let now = Utc::now().to_rfc3339();
        let mut reordered: Vec<StoredConnection> = Vec::with_capacity(original_ids.len());

        for entry in entries {
            if let Some(mut conn) = by_id.remove(&entry.id) {
                let next_group = entry.group.trim().to_string();
                if conn.group != next_group {
                    conn.group = next_group;
                    conn.updated_at = now.clone();
                }
                reordered.push(conn);
            }
        }

        // 未包含在 entries 中的连接按原顺序保底追加，防止竞态丢失
        for id in original_ids {
            if let Some(conn) = by_id.remove(&id) {
                reordered.push(conn);
            }
        }

        let dtos: Vec<ConnectionDto> = reordered.iter().map(ConnectionDto::from).collect();
        let json = serde_json::to_string_pretty(&reordered)?;
        Self::write_atomic(&self.connections_path(), &json)?;
        Ok(dtos)
    }

    pub fn list_history(&self, connection_id: Option<&str>) -> Result<Vec<HistoryItem>> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let p = self.history_path();
        if !p.exists() {
            return Ok(Vec::new());
        }
        let txt = fs::read_to_string(&p).context("读取历史记录失败")?;
        if txt.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut items: Vec<HistoryItem> =
            serde_json::from_str(&txt).context("解析 history.json 失败")?;
        if let Some(cid) = connection_id {
            items.retain(|item| item.connection_id == cid);
        }
        Ok(items)
    }

    pub fn append_history(&self, item: HistoryItem) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        let p = self.history_path();
        let mut items: Vec<HistoryItem> = if p.exists() {
            let txt = fs::read_to_string(&p).unwrap_or_default();
            if txt.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str(&txt).unwrap_or_default()
            }
        } else {
            Vec::new()
        };
        items.insert(0, item);
        items.truncate(MAX_HISTORY_ITEMS);
        let json = serde_json::to_string_pretty(&items)?;
        Self::write_atomic(&p, &json)?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| anyhow!("存储锁异常"))?;
        Self::write_atomic(&self.history_path(), "[]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DbType, EnvType};

    #[test]
    fn save_edit_and_keep_password() {
        let dir = std::env::temp_dir().join(format!("litedb_store_test_{}", Uuid::new_v4()));
        let storage = Storage::init_in(dir.clone()).unwrap();

        let saved = storage
            .save_connection(ConnectionInput {
                id: None,
                name: "生产 MySQL".into(),
                db_type: DbType::Mysql,
                env: EnvType::Prod,
                group: "核心交易".into(),
                host: "10.0.1.8".into(),
                port: 3306,
                username: "ro_user".into(),
                password: Some("s3cr3t!".into()),
                keep_password: false,
                database: "orders".into(),
                redis_db: 0,
                use_tls: false,
                tls_insecure: false,
                connect_timeout_secs: 8,
                read_only: true,
            })
            .unwrap();
        assert!(saved.has_password);
        assert!(saved.read_only);

        // Edit without passing password -> keep_password = true
        let edited = storage
            .save_connection(ConnectionInput {
                id: Some(saved.id.clone()),
                name: "生产 MySQL 主库".into(),
                db_type: DbType::Mysql,
                env: EnvType::Prod,
                group: "核心交易".into(),
                host: "10.0.1.9".into(),
                port: 3306,
                username: "ro_user".into(),
                password: None,
                keep_password: true,
                database: "orders".into(),
                redis_db: 0,
                use_tls: false,
                tls_insecure: false,
                connect_timeout_secs: 10,
                read_only: true,
            })
            .unwrap();
        assert!(edited.has_password);

        let stored = storage.get_stored_connection(&saved.id).unwrap();
        assert_eq!(storage.decrypt_password(&stored).unwrap(), "s3cr3t!");

        storage.delete_connection(&saved.id).unwrap();
        assert!(storage.list_connections().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reorder_connections_updates_order_and_group() {
        let dir = std::env::temp_dir().join(format!("litedb_reorder_test_{}", Uuid::new_v4()));
        let storage = Storage::init_in(dir.clone()).unwrap();

        let make_input = |name: &str, group: &str| ConnectionInput {
            id: None,
            name: name.into(),
            db_type: DbType::Mysql,
            env: EnvType::Test,
            group: group.into(),
            host: "127.0.0.1".into(),
            port: 3306,
            username: "root".into(),
            password: Some("pwd123".into()),
            keep_password: false,
            database: String::new(),
            redis_db: 0,
            use_tls: false,
            tls_insecure: false,
            connect_timeout_secs: 8,
            read_only: false,
        };

        let c1 = storage.save_connection(make_input("A", "G1")).unwrap();
        let c2 = storage.save_connection(make_input("B", "G1")).unwrap();
        let c3 = storage.save_connection(make_input("C", "G2")).unwrap();

        // 只传 c3(移入 G1) 与 c1，c2 应自动按原顺序保留在末尾且密码完好
        let reordered = storage
            .reorder_connections(vec![
                ConnectionOrderEntry {
                    id: c3.id.clone(),
                    group: "G1".into(),
                },
                ConnectionOrderEntry {
                    id: c1.id.clone(),
                    group: "G1".into(),
                },
            ])
            .unwrap();

        let names: Vec<&str> = reordered.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["C", "A", "B"]);
        assert_eq!(reordered[0].group, "G1");
        let stored_c3 = storage.get_stored_connection(&c3.id).unwrap();
        assert_eq!(storage.decrypt_password(&stored_c3).unwrap(), "pwd123");

        let _ = fs::remove_dir_all(&dir);
    }
}
