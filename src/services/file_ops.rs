use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::error::AppError;

/// Returns `Err` if the filename's extension is in the pre-parsed blocked set.
pub fn check_blocked_extension(filename: &str, blocked: &HashSet<String>) -> Result<(), AppError> {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()));

    if let Some(ref ext) = ext {
        if blocked.contains(ext) {
            return Err(AppError::BadRequest(format!(
                "File type '{ext}' is not allowed"
            )));
        }
    }
    Ok(())
}

/// Reduces a client-supplied filename to its final path component and
/// rejects empty/`.`/`..`/NUL results. Shared by TUS uploads and anonymous
/// share drop uploads: any traversal attempt collapses to a bare name.
pub(crate) fn sanitize_filename(raw: &str) -> Result<String, AppError> {
    let name = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_default();

    if name.is_empty() || name == "." || name == ".." {
        return Err(AppError::BadRequest("Invalid filename".into()));
    }

    if name.as_bytes().contains(&0) {
        return Err(AppError::BadRequest("Invalid filename: null bytes".into()));
    }

    Ok(name)
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: DateTime<Utc>,
    pub mime_type: Option<String>,
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirListing {
    pub path: String,
    pub items: Vec<FileEntry>,
    pub num_dirs: usize,
    pub num_files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl FileEntry {
    pub(crate) fn from_path_and_metadata(
        canonical_root: &Path,
        entry_path: &Path,
        metadata: &std::fs::Metadata,
    ) -> Self {
        let is_dir = metadata.is_dir();
        let size = if is_dir { 0 } else { metadata.len() };

        let modified: DateTime<Utc> = metadata
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
            .into();

        let name = entry_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let rel_path = entry_path
            .strip_prefix(canonical_root)
            .unwrap_or(entry_path)
            .to_string_lossy()
            .into_owned();

        let extension = if is_dir {
            None
        } else {
            entry_path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
        };

        let mime_type = if is_dir {
            None
        } else {
            mime_guess::from_path(entry_path)
                .first()
                .map(|m| m.to_string())
        };

        Self {
            name,
            path: rel_path,
            is_dir,
            size,
            modified,
            mime_type,
            extension,
        }
    }
}

fn relative_path(user_path: &str) -> Result<PathBuf, AppError> {
    if user_path.as_bytes().contains(&0) {
        return Err(AppError::BadRequest(
            "Invalid path: null bytes not allowed".into(),
        ));
    }

    if user_path.contains('\\') {
        return Err(AppError::BadRequest(
            "Invalid path: backslashes not allowed".into(),
        ));
    }

    // Drop RootDir/CurDir/ParentDir/Prefix to prevent traversal.
    let mut relative = PathBuf::new();
    for component in Path::new(user_path).components() {
        if let Component::Normal(seg) = component {
            relative.push(seg);
        }
    }

    Ok(relative)
}

pub(crate) fn safe_resolve(canonical_root: &Path, user_path: &str) -> Result<PathBuf, AppError> {
    resolve_under_root(canonical_root, &relative_path(user_path)?)
}

// Removing or renaming an entry must preserve the identity of the last
// component, even if it is a dangling symlink or points to a directory.
pub(crate) fn resolve_entry(canonical_root: &Path, user_path: &str) -> Result<PathBuf, AppError> {
    let path = relative_path(user_path)?;
    let name = path
        .file_name()
        .ok_or_else(|| AppError::Forbidden("Cannot modify the root directory".into()))?;
    let parent = resolve_under_root(canonical_root, path.parent().unwrap())?;
    Ok(parent.join(name))
}

fn resolve_under_root(canonical_root: &Path, relative: &Path) -> Result<PathBuf, AppError> {
    let target = canonical_root.join(relative);

    // Non-existent paths: canonicalize nearest ancestor, re-append remainder.
    let canonical_target = if target.exists() {
        target.canonicalize().map_err(AppError::Io)?
    } else {
        let mut existing = target.clone();
        let mut tail_parts: Vec<std::ffi::OsString> = Vec::new();
        while !existing.exists() {
            if let Some(name) = existing.file_name() {
                tail_parts.push(name.to_os_string());
            }
            if !existing.pop() {
                break;
            }
        }
        let mut resolved = existing.canonicalize().map_err(AppError::Io)?;
        for part in tail_parts.into_iter().rev() {
            resolved.push(part);
        }
        resolved
    };

    if !canonical_target.starts_with(canonical_root) {
        return Err(AppError::Forbidden("Path escapes root directory".into()));
    }

    Ok(canonical_target)
}

pub(crate) async fn list_directory(
    canonical_root: &Path,
    dir_path: &Path,
) -> Result<DirListing, AppError> {
    let root = canonical_root.to_owned();
    let dir = dir_path.to_owned();
    // Read one snapshot on the blocking pool instead of dispatching a
    // separate blocking task for every directory entry.
    tokio::task::spawn_blocking(move || {
        let entries =
            fs::read_dir(&dir).map_err(|_| AppError::NotFound("Cannot read directory".into()))?;
        let mut items = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            items.push(FileEntry::from_path_and_metadata(&root, &path, &metadata));
        }
        // Keep equal names and secondary sort ties deterministic across
        // directory scans. Filesystem enumeration order is unspecified.
        items.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
        let num_dirs = items.partition_point(|entry| entry.is_dir);
        let num_files = items.len() - num_dirs;
        Ok(DirListing {
            path: dir
                .strip_prefix(&root)
                .unwrap_or(Path::new(""))
                .to_string_lossy()
                .into_owned(),
            num_dirs,
            num_files,
            total: Some(items.len()),
            items,
            truncated: false,
        })
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))?
}

pub(crate) async fn file_info(
    canonical_root: &Path,
    file_path: &Path,
) -> Result<FileEntry, AppError> {
    let metadata = tokio::fs::metadata(file_path).await.map_err(|_| {
        let rel = file_path
            .strip_prefix(canonical_root)
            .unwrap_or(Path::new("unknown"));
        AppError::NotFound(format!("Not found: {}", rel.display()))
    })?;
    Ok(FileEntry::from_path_and_metadata(
        canonical_root,
        file_path,
        &metadata,
    ))
}

const MAX_TEXT_SIZE: u64 = 5 * 1024 * 1024;

pub(crate) fn revision(content: &[u8]) -> String {
    format!("\"{}\"", blake3::hash(content))
}

pub(crate) async fn read_text_content(file_path: &Path) -> Result<String, AppError> {
    use tokio::io::AsyncReadExt;
    let metadata = tokio::fs::metadata(file_path).await?;
    if !metadata.is_file() {
        return Err(AppError::BadRequest("Expected a regular file".into()));
    }
    let file = tokio::fs::File::open(file_path).await?;
    let mut bytes = Vec::new();
    if metadata.len() <= MAX_TEXT_SIZE {
        file.take(MAX_TEXT_SIZE + 1).read_to_end(&mut bytes).await?;
    }
    if metadata.len() > MAX_TEXT_SIZE || bytes.len() as u64 > MAX_TEXT_SIZE {
        return Err(AppError::BadRequest(
            "File exceeds 5 MiB text editor limit".into(),
        ));
    }
    if bytes.contains(&0) {
        return Err(AppError::BadRequest("File contains binary data".into()));
    }
    String::from_utf8(bytes).map_err(|_| AppError::BadRequest("File is not UTF-8 text".into()))
}

// Only the compare-and-publish step is serialized. Staging and flushing
// unrelated edits can proceed concurrently.
static PUBLISH: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn write_file(
    file_path: &Path,
    content: &[u8],
    if_match: Option<&str>,
) -> Result<bool, AppError> {
    let parent = file_path
        .parent()
        .ok_or_else(|| AppError::BadRequest("Invalid file path".into()))?;
    if if_match.is_none() {
        fs::create_dir_all(parent)?;
    } else if !parent.exists() {
        return Ok(false);
    }
    let mut tmp = tempfile::Builder::new()
        .prefix(".rustyfile_tmp_")
        .tempfile_in(parent)?;
    tmp.write_all(content)?;
    tmp.as_file().sync_data()?;

    let _guard = PUBLISH.lock().unwrap();
    let metadata = match fs::symlink_metadata(file_path) {
        Ok(meta) if meta.is_file() => Some(meta),
        Ok(_) => return Err(AppError::Conflict("Expected a regular file".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(expected) = if_match {
        let Some(current) = metadata.as_ref() else {
            return Ok(false);
        };
        if expected != "*" {
            if current.len() > MAX_TEXT_SIZE {
                return Ok(false);
            }
            let mut bytes = Vec::new();
            fs::File::open(file_path)?
                .take(MAX_TEXT_SIZE + 1)
                .read_to_end(&mut bytes)?;
            let tag = revision(&bytes);
            if !expected.split(',').any(|candidate| candidate.trim() == tag) {
                return Ok(false);
            }
            if content.len() as u64 > MAX_TEXT_SIZE {
                return Err(AppError::BadRequest(
                    "File exceeds 5 MiB text editor limit".into(),
                ));
            }
        }
    }
    if let Some(existing) = metadata {
        let permissions = existing.permissions();
        #[cfg(unix)]
        let permissions = {
            use std::os::unix::fs::PermissionsExt;
            fs::Permissions::from_mode(permissions.mode() & 0o777)
        };
        tmp.as_file().set_permissions(permissions)?;
    }
    tmp.persist(file_path).map_err(|e| AppError::Io(e.error))?;
    Ok(true)
}

pub(crate) async fn create_directory(dir_path: &Path) -> Result<(), AppError> {
    // Single level only; parent must exist.
    tokio::fs::create_dir(dir_path)
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                AppError::NotFound("Parent directory does not exist".into())
            }
            std::io::ErrorKind::AlreadyExists => {
                AppError::Conflict("Directory already exists".into())
            }
            _ => AppError::Io(e),
        })
}

pub(crate) async fn delete(canonical_root: &Path, file_path: &Path) -> Result<bool, AppError> {
    if file_path == canonical_root {
        return Err(AppError::Forbidden(
            "Cannot delete the root directory".into(),
        ));
    }

    let metadata = tokio::fs::symlink_metadata(file_path)
        .await
        .map_err(|_| AppError::NotFound("Path not found".into()))?;

    if metadata.is_dir() {
        tokio::fs::remove_dir_all(file_path).await?;
    } else {
        tokio::fs::remove_file(file_path).await?;
    }
    Ok(metadata.is_dir())
}

/// TOCTOU: `overwrite=false` has an inherent race between `exists()` and
/// `rename()`. Use `overwrite=true` when atomic replacement is needed.
pub(crate) async fn rename(from: &Path, to: &Path, overwrite: bool) -> Result<(), AppError> {
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(AppError::Io)?;
    }

    if !overwrite && tokio::fs::symlink_metadata(to).await.is_ok() {
        return Err(AppError::Conflict("Destination already exists".into()));
    }

    tokio::fs::rename(from, to)
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => AppError::NotFound("Source not found".into()),
            _ => AppError::Io(e),
        })
}

