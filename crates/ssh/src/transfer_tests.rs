//! Exercise the real SFTP client against a peer backed entirely by memory.
use super::*;
use russh_sftp::{
    protocol::{Attrs, Data, File as Entry, Handle, Name, Status},
    server,
};
use std::{collections::HashMap, sync::Mutex};

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;
struct Peer(Files);
fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl server::Handler for Peer {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![Entry::dummy(path)],
        })
    }
    async fn open(
        &mut self,
        id: u32,
        handle: String,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let mut files = self.0.lock().unwrap();
        if flags.contains(OpenFlags::CREATE) {
            assert!(flags.contains(OpenFlags::EXCLUDE));
            assert_eq!(attrs.permissions, Some(0o600));
            if files.contains_key(&handle) {
                return Err(StatusCode::Failure);
            }
            files.insert(handle.clone(), vec![]);
        } else if !files.contains_key(&handle) {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle { id, handle })
    }
    async fn close(&mut self, id: u32, _: String) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }
    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(if path.ends_with("/folder") {
            0o040755
        } else if path.ends_with("/link") {
            0o120777
        } else {
            0o100600
        });
        attrs.size = Some(
            self.0
                .lock()
                .unwrap()
                .get(&path)
                .ok_or(StatusCode::NoSuchFile)?
                .len() as u64,
        );
        Ok(Attrs { id, attrs })
    }
    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, StatusCode> {
        self.lstat(id, handle).await
    }
    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let files = self.0.lock().unwrap();
        let bytes = files.get(&handle).ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= bytes.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: bytes[start..bytes.len().min(start + len as usize)].to_vec(),
        })
    }
    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut files = self.0.lock().unwrap();
        let bytes = files.get_mut(&handle).ok_or(StatusCode::NoSuchFile)?;
        if offset != bytes.len() as u64 {
            return Err(StatusCode::Failure);
        }
        bytes.extend(data);
        Ok(ok(id))
    }
    async fn rename(&mut self, id: u32, old: String, new: String) -> Result<Status, StatusCode> {
        let mut files = self.0.lock().unwrap();
        if old.ends_with(".part") && new.ends_with("/reject") {
            return Err(StatusCode::PermissionDenied);
        }
        if files.contains_key(&new) {
            return Err(StatusCode::Failure);
        }
        let bytes = files.remove(&old).ok_or(StatusCode::NoSuchFile)?;
        files.insert(new, bytes);
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, name: String) -> Result<Status, StatusCode> {
        assert!(name.ends_with(".part"));
        self.0
            .lock()
            .unwrap()
            .remove(&name)
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }
}

async fn setup() -> Result<(Arc<SshSession>, TransferFolder, Files)> {
    let (session, _) = crate::logs::tests::fixture().await?;
    let (client, peer) = tokio::io::duplex(256 * 1024);
    let files = Files::default();
    tokio::spawn(server::run(peer, Peer(files.clone())));
    *session.sftp.lock().await = Some(Arc::new(SftpSession::new(client).await?));
    let dir = TransferFolder::new(&session, "/projects".into());
    Ok((session, dir, files))
}

#[test]
fn remote_names_must_stay_in_the_displayed_directory() {
    assert_eq!(child("/", "中文 空格.txt").unwrap(), "/中文 空格.txt");
    for name in [
        "",
        "..",
        ".",
        "/file",
        "../file",
        "child/file",
        "file\0",
        "file\n",
    ] {
        assert!(child("/project", name).is_err());
    }
}

