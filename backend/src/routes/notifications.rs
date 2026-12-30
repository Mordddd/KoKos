use super::{ok, ListParams, Page};
use crate::{app::AppState, auth::CurrentUser, error::AppResult, time};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, sqlx::FromRow)]
pub struct NotifRow {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub read_at: Option<String>,
    pub created_at: String,
}

pub async fn list(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let items: Vec<NotifRow> = if user.is_staff() {
        sqlx::query_as(
            "SELECT id, kind, title, body, link, read_at, created_at FROM notifications \
             WHERE organization_id = $1 AND audience = 'staff' \
             ORDER BY created_at DESC, id DESC LIMIT 50",
        )
        .bind(user.org_id)
        .fetch_all(&st.db)
        .await?
    } else {
        sqlx::query_as(
            "SELECT id, kind, title, body, link, read_at, created_at FROM notifications \
             WHERE organization_id = $1 AND audience = 'user' AND user_id = $2 \
             ORDER BY created_at DESC, id DESC LIMIT 50",
        )
        .bind(user.org_id)
        .bind(user.id)
        .fetch_all(&st.db)
        .await?
    };
    let unread = items.iter().filter(|n| n.read_at.is_none()).count();
    Ok(Json(json!({ "items": items, "unread_count": unread })))
}

#[derive(Deserialize)]
pub struct ReadBody {
    pub id: Option<i64>,
    #[serde(default)]
    pub all: bool,
}

pub async fn mark_read(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<ReadBody>,
) -> AppResult<Json<super::Ok>> {
    let now = time::now_str();
    if b.all {
        if user.is_staff() {
            sqlx::query(
                "UPDATE notifications SET read_at = $1 WHERE organization_id = $2 AND audience = 'staff' AND read_at IS NULL",
            )
            .bind(&now)
            .bind(user.org_id)
            .execute(&st.db)
            .await?;
        } else {
            sqlx::query(
                "UPDATE notifications SET read_at = $1 WHERE organization_id = $2 AND audience = 'user' AND user_id = $3 AND read_at IS NULL",
            )
            .bind(&now)
            .bind(user.org_id)
            .bind(user.id)
            .execute(&st.db)
            .await?;
        }
    } else if let Some(id) = b.id {
        if user.is_staff() {
            sqlx::query(
                "UPDATE notifications SET read_at = $1 WHERE id = $2 AND organization_id = $3 AND audience = 'staff'",
            )
            .bind(&now)
            .bind(id)
            .bind(user.org_id)
            .execute(&st.db)
            .await?;
        } else {
            sqlx::query(
                "UPDATE notifications SET read_at = $1 WHERE id = $2 AND organization_id = $3 AND audience = 'user' AND user_id = $4",
            )
            .bind(&now)
            .bind(id)
            .bind(user.org_id)
            .bind(user.id)
            .execute(&st.db)
            .await?;
        }
    }
    Ok(ok())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ActivityLogRow {
    pub id: i64,
    pub action: String,
    pub entity: String,
    pub entity_id: Option<i64>,
    pub detail: String,
    pub user_name: Option<String>,
    pub created_at: String,
}

pub async fn activity(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<ActivityLogRow>>> {
    user.staff()?;
    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM activity_logs WHERE organization_id = $1")
            .bind(user.org_id)
            .fetch_one(&st.db)
            .await?;
    let items: Vec<ActivityLogRow> = sqlx::query_as(
        "SELECT id, action, entity, entity_id, detail, user_name, created_at \
         FROM activity_logs WHERE organization_id = $1 \
         ORDER BY id DESC LIMIT $2 OFFSET $3",
    )
    .bind(user.org_id)
    .bind(p.per_page())
    .bind(p.offset())
    .fetch_all(&st.db)
    .await?;
    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}
