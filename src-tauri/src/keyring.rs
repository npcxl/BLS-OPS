//! 本机凭据存储（密钥永远留在 Rust 侧，绝不落入 SQLite 或回传前端）。
//!
//! - **Windows / Linux**：继续走系统凭据管理器（`keyring::Entry`），行为完全不变。
//! - **macOS**：采用应用私有目录（`~/Library/Application Support/ops-workbench/`，
//!   目录 `0700`、文件 `0600` 仅当前用户可读）的本地加密凭据库（Encrypt-then-MAC：
//!   SHA-256 CTR + HMAC-SHA256）+ 进程内存缓存。
//!
//!   为什么 macOS 不再逐条调旧版文件钥匙串：未用固定 Apple Developer ID 签名的本地开发
//!   或打包产物每次重编译都会改变代码签名哈希，macOS 钥匙串会令所有条目的「始终允许」失效，
//!   导致启动拉取模型列表、MCP 探测、SSH 重连与每次对话反复弹出系统登录密码框。

use anyhow::{anyhow, Result};

#[cfg(not(target_os = "macos"))]
use keyring::Entry;

#[cfg(not(target_os = "macos"))]
const SERVICE: &str = "ops-workbench";

// Git grants have their own access checks. Generic credential references (for
// example deployment secrets) must not be able to resolve, replace or delete one.
fn check_general_account(id: &str) -> Result<()> {
    anyhow::ensure!(
        !id.trim().to_ascii_lowercase().starts_with("git-grant:"),
        "Reserved credential"
    );
    Ok(())
}

pub fn save_secret(secret_id: &str, secret: &str) -> Result<String> {
    check_general_account(secret_id)?;
    save_entry(secret_id, secret)
}

pub fn read_secret(secret_id: &str) -> Result<String> {
    check_general_account(secret_id)?;
    read_entry(secret_id)
}

pub fn delete_secret(secret_id: &str) -> Result<()> {
    check_general_account(secret_id)?;
    delete_entry(secret_id)
}

pub(crate) fn save_git_secret(id: &str, secret: &str) -> Result<String> {
    save_entry(&format!("git-grant:{id}"), secret)
}

pub(crate) fn read_git_secret(id: &str) -> Result<String> {
    read_entry(&format!("git-grant:{id}"))
}

#[cfg(not(target_os = "macos"))]
fn save_entry(secret_id: &str, secret: &str) -> Result<String> {
    let entry = Entry::new(SERVICE, secret_id).map_err(|error| anyhow!(error.to_string()))?;
    entry
        .set_password(secret)
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(secret_id.to_string())
}

#[cfg(not(target_os = "macos"))]
fn read_entry(secret_id: &str) -> Result<String> {
    let entry = Entry::new(SERVICE, secret_id).map_err(|error| anyhow!(error.to_string()))?;
    entry
        .get_password()
        .map_err(|error| anyhow!(error.to_string()))
}

