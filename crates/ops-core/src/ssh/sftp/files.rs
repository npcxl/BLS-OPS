impl SshSessionManager {

    /// Reads a remote text file for the in-app editor.
    ///
    /// Binary content (NUL byte or invalid UTF-8) is reported via `binary`
    /// instead of being garbled; oversized files are refused with a clear
    /// message rather than silently truncated.
    pub async fn sftp_read_file(
        &self,
        session_id: &str,
        path: &str,
        max_len: u64,
    ) -> Result<RemoteFileContent> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        let meta = sftp
            .symlink_metadata(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        if meta.file_type() == FileType::Dir {
            return Err(anyhow!("这是一个文件夹，无法作为文本打开"));
        }
        let size = meta.len();
        if size > max_len {
            return Err(anyhow!(
                "文件过大（{}），暂不支持在应用内编辑",
                format_size_human(size)
            ));
        }

        let mut file = sftp
            .open(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        let mut bytes = Vec::with_capacity(size as usize);
        // `take(max_len + 1)`：元数据可能在检查之后过期（文件正在被写），
        // 单靠 size 判断不能阻止 `read_to_end` 把增长后的内容全部读进内存。
        let mut limited = tokio::io::AsyncReadExt::take(&mut file, max_len + 1);
        tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut bytes)
            .await
            .map_err(|error| anyhow!("读取文件失败：{error}"))?;
        if bytes.len() as u64 > max_len {
            return Err(anyhow!(
                "文件在读取期间变大了（超过 {}），已中止读取",
                format_size_human(max_len)
            ));
        }

        // 借用校验，**不克隆**整份内容：以前 `String::from_utf8(bytes.clone())`
        // 为了判 UTF-8 复制了一遍文件，大文件直接双倍内存。
        let binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
        // 版本指纹必须在 move 之前算：保存时用它来判断"这期间文件有没有被改"。
        let version = RemoteFileVersion {
            size,
            modified_at: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64),
            sha256: sha256_hex(&bytes),
        };
        let content = if binary {
            None
        } else {
            // 上面已验证是合法 UTF-8，这里 move 进去，不会再分配。
            Some(String::from_utf8(bytes).unwrap_or_default())
        };
        Ok(RemoteFileContent {
            path: canonical,
            size,
            binary,
            content,
            version,
        })
    }

    /// 保存编辑器内容；`expected` 有值时先核对版本，不一致**不写**。
    ///
    /// 冲突时把**当前**版本一并返回，前端据此展示"文件已被改过"并让用户
    /// 选择重新加载 / 另存 / 明确覆盖 —— 绝不替用户决定覆盖。
    ///
    /// `expected == None` 表示不校验（另存为、新文件）。
    pub async fn save_text_file(
        &self,
        session_id: &str,
        path: &str,
        content: &str,
        expected: Option<&RemoteFileVersion>,
    ) -> Result<SaveFileOutcome> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;

        let canonical = match sftp.canonicalize(path).await {
            Ok(value) => value,
            Err(error) => {
                if expected.is_some() {
                    // 打开时还在，现在连路径都解析不出来：文件被删了（或不再可读）。
                    return Ok(SaveFileOutcome::Conflict { current: None });
                }
                return Err(sftp_error(path, error));
            }
        };

        if let Some(expected) = expected {
            match read_current_version(&sftp, &canonical).await {
                Ok(current) if current.sha256 == expected.sha256 => {}
                Ok(current) => {
                    return Ok(SaveFileOutcome::Conflict {
                        current: Some(current),
                    })
                }
                Err(_) => return Ok(SaveFileOutcome::Conflict { current: None }),
            }
        }

        atomic_write(&sftp, &canonical, content.as_bytes()).await?;
        Ok(SaveFileOutcome::Saved {
            version: RemoteFileVersion {
                size: content.len() as u64,
                modified_at: None,
                sha256: sha256_hex(content.as_bytes()),
            },
        })
    }

    /// Overwrites a remote text file (the editor's save action).
    pub async fn sftp_write_file(&self, session_id: &str, path: &str, content: &str) -> Result<()> {
        self.sftp_write_bytes(session_id, path, content.as_bytes())
            .await
    }

    /// 写入任意字节：图片、字体、`.jar`、`.zip` 这类**二进制附件**。
    ///
    /// 与文本写入走同一条原子写路径（临时文件 + 重命名），所以中途失败不会
    /// 留下半个文件。附件在 WebView 里没有本地路径（`sftp_upload` 依赖路径），
    /// 因此内容以字节形式直接写过去。
    pub async fn sftp_write_bytes(&self, session_id: &str, path: &str, bytes: &[u8]) -> Result<()> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        atomic_write(&sftp, &canonical, bytes).await
    }

    /// 追加一段附件字节（暂存用）。
    ///
    /// `offset == 0` 会**重建**目标文件（截断），后续块按偏移续写 —— 前端按
    /// 1 MiB 一块上传，既能报进度，也不用把整个大文件做成 base64 放进 React
    /// 状态。写 `.part` 临时名，最后 [`Self::sftp_stage_finish`] 原子改名。
    ///
    /// 返回写入后的累计字节数，调用方据此校验"传够了没有"。
    pub async fn sftp_write_bytes_chunk(
        &self,
        session_id: &str,
        path: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<u64> {
        use tokio::io::{AsyncSeekExt, AsyncWriteExt as _};

        crate::safe::validate_abs_path(path, "暂存路径")?;
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        // `offset == 0` 即使没有字节也要建出空文件：空附件同样要能暂存。
        let mut file = if offset == 0 {
            sftp.create(path)
                .await
                .map_err(|error| sftp_error(path, error))?
        } else if bytes.is_empty() {
            return Ok(offset);
        } else {
            sftp.open_with_flags(path, OpenFlags::WRITE)
                .await
                .map_err(|error| sftp_error(path, error))?
        };
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(|error| anyhow!("定位暂存文件失败：{error}"))?;
        }
        file.write_all(bytes)
            .await
            .map_err(|error| anyhow!("写入暂存文件失败：{error}"))?;
        file.flush()
            .await
            .map_err(|error| anyhow!("刷新暂存文件失败：{error}"))?;
        Ok(offset + bytes.len() as u64)
    }

    /// 暂存完成：`.part` → 正式名（同目录，覆盖旧副本）。
    ///
    /// SFTP v3 的 rename 不覆盖已存在文件，所以先删目标再改名；两步都在同一
    /// 目录内，最坏情况是留下 `.part`，不会出现"半个正式文件"。
    pub async fn sftp_stage_finish(
        &self,
        session_id: &str,
        part_path: &str,
        target: &str,
    ) -> Result<()> {
        crate::safe::validate_abs_path(part_path, "暂存临时路径")?;
        crate::safe::validate_abs_path(target, "暂存目标路径")?;
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        if remote_exists(&sftp, target).await {
            sftp.remove_file(target)
                .await
                .map_err(|error| sftp_error(target, error))?;
        }
        sftp.rename(part_path, target)
            .await
            .map_err(|error| sftp_error(part_path, error))
    }

    /// Reads any remote file as raw bytes for the in-app preview.
    ///
    /// Deliberately not limited to text: images, PDFs, Office files and
    /// archives all come back as base64. The budget is a guard rail on the IPC
    /// payload — a 4 GB log would never survive JSON — and `truncated` tells
    /// the caller the bytes are a prefix, so the UI can say so instead of
    /// rendering a half-file as if it were whole.
    pub async fn sftp_read_binary(
        &self,
        session_id: &str,
        path: &str,
        max_len: u64,
    ) -> Result<RemoteBinaryContent> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        let meta = sftp
            .symlink_metadata(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        if meta.file_type() == FileType::Dir {
            return Err(anyhow!("这是一个文件夹，无法预览"));
        }
        let size = meta.len();
        let budget = max_len.clamp(1, MAX_PREVIEW_BYTES);
        let take = (size.min(budget)) as usize;

        let mut file = sftp
            .open(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        let mut bytes = Vec::with_capacity(take);
        // `take` bounds the read: the remote file is never pulled in whole just
        // to be thrown away when it is over budget.
        let mut limited = (&mut file).take(take as u64);
        tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut bytes)
            .await
            .map_err(|error| anyhow!("读取文件失败：{error}"))?;

        Ok(RemoteBinaryContent {
            mime: guess_mime(&canonical),
            path: canonical,
            size,
            data: base64::engine::general_purpose::STANDARD.encode(&bytes),
            truncated: size > budget,
        })
    }

    /// Downloads a remote file to a local path chosen by the user.
    ///
    /// Streamed through `tokio::io::copy` so a multi-GB file never lands in
    /// memory. Returns the byte count actually written.
    pub async fn sftp_download_file(
        &self,
        session_id: &str,
        path: &str,
        local_path: &str,
    ) -> Result<u64> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        let meta = sftp
            .symlink_metadata(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        if meta.file_type() == FileType::Dir {
            return Err(anyhow!("暂不支持下载整个文件夹"));
        }

        let mut remote = sftp
            .open(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        let mut local = tokio::fs::File::create(local_path)
            .await
            .map_err(|error| anyhow!("无法创建本地文件：{error}"))?;
        let written = tokio::io::copy(&mut remote, &mut local)
            .await
            .map_err(|error| anyhow!("下载失败：{error}"))?;
        local
            .shutdown()
            .await
            .map_err(|error| anyhow!("写入本地文件失败：{error}"))?;
        Ok(written)
    }

    /// Uploads local files or directories into `remote_dir`.
    ///
    /// Local paths are the one place `PathBuf` is correct — they are on this
    /// machine. Directories are walked recursively and re-created remotely.
    /// Directories themselves are never followed outside the uploaded root.
    pub async fn sftp_upload(
        &self,
        session_id: &str,
        local_paths: &[String],
        remote_dir: &str,
        on_file_done: &(dyn Fn(&str) + Send + Sync),
    ) -> Result<Vec<RemoteFileEntry>> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let base = sftp
            .canonicalize(remote_dir)
            .await
            .map_err(|error| sftp_error(remote_dir, error))?;

        let mut uploaded = Vec::new();
        for raw in local_paths {
            let local = std::path::PathBuf::from(raw);
            if !local.exists() {
                return Err(anyhow!("本地路径不存在：{}", local.display()));
            }
            uploaded.extend(upload_walk(&sftp, &local, &local.clone(), &base, on_file_done).await?);
        }
        Ok(uploaded)
    }

    /// 上传单个文件：**`.part` 临时文件 → 流式写入 → 关闭 → 同目录原子改名**。
    ///
    /// 这是制品导入需要的事务语义：中途失败绝不在目标目录留下半截文件 ——
    /// 目标名要么是完整内容，要么根本不存在。返回实际写入的字节数与
    /// SHA-256，由调用方与制品指纹比对（哈希不符就不改名，说明传输坏了）。
    ///
    /// 流式分块（[`UPLOAD_CHUNK_BYTES`]）而不是一次性读入内存：制品动辄几百
    /// 兆，整份驻留内存没有意义。
    pub async fn sftp_upload_file_atomic(
        &self,
        session_id: &str,
        local_path: &std::path::Path,
        remote_dir: &str,
        file_name: &str,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadOutcome> {
        use sha2::{Digest, Sha256};

        let name = file_name.trim();
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err(anyhow!("文件名不能为空，且不能包含路径分隔符"));
        }
        if name.chars().any(|ch| ch.is_control()) {
            return Err(anyhow!("文件名不能包含控制字符"));
        }
        crate::safe::validate_abs_path(remote_dir, "目标目录")?;

        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let directory = remote_dir.trim_end_matches('/');
        let part_path = format!("{directory}/{name}.part");
        let final_path = format!("{directory}/{name}");
        let total = tokio::fs::metadata(local_path)
            .await
            .map(|meta| meta.len())
            .unwrap_or(0);

        let mut local = tokio::fs::File::open(local_path)
            .await
            .map_err(|error| anyhow!("无法读取本地文件：{error}"))?;
        let mut remote = sftp
            .create(&part_path)
            .await
            .map_err(|error| sftp_error(&part_path, error))?;

        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; UPLOAD_CHUNK_BYTES];
        let mut written: u64 = 0;
        loop {
            let read = match local.read(&mut buffer).await {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) => {
                    let _ = sftp.remove_file(&part_path).await;
                    return Err(anyhow!("读取本地文件失败（已清理临时文件）：{error}"));
                }
            };
            hasher.update(&buffer[..read]);
            if let Err(error) =
                tokio::io::AsyncWriteExt::write_all(&mut remote, &buffer[..read]).await
            {
                let _ = sftp.remove_file(&part_path).await;
                return Err(anyhow!("上传失败（已清理临时文件）：{error}"));
            }
            written += read as u64;
            on_progress(written, total);
        }
        if let Err(error) = remote.shutdown().await {
            let _ = sftp.remove_file(&part_path).await;
            return Err(anyhow!("上传未完成（已清理临时文件）：{error}"));
        }

        let digest = hasher.finalize();
        let mut sha256 = String::with_capacity(64);
        for byte in digest.as_slice() {
            sha256.push_str(&format!("{byte:02x}"));
        }

        // 只有完整写完才改名 —— 改名前目标名不存在，所以这一步是原子的。
        if let Err(error) = sftp.rename(&part_path, &final_path).await {
            let _ = sftp.remove_file(&part_path).await;
            return Err(sftp_error(&part_path, error));
        }
        Ok(UploadOutcome {
            remote_path: final_path,
            sha256,
            size_bytes: written,
        })
    }

    /// 远程路径是否存在（符号链接也算存在）。
    pub async fn sftp_exists(&self, session_id: &str, path: &str) -> Result<bool> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        Ok(remote_exists(&sftp, path).await)
    }

    /// 逐级确保远程目录存在（已存在的段直接跳过）。
    pub async fn ensure_remote_dir(&self, session_id: &str, dir: &str) -> Result<()> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let normalized = posix_normalize(dir);
        if normalized == "/" {
            return Ok(());
        }
        let mut current = String::new();
        for segment in normalized.split('/').filter(|part| !part.is_empty()) {
            current.push('/');
            current.push_str(segment);
            if sftp.metadata(&current).await.is_ok() {
                continue;
            }
            sftp.create_dir(&current)
                .await
                .map_err(|error| sftp_error(&current, error))?;
        }
        Ok(())
    }

    /// 带取消的整文件上传：写同目录唯一临时文件 → 完成 → 原子改名。
    ///
    /// 取消时**删掉临时文件**并把错误抛回去：目标名要么是完整内容，要么根本
    /// 不存在，绝不留下半截文件。
    ///
    /// `on_finishing` 在**字节全部写完、句柄还未关闭、改名还没做**时调用一次：
    /// 这段时间里界面不能报成功（文件还没落到目标名下），但也不该继续显示
    /// "传输中"的字节进度 —— 调用方据此切到「正在完成」。
    pub async fn upload_to_path(
        &self,
        session_id: &str,
        local_path: &std::path::Path,
        remote_path: &str,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
        on_finishing: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<u64> {
        use std::sync::atomic::Ordering;
        crate::safe::validate_abs_path(remote_path, "目标文件")?;
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let part_path = posix_join(
            &parent_of(remote_path),
            &format!(".bls-part-{}", uuid::Uuid::new_v4()),
        );
        let total = tokio::fs::metadata(local_path)
            .await
            .map(|meta| meta.len())
            .unwrap_or(0);
        let mut local = tokio::fs::File::open(local_path)
            .await
            .map_err(|error| anyhow!("无法读取本地文件：{error}"))?;
        let mut remote = sftp
            .open_with_flags(
                &part_path,
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            )
            .await
            .map_err(|error| sftp_error(&part_path, error))?;
        let result: Result<u64> = async {
            let mut buffer = vec![0u8; UPLOAD_CHUNK_BYTES];
            let mut written: u64 = 0;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(anyhow!("已取消"));
                }
                let read = match local.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) => {
                        return Err(anyhow!("读取本地文件失败：{error}"));
                    }
                };
                if let Err(error) =
                    tokio::io::AsyncWriteExt::write_all(&mut remote, &buffer[..read]).await
                {
                    return Err(anyhow!("上传失败：{error}"));
                }
                written += read as u64;
                on_progress(written, total);
            }
            // 字节写完了，但目标名还没出现：先让界面进入「正在完成」。
            on_finishing(written);
            if let Err(error) = remote.shutdown().await {
                return Err(anyhow!("上传未完成：{error}"));
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("已取消"));
            }
            sftp.rename(&part_path, remote_path)
                .await
                .map_err(|error| sftp_error(remote_path, error))?;
            Ok(written)
        }
        .await;
        drop(remote);
        if result.is_err() {
            let _ = sftp.remove_file(&part_path).await;
        }
        result
    }

    /// 带取消的整文件下载：写同目录唯一临时文件 → 完成 → 原子改名。
    ///
    /// `on_finishing` 语义与上传一致：字节收完、临时文件还没改名成目标名。
    pub async fn download_to_path(
        &self,
        session_id: &str,
        remote_path: &str,
        local_path: &std::path::Path,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
        on_finishing: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<u64> {
        use std::sync::atomic::Ordering;
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(remote_path)
            .await
            .map_err(|error| sftp_error(remote_path, error))?;
        let meta = sftp
            .symlink_metadata(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        let total = meta.len();
        if meta.file_type() == FileType::Dir {
            return Err(anyhow!("这是一个目录，暂不支持整目录下载任务"));
        }

        let part = local_path.with_file_name(format!(".bls-part-{}", uuid::Uuid::new_v4()));
        let mut remote = sftp
            .open(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?;
        let mut local = tokio::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&part)
            .await
            .map_err(|error| anyhow!("创建本地临时文件失败：{error}"))?;

        let written: Result<u64> = async {
            let mut buffer = vec![0u8; UPLOAD_CHUNK_BYTES];
            let mut written: u64 = 0;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(anyhow!("已取消"));
                }
                let read = match tokio::io::AsyncReadExt::read(&mut remote, &mut buffer).await {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) => {
                        return Err(anyhow!("下载失败：{error}"));
                    }
                };
                if let Err(error) =
                    tokio::io::AsyncWriteExt::write_all(&mut local, &buffer[..read]).await
                {
                    return Err(anyhow!("写入本地文件失败：{error}"));
                }
                written += read as u64;
                on_progress(written, total);
            }
            // 字节收完了，但临时文件还没改名：界面显示「正在完成」。
            on_finishing(written);
            if let Err(error) = local.shutdown().await {
                return Err(anyhow!("写入本地文件失败：{error}"));
            }
            Ok(written)
        }
        .await;
        // On Windows the handle must be closed before rename or cleanup.
        drop(local);
        let written = match written {
            Ok(written) if !cancel.load(Ordering::Relaxed) => written,
            result => {
                let _ = tokio::fs::remove_file(&part).await;
                return result.and_then(|_| Err(anyhow!("已取消")));
            }
        };
        if let Err(error) = tokio::fs::rename(&part, local_path).await {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(anyhow!("无法替换目标文件：{error}"));
        }
        Ok(written)
    }
}

