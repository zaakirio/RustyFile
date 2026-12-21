use axum::extract::{DefaultBodyLimit, Extension, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::middleware::auth::require_auth;
use crate::db::user_repo;
use crate::error::AppError;
use crate::services::file_ops;
use crate::services::search_index::SearchIndex;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CreateKind {
    Directory,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SortField {
    #[default]
    Name,
    Size,
    Modified,
    Type,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BrowseQuery {
    pub content: Option<bool>,
    #[serde(default)]
    pub sort: SortField,
    pub order: Option<String>,
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: usize,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CreateBody {
    #[serde(rename = "type")]
    pub kind: CreateKind,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RenameBody {
    pub destination: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize)]
struct FileInfoResponse {
    #[serde(flatten)]
    entry: file_ops::FileEntry,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtitles: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct MutationResponse {
    message: String,
}

async fn browse(
    State(state): State<AppState>,
    path: Option<Path<String>>,
    Query(query): Query<BrowseQuery>,
    Extension(_user): Extension<user_repo::User>,
) -> Result<Json<serde_json::Value>, AppError> {
    let user_path = path.map(|Path(p)| p).unwrap_or_default();
    let resolved = file_ops::safe_resolve(&state.canonical_root, &user_path)?;

    let metadata = tokio::fs::metadata(&resolved)
        .await
        .map_err(|_| AppError::NotFound("Path not found".into()))?;

    if metadata.is_dir() {
        let cache_key = resolved.to_string_lossy().into_owned();
        let root = state.canonical_root.clone();
        let max_items = state.config.max_listing_items;
        let limit = query.limit.unwrap_or(max_items).min(max_items);
        if limit == 0 {
            return Err(AppError::BadRequest(
                "Listing limit must be positive".into(),
            ));
        }
        let resolved_clone = resolved.clone();

        let cached = state
            .dir_cache
            .get_or_insert(cache_key, || async {
                let listing = file_ops::list_directory(&root, &resolved_clone).await?;
                Ok(std::sync::Arc::new(listing))
            })
            .await?;

        let items = &cached.items;
        let descending = query.order.as_deref() == Some("desc");
        let offset = query.offset.min(items.len());
        let end = offset.saturating_add(limit).min(items.len());
        let page: Vec<_> =
            if matches!(query.sort, SortField::Name | SortField::Unknown) && !descending {
                items[offset..end].iter().collect()
            } else {
                // Stable sorting preserves the cached alphabetical tie-breaker.
                let mut sorted: Vec<_> = items.iter().collect();
                sorted.sort_by(|a, b| {
                    b.is_dir.cmp(&a.is_dir).then_with(|| {
                        let ord = match query.sort {
                            SortField::Size => a.size.cmp(&b.size),
                            SortField::Modified => a.modified.cmp(&b.modified),
                            SortField::Type => {
                                let ext_a = a.extension.as_deref().unwrap_or("");
                                let ext_b = b.extension.as_deref().unwrap_or("");
                                ext_a.to_lowercase().cmp(&ext_b.to_lowercase())
                            }
                            SortField::Name | SortField::Unknown => a
                                .name
                                .to_lowercase()
                                .cmp(&b.name.to_lowercase())
                                .then_with(|| a.name.cmp(&b.name)),
                        };
                        if descending {
                            ord.reverse()
                        } else {
                            ord
                        }
                    })
                });
                sorted[offset..end].to_vec()
            };

        let num_dirs = page.partition_point(|entry| entry.is_dir);
        let response = serde_json::json!({
            "path": cached.path,
            "items": page,
            "num_dirs": num_dirs,
            "num_files": page.len() - num_dirs,
            "total": items.len(),
            "truncated": end < items.len(),
        });
        Ok(Json(response))
    } else {
        let entry = file_ops::file_info(&state.canonical_root, &resolved).await?;

        let content = if query.content.unwrap_or(false) {
            Some(file_ops::read_text_content(&resolved).await?)
        } else {
            None
        };
        let revision = content
            .as_ref()
            .map(|text| file_ops::revision(text.as_bytes()));

        let subtitles = if entry
            .mime_type
            .as_deref()
            .map(|m| m.starts_with("video/"))
            .unwrap_or(false)
        {
            let subs = file_ops::detect_subtitles(resolved.clone()).await;
            if subs.is_empty() {
                None
            } else {
                Some(subs)
            }
        } else {
            None
        };

        let response = FileInfoResponse {
            entry,
            content,
            revision,
            subtitles,
        };

        Ok(Json(
            serde_json::to_value(&response).map_err(AppError::Json)?,
        ))
    }
}

async fn save_file(
    State(state): State<AppState>,
    Path(user_path): Path<String>,
    Extension(_user): Extension<user_repo::User>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<(StatusCode, Json<serde_json::Value>), AppError> {
    let resolved = file_ops::safe_resolve(&state.canonical_root, &user_path)?;

    // Check blocked file extensions.
    if let Some(name) = resolved.file_name().and_then(|n| n.to_str()) {
        file_ops::check_blocked_extension(name, &state.blocked_extensions)?;
    }

    let target = resolved.clone();
    let revision = tokio::task::spawn_blocking(move || {
        let expected = headers
            .get(header::IF_MATCH)
            .map(|h| h.to_str())
            .transpose()
            .map_err(|_| AppError::BadRequest("Invalid If-Match header".into()))?;
        let published = file_ops::write_file(&target, &body, expected)?;
        Ok::<_, AppError>(published.then(|| file_ops::revision(&body)))
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))??;
    let Some(revision) = revision else {
        return Ok((
            StatusCode::PRECONDITION_FAILED,
            Json(
                serde_json::json!({ "error": "The file changed or was deleted. Keep a copy of your edits before reloading." }),
            ),
        ));
    };

    if let Some(parent) = resolved.parent() {
        let key = parent.to_string_lossy().into_owned();
        state.dir_cache.invalidate(&key).await;
    }

    let indexer = state.search_indexer.clone();
    let idx_path = user_path.clone();
    tokio::spawn(async move {
        let _ = indexer.upsert(&idx_path).await;
    });

    Ok((
        StatusCode::OK,
        Json(serde_json::json!({
            "message": format!("File saved: {user_path}"),
            "revision": revision,
        })),
    ))
}

async fn create(
    State(state): State<AppState>,
    Path(user_path): Path<String>,
    Extension(_user): Extension<user_repo::User>,
    Json(body): Json<CreateBody>,
) -> Result<(StatusCode, Json<MutationResponse>), AppError> {
    match body.kind {
        CreateKind::Directory => {}
        CreateKind::Unknown => {
            return Err(AppError::BadRequest(
                "Only type \"directory\" is supported for creation".into(),
            ));
        }
    }

    let resolved = file_ops::safe_resolve(&state.canonical_root, &user_path)?;

    file_ops::create_directory(&resolved).await?;

    if let Some(parent) = resolved.parent() {
        let key = parent.to_string_lossy().into_owned();
        state.dir_cache.invalidate(&key).await;
    }

    let indexer = state.search_indexer.clone();
    let idx_path = user_path.clone();
    tokio::spawn(async move {
        let _ = indexer.upsert(&idx_path).await;
    });

    Ok((
        StatusCode::CREATED,
        Json(MutationResponse {
            message: format!("Directory created: {user_path}"),
        }),
    ))
}

async fn remove(
    State(state): State<AppState>,
    Path(user_path): Path<String>,
    Extension(_user): Extension<user_repo::User>,
) -> Result<Json<MutationResponse>, AppError> {
    let resolved = file_ops::resolve_entry(&state.canonical_root, &user_path)?;
    let is_dir = file_ops::delete(&state.canonical_root, &resolved).await?;

    if let Some(parent) = resolved.parent() {
        let key = parent.to_string_lossy().into_owned();
        state.dir_cache.invalidate(&key).await;
    }

    let indexer = state.search_indexer.clone();
    let idx_path = user_path.clone();
    tokio::spawn(async move {
        if is_dir {
            let _ = indexer.remove_prefix(&idx_path).await;
        } else {
            let _ = indexer.remove(&idx_path).await;
        }
    });

    Ok(Json(MutationResponse {
        message: format!("Deleted: {user_path}"),
    }))
}

async fn rename_item(
    State(state): State<AppState>,
    Path(user_path): Path<String>,
    Extension(_user): Extension<user_repo::User>,
    Json(body): Json<RenameBody>,
) -> Result<Json<MutationResponse>, AppError> {
    let from = file_ops::resolve_entry(&state.canonical_root, &user_path)?;
    let to = file_ops::resolve_entry(&state.canonical_root, &body.destination)?;

    file_ops::rename(&from, &to, body.overwrite).await?;

    if let Some(parent) = from.parent() {
        let key = parent.to_string_lossy().into_owned();
        state.dir_cache.invalidate(&key).await;
    }
    if let Some(parent) = to.parent() {
        let key = parent.to_string_lossy().into_owned();
        state.dir_cache.invalidate(&key).await;
    }

    let indexer = state.search_indexer.clone();
    let old_path = user_path.clone();
    let new_path = body.destination.clone();
    tokio::spawn(async move {
        let _ = indexer.rename_prefix(&old_path, &new_path).await;
    });

    Ok(Json(MutationResponse {
        message: format!("Renamed {user_path} -> {}", body.destination),
    }))
}

pub fn routes(state: AppState) -> Router<AppState> {
    let max_upload = state.config.max_upload_bytes;

    Router::new()
        .route("/", get(browse))
        .route(
            "/{*path}",
            get(browse)
                .put(save_file)
                .post(create)
                .delete(remove)
                .patch(rename_item),
        )
        .route_layer(middleware::from_fn_with_state(state, require_auth))
        .layer(DefaultBodyLimit::max(max_upload))
}