#[tokio::test]
async fn round_trip_binary_empty_and_existing_files() -> Result<()> {
    let (session, folder, files) = setup().await?;
    let dir = tempfile::tempdir()?;
    let cancel = CancellationToken::new();
    for (name, bytes) in [
        (
            "中文.bin",
            (0..=255).cycle().take(172739).collect::<Vec<u8>>(),
        ),
        ("empty", vec![]),
    ] {
        let src = dir.path().join("source");
        let dst = dir.path().join(name);
        tokio::fs::write(&src, &bytes).await?;
        let mut events = Vec::new();
        let size = folder
            .upload_new(&src, name, &cancel, &mut |ev| {
                events.push(ev);
                Ok(())
            })
            .await?;
        assert_eq!(
            events.last(),
            Some(&TransferProgress::Publishing { bytes: size })
        );
        assert_eq!(files.lock().unwrap()[&format!("/projects/{name}")], bytes);
        assert_eq!(
            folder
                .download_new(name, &dst, &cancel, &mut |_| Ok(()))
                .await?,
            size
        );
        assert_eq!(tokio::fs::read(&dst).await?, bytes);
        tokio::fs::write(&dst, b"original").await?;
        assert!(folder
            .download_new(name, &dst, &cancel, &mut |_| Ok(()))
            .await
            .is_err());
        assert_eq!(tokio::fs::read(&dst).await?, b"original");
        assert!(folder
            .upload_new(&dst, name, &cancel, &mut |_| Ok(()))
            .await
            .is_err());
        assert_eq!(files.lock().unwrap()[&format!("/projects/{name}")], bytes);
    }
    session.mark_dead();
    assert!(folder.client().await.is_err());
    Ok(())
}

#[tokio::test]
async fn cancellation_and_late_collisions_preserve_existing_files() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("source");
    let dst = dir.path().join("copy");
    tokio::fs::write(&src, b"uploaded").await?;
    let cancelled = CancellationToken::new();
    let mut abort = |ev| {
        if matches!(ev, TransferProgress::Copying { done: 8, .. }) {
            cancelled.cancel();
        }
        Ok(())
    };
    assert!(folder
        .upload_new(&src, "copy", &cancelled, &mut abort)
        .await
        .is_err());
    assert!(files.lock().unwrap().is_empty());
    let cancel = CancellationToken::new();
    let mut collide = |ev| {
        if matches!(ev, TransferProgress::Publishing { .. }) {
            files
                .lock()
                .unwrap()
                .insert("/projects/copy".into(), b"original".to_vec());
        }
        Ok(())
    };
    assert!(folder
        .upload_new(&src, "copy", &cancel, &mut collide)
        .await
        .is_err());
    assert_eq!(files.lock().unwrap().len(), 1);
    assert_eq!(files.lock().unwrap()["/projects/copy"], b"original");
    let stop = CancellationToken::new();
    assert!(folder
        .download_new("copy", &dst, &stop, &mut |ev| {
            if matches!(ev, TransferProgress::Copying { done: 8, .. }) {
                stop.cancel();
            }
            Ok(())
        })
        .await
        .is_err());
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    assert!(folder
        .download_new("copy", &dst, &cancel, &mut |ev| {
            if matches!(ev, TransferProgress::Publishing { .. }) {
                std::fs::write(&dst, b"local")?;
            }
            Ok(())
        })
        .await
        .is_err());
    assert_eq!(tokio::fs::read(&dst).await?, b"local");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}

#[tokio::test]
async fn size_changes_are_not_reported_as_complete() {
    for total in [2, 4] {
        let mut source = &b"abc"[..];
        assert!(copy_exact(
            &mut source,
            &mut tokio::io::sink(),
            total,
            &CancellationToken::new(),
            &mut |_| Ok(())
        )
        .await
        .is_err());
    }
}

#[tokio::test]
async fn editor_retains_original_and_verifies_new_bytes() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let path = "/projects/notes";
    files.lock().unwrap().insert(path.into(), b"abc".to_vec());
    let original = folder.read_edit("notes").await?;
    assert_eq!(
        original.version.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let crate::EditResult::Saved { file, backup } = folder
        .save_edit("notes", &original.version, "更新\r\n", || Ok(()))
        .await?
    else {
        panic!("unexpected conflict")
    };
    assert_eq!(file.content.as_deref(), Some("更新\r\n"));
    let stored = files.lock().unwrap();
    assert_eq!(stored[&backup], b"abc");
    assert_eq!(stored[path], "更新\r\n".as_bytes());
    assert_eq!(stored.len(), 2);
    Ok(())
}