pub(crate) async fn detect_subtitles(video_path: PathBuf) -> Vec<String> {
    tokio::task::spawn_blocking(move || detect_subtitles_sync(&video_path))
        .await
        .unwrap_or_default()
}

fn detect_subtitles_sync(video_path: &Path) -> Vec<String> {
    let Some(parent) = video_path.parent() else {
        return Vec::new();
    };

    let stem = match video_path.file_stem() {
        Some(s) => s.to_string_lossy().to_string(),
        None => return Vec::new(),
    };

    let subtitle_extensions = ["vtt", "srt", "ass", "ssa"];
    let mut subtitles = Vec::new();

    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let ext = match path.extension() {
            Some(e) => e.to_string_lossy().to_lowercase(),
            None => continue,
        };

        if !subtitle_extensions.contains(&ext.as_str()) {
            continue;
        }

        let file_stem = match path.file_stem() {
            Some(s) => s.to_string_lossy().to_string(),
            None => continue,
        };

        if file_stem == stem || file_stem.starts_with(&format!("{stem}.")) {
            subtitles.push(path.file_name().unwrap().to_string_lossy().to_string());
        }
    }

    subtitles.sort();
    subtitles
}

pub(crate) fn file_fingerprint(metadata: &std::fs::Metadata) -> blake3::Hasher {
    let modified: chrono::DateTime<chrono::Utc> = metadata
        .modified()
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        .into();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&metadata.len().to_le_bytes());
    hasher.update(&modified.timestamp().to_le_bytes());
    hasher.update(&modified.timestamp_subsec_nanos().to_le_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hasher.update(&metadata.dev().to_le_bytes());
        hasher.update(&metadata.ino().to_le_bytes());
        hasher.update(&metadata.ctime().to_le_bytes());
        hasher.update(&metadata.ctime_nsec().to_le_bytes());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        hasher.update(&metadata.creation_time().to_le_bytes());
    }
    hasher
}