// -- 回收站辅助 ---------------------------------------------------------------

/// 回收站根目录：登录目录下的 `.bls-ops-trash`。
async fn trash_root(sftp: &SftpSession) -> Result<String> {
    let home = sftp
        .canonicalize(".")
        .await
        .map_err(|error| sftp_error(".", error))?;
    Ok(posix_join(&home, crate::trash::TRASH_DIR_NAME))
}

async fn remote_exists(sftp: &SftpSession, path: &str) -> bool {
    sftp.symlink_metadata(path).await.is_ok()
}

async fn read_remote_text(sftp: &SftpSession, path: &str) -> Result<String> {
    let mut file = sftp
        .open(path)
        .await
        .map_err(|error| sftp_error(path, error))?;
    let mut bytes = Vec::new();
    let mut limited = tokio::io::AsyncReadExt::take(&mut file, 1024 * 1024);
    tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut bytes)
        .await
        .map_err(|error| anyhow!("读取 {path} 失败：{error}"))?;
    String::from_utf8(bytes).map_err(|_| anyhow!("{path} 不是合法 UTF-8"))
}

async fn write_remote_text(sftp: &SftpSession, path: &str, text: &str) -> Result<()> {
    let mut file = sftp
        .create(path)
        .await
        .map_err(|error| sftp_error(path, error))?;
    AsyncWriteExt::write_all(&mut file, text.as_bytes())
        .await
        .map_err(|error| anyhow!("写入 {path} 失败：{error}"))?;
    file.shutdown()
        .await
        .map_err(|error| anyhow!("写入 {path} 失败：{error}"))?;
    Ok(())
}