#[cfg(not(target_os = "macos"))]
fn delete_entry(secret_id: &str) -> Result<()> {
    let entry = Entry::new(SERVICE, secret_id).map_err(|error| anyhow!(error.to_string()))?;
    entry
        .delete_credential()
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn save_entry(secret_id: &str, secret: &str) -> Result<String> {
    local_vault::global_save(secret_id, secret)?;
    Ok(secret_id.to_string())
}

#[cfg(target_os = "macos")]
fn read_entry(secret_id: &str) -> Result<String> {
    local_vault::global_read(secret_id)
}

#[cfg(target_os = "macos")]
fn delete_entry(secret_id: &str) -> Result<()> {
    local_vault::global_delete(secret_id)
}

// A restored database may refer to a key that isn't on this device.
pub(crate) fn delete_git_secret(id: &str) -> Result<()> {
    let account = format!("git-grant:{id}");
    #[cfg(target_os = "macos")]
    return delete_entry(&account);
    #[cfg(not(target_os = "macos"))]
    match Entry::new(SERVICE, &account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(anyhow!(error.to_string())),
    }
}

/// 应用私有目录加密凭据库（macOS 运行时使用；全平台编译以便在任意系统上运行单测）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod local_vault {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    use anyhow::{anyhow, Context, Result};
    use sha2::{Digest, Sha256};

    const MAGIC: &[u8; 6] = b"BLSV1\0";
    const NONCE_LEN: usize = 16;
    const TAG_LEN: usize = 32;
    const HEADER_LEN: usize = MAGIC.len() + NONCE_LEN + TAG_LEN;
    const KEY_FILE: &str = "vault.key";
    const VAULT_FILE: &str = "vault.enc";

    static GLOBAL: OnceLock<Mutex<LocalVault>> = OnceLock::new();

    fn default_vault_dir() -> PathBuf {
        dirs::data_local_dir()
            .or_else(dirs::data_dir)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .join("ops-workbench")
    }

    fn global() -> &'static Mutex<LocalVault> {
        GLOBAL.get_or_init(|| Mutex::new(LocalVault::new(default_vault_dir())))
    }

    pub fn global_save(secret_id: &str, secret: &str) -> Result<()> {
        let mut vault = global().lock().map_err(|_| anyhow!("凭据库锁已损坏"))?;
        vault.save(secret_id, secret)
    }

    pub fn global_read(secret_id: &str) -> Result<String> {
        let mut vault = global().lock().map_err(|_| anyhow!("凭据库锁已损坏"))?;
        vault.read(secret_id)
    }

    pub fn global_delete(secret_id: &str) -> Result<()> {
        let mut vault = global().lock().map_err(|_| anyhow!("凭据库锁已损坏"))?;
        vault.delete(secret_id)
    }

    pub(super) struct LocalVault {
        dir: PathBuf,
        master_key: Option<[u8; 32]>,
        entries: Option<BTreeMap<String, String>>,
    }

    impl LocalVault {
        pub(super) fn new(dir: PathBuf) -> Self {
            Self {
                dir,
                master_key: None,
                entries: None,
            }
        }

        pub(super) fn read(&mut self, secret_id: &str) -> Result<String> {
            self.ensure_loaded()?;
            self.entries
                .as_ref()
                .and_then(|map| map.get(secret_id))
                .cloned()
                .ok_or_else(|| anyhow!("No matching entry found in secure storage"))
        }

        pub(super) fn save(&mut self, secret_id: &str, secret: &str) -> Result<()> {
            self.ensure_loaded()?;
            if let Some(map) = self.entries.as_mut() {
                map.insert(secret_id.to_string(), secret.to_string());
            }
            self.persist()
        }

        pub(super) fn delete(&mut self, secret_id: &str) -> Result<()> {
            self.ensure_loaded()?;
            let removed = self
                .entries
                .as_mut()
                .and_then(|map| map.remove(secret_id))
                .is_some();
            if removed {
                self.persist()?;
            }
            Ok(())
        }

        fn ensure_loaded(&mut self) -> Result<()> {
            if self.entries.is_some() {
                return Ok(());
            }
            let vault_path = self.dir.join(VAULT_FILE);
            if !vault_path.exists() {
                self.entries = Some(BTreeMap::new());
                return Ok(());
            }
            let key = self.load_or_create_key()?;
            let raw = fs::read(&vault_path)
                .with_context(|| format!("读取加密凭据库失败：{}", vault_path.display()))?;
            let plaintext = decrypt_blob(&key, &raw)?;
            let map: BTreeMap<String, String> =
                serde_json::from_slice(&plaintext).context("解析凭据库内容失败")?;
            self.entries = Some(map);
            Ok(())
        }

        fn persist(&mut self) -> Result<()> {
            ensure_private_dir(&self.dir)?;
            let key = self.load_or_create_key()?;
            let map = self
                .entries
                .as_ref()
                .ok_or_else(|| anyhow!("凭据库未初始化"))?;
            let plaintext = serde_json::to_vec(map).context("序列化凭据库失败")?;
            let blob = encrypt_blob(&key, &plaintext);
            write_private_atomic(&self.dir.join(VAULT_FILE), &blob)
        }

        fn load_or_create_key(&mut self) -> Result<[u8; 32]> {
            if let Some(key) = self.master_key {
                return Ok(key);
            }
            let key_path = self.dir.join(KEY_FILE);
            if key_path.exists() {
                let bytes = fs::read(&key_path)
                    .with_context(|| format!("读取凭据库主密钥失败：{}", key_path.display()))?;
                if bytes.len() != 32 {
                    return Err(anyhow!("凭据库主密钥长度异常"));
                }
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                self.master_key = Some(key);
                return Ok(key);
            }
            ensure_private_dir(&self.dir)?;
            let key = generate_master_key();
            write_private_atomic(&key_path, &key)?;
            self.master_key = Some(key);
            Ok(key)
        }
    }

    fn generate_master_key() -> [u8; 32] {
        // 使用两份 OS CSPRNG UUIDv4 经域分离 SHA-256 汇聚为 256-bit 主密钥。
        let mut hasher = Sha256::new();
        hasher.update(b"bls-ops-vault-master-v1");
        hasher.update(uuid::Uuid::new_v4().as_bytes());
        hasher.update(uuid::Uuid::new_v4().as_bytes());
        hasher.finalize().into()
    }

    fn derive_subkey(master_key: &[u8; 32], domain: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(domain);
        hasher.update(master_key);
        hasher.finalize().into()
    }

    fn hmac_sha256(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
        let mut ipad = [0x36u8; 64];
        let mut opad = [0x5cu8; 64];
        for i in 0..32 {
            ipad[i] ^= key[i];
            opad[i] ^= key[i];
        }
        let mut inner = Sha256::new();
        inner.update(ipad);
        for part in parts {
            inner.update(part);
        }
        let inner_digest = inner.finalize();

        let mut outer = Sha256::new();
        outer.update(opad);
        outer.update(inner_digest);
        outer.finalize().into()
    }

    fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&x, &y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    fn apply_keystream(enc_key: &[u8; 32], nonce: &[u8; NONCE_LEN], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for (block_idx, chunk) in data.chunks(32).enumerate() {
            let mut hasher = Sha256::new();
            hasher.update(enc_key);
            hasher.update(nonce);
            hasher.update((block_idx as u64).to_be_bytes());
            let stream = hasher.finalize();
            for (b, s) in chunk.iter().zip(stream.iter()) {
                out.push(b ^ s);
            }
        }
        out
    }

    pub(super) fn encrypt_blob(master_key: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
        let enc_key = derive_subkey(master_key, b"bls-ops-vault-enc-v1");
        let mac_key = derive_subkey(master_key, b"bls-ops-vault-mac-v1");
        let nonce: [u8; NONCE_LEN] = *uuid::Uuid::new_v4().as_bytes();
        let ciphertext = apply_keystream(&enc_key, &nonce, plaintext);
        let tag = hmac_sha256(&mac_key, &[MAGIC, &nonce, &ciphertext]);

        let mut blob = Vec::with_capacity(HEADER_LEN + ciphertext.len());
        blob.extend_from_slice(MAGIC);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&tag);
        blob.extend_from_slice(&ciphertext);
        blob
    }

    pub(super) fn decrypt_blob(master_key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>> {
        if blob.len() < HEADER_LEN || &blob[..MAGIC.len()] != MAGIC {
            return Err(anyhow!("凭据库格式无效或已损坏"));
        }
        let nonce_start = MAGIC.len();
        let tag_start = nonce_start + NONCE_LEN;
        let ct_start = tag_start + TAG_LEN;

        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&blob[nonce_start..tag_start]);
        let expected_tag = &blob[tag_start..ct_start];
        let ciphertext = &blob[ct_start..];

        let mac_key = derive_subkey(master_key, b"bls-ops-vault-mac-v1");
        let actual_tag = hmac_sha256(&mac_key, &[MAGIC, &nonce, ciphertext]);
        if !constant_time_eq(expected_tag, &actual_tag) {
            return Err(anyhow!("凭据库校验失败（密钥不匹配或文件被篡改）"));
        }

        let enc_key = derive_subkey(master_key, b"bls-ops-vault-enc-v1");
        Ok(apply_keystream(&enc_key, &nonce, ciphertext))
    }

    fn ensure_private_dir(dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)
            .with_context(|| format!("创建凭据库目录失败：{}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }

    fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("vault"),
            uuid::Uuid::new_v4()
        );
        let tmp_path = path.with_file_name(tmp_name);

        let write_result = (|| -> Result<()> {
            #[cfg(unix)]
            let mut file = {
                use std::os::unix::fs::OpenOptionsExt;
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&tmp_path)?
            };
            #[cfg(not(unix))]
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;

            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, path)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        write_result.with_context(|| format!("写入凭据文件失败：{}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::local_vault::{decrypt_blob, encrypt_blob, LocalVault};

    #[test]
    fn vault_round_trip_persists_across_reloads() {
        let dir = std::env::temp_dir().join(format!("bls-ops-vault-test-{}", uuid::Uuid::new_v4()));
        {
            let mut vault = LocalVault::new(dir.clone());
            assert!(vault.read("missing").is_err());
            vault.save("ai-provider:p1", "sk-secret-123").unwrap();
            vault.save("ssh:cred-1", "p@ssw0rd!").unwrap();
            assert_eq!(vault.read("ai-provider:p1").unwrap(), "sk-secret-123");
            assert_eq!(vault.read("ssh:cred-1").unwrap(), "p@ssw0rd!");
        }
        {
            let mut reloaded = LocalVault::new(dir.clone());
            assert_eq!(reloaded.read("ai-provider:p1").unwrap(), "sk-secret-123");
            assert_eq!(reloaded.read("ssh:cred-1").unwrap(), "p@ssw0rd!");
            reloaded.save("ai-provider:p1", "sk-updated-456").unwrap();
            reloaded.delete("ssh:cred-1").unwrap();
            assert!(reloaded.read("ssh:cred-1").is_err());
        }
        {
            let mut final_check = LocalVault::new(dir.clone());
            assert_eq!(
                final_check.read("ai-provider:p1").unwrap(),
                "sk-updated-456"
            );
            assert!(final_check.read("ssh:cred-1").is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vault_encrypt_decrypt_detects_tampering_and_wrong_key() {
        let key = [0x42u8; 32];
        let wrong_key = [0x24u8; 32];
        let plaintext = b"{\"api_key\":\"sk-live-secret\"}";

        let blob1 = encrypt_blob(&key, plaintext);
        let blob2 = encrypt_blob(&key, plaintext);
        // 每次写入使用全新随机 nonce，密文不重复。
        assert_ne!(blob1, blob2);
        assert_eq!(decrypt_blob(&key, &blob1).unwrap(), plaintext);
        assert!(decrypt_blob(&wrong_key, &blob1).is_err());

        // 篡改任意 1 bit 密文或认证标签，MAC 校验必须拒绝。
        let mut tampered = blob1.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(decrypt_blob(&key, &tampered).is_err());
    }
}