pub(crate) fn media_key(source: &Path, metadata: &std::fs::Metadata) -> String {
    let mut hasher = file_fingerprint(metadata);
    hasher.update(source.as_os_str().as_encoded_bytes());
    hasher.finalize().to_hex()[..24].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Canonicalized temp root (macOS tempdirs live behind a /var symlink).
    fn temp_root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        (dir, root)
    }

    #[test]
    fn resolves_existing_path_inside_root() {
        let (_dir, root) = temp_root();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/file.txt"), b"hi").unwrap();

        let resolved = safe_resolve(&root, "sub/file.txt").unwrap();
        assert_eq!(resolved, root.join("sub/file.txt"));
    }

    #[test]
    fn resolves_non_existent_path_inside_root() {
        let (_dir, root) = temp_root();

        let resolved = safe_resolve(&root, "does/not/exist.txt").unwrap();
        assert_eq!(resolved, root.join("does/not/exist.txt"));
    }

    #[test]
    fn traversal_components_are_stripped() {
        let (_dir, root) = temp_root();

        for attempt in ["../../etc/passwd", "a/../../b", "/etc/passwd", "./../x"] {
            let resolved = safe_resolve(&root, attempt).unwrap();
            assert!(
                resolved.starts_with(&root),
                "{attempt} escaped root: {}",
                resolved.display()
            );
        }
    }

    #[test]
    fn null_bytes_rejected() {
        let (_dir, root) = temp_root();
        let err = safe_resolve(&root, "file\0.txt").unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[test]
    fn backslashes_rejected() {
        let (_dir, root) = temp_root();
        let err = safe_resolve(&root, "dir\\file.txt").unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escaping_root_rejected() {
        let (_dir, root) = temp_root();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), b"secret").unwrap();

        std::os::unix::fs::symlink(outside.path(), root.join("escape")).unwrap();

        let err = safe_resolve(&root, "escape/secret.txt").unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_within_root_allowed() {
        let (_dir, root) = temp_root();
        std::fs::write(root.join("real.txt"), b"hi").unwrap();
        std::os::unix::fs::symlink(root.join("real.txt"), root.join("alias.txt")).unwrap();

        let resolved = safe_resolve(&root, "alias.txt").unwrap();
        assert!(resolved.starts_with(&root));
        assert_eq!(resolved, root.join("real.txt"));
    }
}