/// 回收区超过上限时清最旧的条目（按目录名 = 时间戳）。
async fn prune_trash(sftp: &SftpSession, root: &str) {
    let Ok(entries) = sftp.read_dir(root).await else {
        return;
    };
    let mut dirs: Vec<String> = entries
        .into_iter()
        .filter(|entry| entry.metadata().file_type() == FileType::Dir)
        .map(|entry| entry.file_name())
        .filter(|id| crate::trash::validate_id(id).is_ok())
        .collect();
    if dirs.len() <= crate::trash::TRASH_KEEP {
        return;
    }
    dirs.sort();
    let drop_count = dirs.len() - crate::trash::TRASH_KEEP;
    for id in dirs.into_iter().take(drop_count) {
        let _ = remove_recursive(sftp, &crate::trash::entry_dir(root, &id)).await;
    }
}

/// 内容指纹（小写十六进制）。与上传路径共用同一种表示，便于比对。
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 读当前文件的版本指纹（只读前 4 MB，够覆盖可编辑文件）。
async fn read_current_version(sftp: &SftpSession, canonical: &str) -> Result<RemoteFileVersion> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let meta = sftp
        .symlink_metadata(canonical)
        .await
        .map_err(|error| sftp_error(canonical, error))?;
    if meta.file_type() == FileType::Dir {
        return Err(anyhow!("这是一个文件夹，无法作为文本保存"));
    }
    if meta.len() > LIMIT {
        return Err(anyhow!("文件过大，无法比对版本"));
    }
    let mut file = sftp
        .open(canonical)
        .await
        .map_err(|error| sftp_error(canonical, error))?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut limited = tokio::io::AsyncReadExt::take(&mut file, LIMIT + 1);
    tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut bytes)
        .await
        .map_err(|error| anyhow!("读取文件失败：{error}"))?;
    Ok(RemoteFileVersion {
        size: meta.len(),
        modified_at: meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64),
        sha256: sha256_hex(&bytes),
    })
}

