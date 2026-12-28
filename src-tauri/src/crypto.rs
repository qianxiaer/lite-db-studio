use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use anyhow::{anyhow, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rand::RngCore;
use std::fs;
use std::path::{Path, PathBuf};

const PREFIX: &str = "v1:";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

pub fn get_or_create_key_in(dir: &Path) -> Result<[u8; KEY_LEN]> {
    fs::create_dir_all(dir).context("创建配置目录失败")?;
    let key_path: PathBuf = dir.join("master.key");
    if key_path.exists() {
        let content = fs::read_to_string(&key_path).context("读取 master.key 失败")?;
        let raw = B64
            .decode(content.trim())
            .context("解码 master.key 失败")?;
        if raw.len() != KEY_LEN {
            return Err(anyhow!("master.key 长度无效"));
        }
        let mut arr = [0u8; KEY_LEN];
        arr.copy_from_slice(&raw);
        return Ok(arr);
    }

    let mut key = [0u8; KEY_LEN];
    rand::thread_rng().fill_bytes(&mut key);
    let encoded = B64.encode(key);
    let tmp = dir.join("master.key.tmp");
    fs::write(&tmp, encoded).context("写入临时 master.key 失败")?;
    fs::rename(&tmp, &key_path).context("保存 master.key 失败")?;
    Ok(key)
}

pub fn encrypt_with_key(key: &[u8; KEY_LEN], plain: &str) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("密钥初始化失败"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plain.as_bytes())
        .map_err(|_| anyhow!("密码加密失败"))?;

    let mut combined = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(format!("{}{}", PREFIX, B64.encode(combined)))
}

pub fn decrypt_with_key(key: &[u8; KEY_LEN], encrypted: &str) -> Result<String> {
    let payload = encrypted
        .strip_prefix(PREFIX)
        .ok_or_else(|| anyhow!("不支持的加密格式"))?;
    let raw = B64.decode(payload).context("Base64 解码密文失败")?;
    if raw.len() <= NONCE_LEN {
        return Err(anyhow!("密文长度异常"));
    }
    let (nonce_bytes, ciphertext) = raw.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("密钥初始化失败"))?;
    let plain_bytes = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .map_err(|_| anyhow!("密码解密失败，master.key 可能已变更"))?;
    String::from_utf8(plain_bytes).context("解密结果非有效 UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encryption_works() {
        let mut key = [0u8; KEY_LEN];
        rand::thread_rng().fill_bytes(&mut key);
        let secret = "Prod#MySQL_2026!@#";
        let enc = encrypt_with_key(&key, secret).unwrap();
        assert!(enc.starts_with(PREFIX));
        assert_ne!(enc, secret);
        let dec = decrypt_with_key(&key, &enc).unwrap();
        assert_eq!(dec, secret);
    }

    #[test]
    fn key_persistence_works() {
        let dir = std::env::temp_dir().join(format!("litedb_key_test_{}", uuid::Uuid::new_v4()));
        let k1 = get_or_create_key_in(&dir).unwrap();
        let k2 = get_or_create_key_in(&dir).unwrap();
        assert_eq!(k1, k2);
        let _ = fs::remove_dir_all(&dir);
    }
}