#[tokio::test]
async fn editor_restore_checks_owner_and_bytes_and_keeps_previous_version() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let path = "/projects/restore";
    let old = "\u{feff}旧版\r\n";
    files
        .lock()
        .unwrap()
        .insert(path.into(), old.as_bytes().to_vec());
    let hash = folder.read_edit("restore").await?.version;
    let crate::EditResult::Saved { file, backup } =
        folder.save_edit("restore", &hash, "new", || Ok(())).await?
    else {
        panic!()
    };
    let wrong = backup.replace("/projects/", "/other/");
    assert!(folder.read_edit_backup(&wrong, &hash.sha256).await.is_err());
    assert!(folder
        .read_edit_backup(path, &file.version.sha256)
        .await
        .is_err());
    let bytes = folder.read_edit_backup(&backup, &hash.sha256).await?;
    assert_eq!(bytes, old);
    assert_eq!(files.lock().unwrap()[path], b"new");
    let crate::EditResult::Saved {
        file: restored,
        backup: second,
    } = folder
        .save_edit("restore", &file.version, &bytes, || Ok(()))
        .await?
    else {
        panic!()
    };
    assert_eq!(restored.version.sha256, hash.sha256);
    assert_eq!(files.lock().unwrap()[&second], b"new");
    files
        .lock()
        .unwrap()
        .insert(backup.clone(), b"changed".to_vec());
    assert!(folder
        .read_edit_backup(&backup, &hash.sha256)
        .await
        .is_err());
    Ok(())
}

#[tokio::test]
async fn editor_detects_same_length_changes_and_preserves_concurrent_writes() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let path = "/projects/test";
    files.lock().unwrap().insert(path.into(), b"old".to_vec());
    let original = folder.read_edit("test").await?;
    files.lock().unwrap().insert(path.into(), b"new".to_vec());
    let result = folder
        .save_edit("test", &original.version, "overwrite", || {
            panic!("unexpected publish")
        })
        .await?;
    let crate::EditResult::Conflict(current) = result else {
        panic!("expected conflict")
    };
    assert_eq!(current.content.as_deref(), Some("new"));
    let result = folder
        .save_edit("test", &current.version, "overwrite", || {
            files
                .lock()
                .unwrap()
                .insert(path.into(), b"latest".to_vec());
            Ok(())
        })
        .await;
    assert!(result.is_err());
    assert_eq!(files.lock().unwrap()[path], b"latest");
    assert_eq!(files.lock().unwrap().len(), 1);
    Ok(())
}

#[tokio::test]
async fn editor_rollback_and_cancel_leave_original_intact() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let path = "/projects/reject";
    files
        .lock()
        .unwrap()
        .insert(path.into(), b"original".to_vec());
    let version = folder.read_edit("reject").await?.version;
    assert!(folder
        .save_edit("reject", &version, "new", || anyhow::bail!("cancelled"))
        .await
        .is_err());
    assert_eq!(files.lock().unwrap().len(), 1);
    assert!(folder
        .save_edit("reject", &version, "new", || Ok(()))
        .await
        .is_err());
    assert_eq!(files.lock().unwrap()[path], b"original");
    assert_eq!(files.lock().unwrap().len(), 1);
    Ok(())
}

#[tokio::test]
async fn publication_streams_binary_and_refuses_stale_versions() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let source = "/staging/app.bin";
    let target = "/projects/app.bin";
    let data = [0, 255, 17, 23].repeat(40000);
    let old = b"old";
    {
        let mut f = files.lock().unwrap();
        f.insert(source.into(), data.clone());
        f.insert(target.into(), old.to_vec());
    }
    let expected = crate::edit::fingerprint(old);
    let digest = crate::edit::fingerprint(&data);
    let stale = crate::edit::fingerprint(b"new");
    assert!(folder
        .publish_file("app.bin", &expected, source, &stale)
        .await
        .is_err());
    assert!(folder
        .publish_file("app.bin", &stale, source, &digest)
        .await
        .is_err());
    assert_eq!(files.lock().unwrap().len(), 2);
    assert_eq!(files.lock().unwrap()[target], old);
    let backup = folder
        .publish_file("app.bin", &expected, source, &digest)
        .await?;
    let f = files.lock().unwrap();
    assert_eq!(f[target], data);
    assert_eq!(f[source], data);
    assert_eq!(f[&backup], old);
    assert_eq!(f.len(), 3);
    Ok(())
}