/// 把内容**原子地**写到 `canonical`。
///
/// # 为什么不能直接 `create()` 写
///
/// `create()` 对已存在的文件会**先截断**。改 `nginx.conf` 时断网，原文件
/// 就变成空文件或半截文件 —— 这不是"保存失败"，是"原配置被破坏"。
///
/// # 顺序（跨 SFTP 服务器都成立）
///
/// 1. 写到同目录临时文件（写坏只坏临时文件）；
/// 2. 校验字节数；
/// 3. 原文件改名 `.bls-bak`（原子），临时文件改名目标（原子）；
/// 4. 成功后删备份；任一步失败都把备份改回原名。
///
/// 不能"直接 rename 覆盖目标"：SFTP v3 的 rename 不覆盖已存在文件
/// （见 [`SshSessionManager::sftp_rename`] 的说明）。
///
/// 最坏情况下原内容仍在 `.bls-bak` 里，不会凭空消失。
async fn atomic_write(sftp: &SftpSession, canonical: &str, content: &[u8]) -> Result<()> {
    // **唯一**的临时名与备份名：两个编辑器同时保存同一个文件时，固定名字
    // 会让它们互相覆盖对方正在写的临时文件。
    //
    // 代价：进程崩溃可能留下 `.bls-tmp-<uuid>` 残留文件。这不影响正确性
    // （下次保存用新名字），但会占空间 —— 清理是运维层面的事，不做自动删除
    // 以免误删别的会话正在写的文件。
    let unique = uuid::Uuid::new_v4();
    let temp = format!("{canonical}.bls-tmp-{unique}");
    let backup = format!("{canonical}.bls-bak-{unique}");

    // 同一个 uuid 不可能重复，但保守起见先清一次（重试时留下的）。
    let _ = sftp.remove_file(&temp).await;

    let written: Result<()> = async {
        let mut file = sftp
            .create(&temp)
            .await
            .map_err(|error| sftp_error(&temp, error))?;
        // **写入前**先收紧到 0600：临时文件从创建到"设回原权限"之间有一段
        // 窗口，服务器默认可能是 0644，敏感内容在那段时间里会被其他用户读到。
        // 设置失败不阻断（有些服务器不支持 setstat），但至少尝试收紧。
        let locked = russh_sftp::protocol::FileAttributes {
            permissions: Some(0o600),
            ..Default::default()
        };
        let _ = sftp.set_metadata(&temp, locked).await;
        if let Err(error) = tokio::io::AsyncWriteExt::write_all(&mut file, content).await {
            let _ = file.shutdown().await;
            return Err(anyhow!("写入临时文件失败：{error}"));
        }
        if let Err(error) = file.shutdown().await {
            return Err(anyhow!("写入临时文件失败：{error}"));
        }
        let meta = sftp
            .metadata(&temp)
            .await
            .map_err(|error| sftp_error(&temp, error))?;
        if meta.len() != content.len() as u64 {
            return Err(anyhow!(
                "写入不完整（{} / {} 字节），原文件未改动",
                meta.len(),
                content.len()
            ));
        }
        Ok(())
    }
    .await;

    if let Err(error) = written {
        let _ = sftp.remove_file(&temp).await;
        return Err(error);
    }

    // 原文件属性：既用来判断"是否存在"，也用来把权限复制到临时文件。
    let original = sftp.symlink_metadata(canonical).await.ok();
    let had_target = original.is_some();
    if had_target {
        // rename 保留的是**临时文件**的权限。不显式复制，0600 的私钥 / 配置
        // 会被换成新建文件的默认权限（通常 0644）—— 这是一次静默的提权。
        if let Some(permissions) = original.as_ref().and_then(|meta| meta.permissions) {
            let attrs = russh_sftp::protocol::FileAttributes {
                permissions: Some(permissions),
                ..Default::default()
            };
            if sftp.set_metadata(&temp, attrs).await.is_err() {
                // 严格权限（如 0600 私钥 / 0700 脚本）绝不能被静默放宽：
                // 宁可不保存，也不能把"只有所有者可读"变成"所有人可读"。
                // 组/其他本来就有权限的文件，放宽风险小，继续保存。
                if permissions & 0o077 == 0 {
                    let _ = sftp.remove_file(&temp).await;
                    return Err(anyhow!(
                        "无法保留原文件权限（{:04o}），已取消保存",
                        permissions
                    ));
                }
            }
        }
        let _ = sftp.remove_file(&backup).await;
        if let Err(error) = sftp.rename(canonical, &backup).await {
            let _ = sftp.remove_file(&temp).await;
            return Err(anyhow!("无法替换原文件（原内容未改动）：{error}"));
        }
    }

    if let Err(error) = sftp.rename(&temp, canonical).await {
        if had_target {
            // 把原文件改回去：宁可这次保存失败，也不能让配置消失。
            let _ = sftp.rename(&backup, canonical).await;
        }
        let _ = sftp.remove_file(&temp).await;
        return Err(anyhow!("替换文件失败（已恢复原内容）：{error}"));
    }

    if had_target {
        let _ = sftp.remove_file(&backup).await;
    }
    Ok(())
}

/// 上传分块大小。
const UPLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// 一次原子上传的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadOutcome {
    /// 目标文件的最终远程绝对路径。
    pub remote_path: String,
    /// 实际上传内容的 SHA-256（十六进制小写）。
    pub sha256: String,
    pub size_bytes: u64,
}

/// Best-effort MIME type from a file name.
///
/// Extension only — the content is never sniffed, because sniffing would mean
/// reading the file a second time. `application/octet-stream` is the honest
/// answer for anything unknown; the preview layer falls back to a hex view
/// (and says so) rather than guessing a renderer.
pub(crate) fn guess_mime(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let ext = match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext,
        _ => return "application/octet-stream".to_string(),
    };
    let mime = match ext {
        // images
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        // documents
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "rtf" => "application/rtf",
        // data / text
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "xml" => "application/xml",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" | "conf" | "cfg" | "ini" | "env" | "properties" | "yml" | "yaml" | "toml" => {
            "text/plain"
        }
        // media
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        // archives
        "zip" => "application/zip",
        "jar" | "war" | "ear" => "application/java-archive",
        "gz" | "tgz" => "application/gzip",
        "tar" => "application/x-tar",
        "bz2" => "application/x-bzip2",
        "xz" => "application/x-xz",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        _ => "application/octet-stream",
    };
    mime.to_string()
}