#[tokio::test]
async fn rename_is_scoped_to_original_listing_and_never_replaces_an_entry() -> Result<()> {
    let (session, dir, files) = setup().await?;
    let entry = |name: &str, kind: &str| crate::RemoteFileEntry {
        name: name.into(),
        path: format!("/projects/{name}"),
        kind: kind.into(),
        size: 3,
        modified_at: None,
        permissions: None,
        hidden: false,
    };
    for name in ["one.txt", "existing", "folder", "link"] {
        files
            .lock()
            .unwrap()
            .insert(dir.child_path(name)?, vec![1, 2, 3]);
    }
    let src = entry("one.txt", crate::KIND_FILE);
    for bad in [
        "one.txt",
        "existing",
        "folder",
        "link",
        "../other",
        "/abs",
        " ",
        "a\n",
        "a\u{202e}txt",
    ] {
        assert!(dir.rename_entry(&src, bad).await.is_err(), "{bad:?}");
    }
    let mut changed = src.clone();
    changed.size = 4;
    assert!(dir.rename_entry(&changed, "new").await.is_err());
    assert!(dir
        .rename_entry(&entry("link", crate::KIND_FILE), "new")
        .await
        .is_err());
    assert_eq!(files.lock().unwrap().len(), 4);
    dir.rename_entry(&src, "测试 2.txt").await?;
    dir.rename_entry(&entry("folder", crate::KIND_DIRECTORY), "next")
        .await?;
    {
        let files = files.lock().unwrap();
        assert_eq!(files["/projects/测试 2.txt"], [1, 2, 3]);
        assert_eq!(files["/projects/existing"], [1, 2, 3]);
        assert!(files.contains_key("/projects/next"));
        assert!(
            !files.contains_key("/projects/folder") && !files.contains_key("/projects/one.txt")
        );
    }
    drop(session);
    assert!(dir
        .rename_entry(&entry("测试 2.txt", crate::KIND_FILE), "again")
        .await
        .is_err());
    Ok(())
}

#[tokio::test]
async fn text_creation_is_exclusive_and_cancel_safe() -> Result<()> {
    let (_session, folder, files) = setup().await?;
    let cancel = tokio_util::sync::CancellationToken::new();
    let file = folder.create_text("page.html", "界面\n", &cancel).await?;
    assert_eq!(file.path, "/projects/page.html");
    assert_eq!(file.content.as_deref(), Some("界面\n"));
    assert!(!file.version.sha256.is_empty());
    assert!(folder
        .create_text("page.html", "overwrite", &cancel)
        .await
        .is_err());
    cancel.cancel();
    assert!(folder
        .create_text("other.html", "new", &cancel)
        .await
        .is_err());
    assert_eq!(
        files.lock().unwrap().get("/projects/page.html").unwrap(),
        "界面\n".as_bytes()
    );
    assert!(!files.lock().unwrap().contains_key("/projects/other.html"));
    Ok(())
}

#[tokio::test]
async fn nginx_test_checks_staged_file_before_publish_and_preserves_original_on_error() -> Result<()>
{
    let (session, folder, files) = setup().await?;
    let invalid = TransferFolder::new(&session, "/invalid".into());
    for f in [&folder, &invalid] {
        let path = f.child_path("nginx.conf")?;
        files
            .lock()
            .unwrap()
            .insert(path.clone(), b"original".to_vec());
        let v = f.read_edit("nginx.conf").await?.version;
        let mut published = false;
        let result = f
            .save_checked_edit("nginx.conf", &v, "candidate", true, || {
                published = true;
                Ok(())
            })
            .await;
        let state = files.lock().unwrap();
        assert!(state.keys().all(|name| !name.ends_with(".part")));
        if f.path() == "/invalid" {
            assert!(result.err().unwrap().to_string().contains("nginx -t"));
            assert!(!published);
            assert_eq!(state[&path], b"original");
            assert!(!state
                .keys()
                .any(|s| s.starts_with("/invalid/") && s.ends_with(".bak")));
        } else {
            let crate::EditResult::Saved { backup, .. } = result? else {
                panic!()
            };
            assert!(published);
            assert_eq!(state[&backup], b"original");
            assert_eq!(state[&path], b"candidate");
        }
    }
    Ok(())
}
