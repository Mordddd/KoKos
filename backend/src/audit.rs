use crate::{auth::CurrentUser, error::AppResult, time};
use sqlx::{Any, Executor};

/// Writes an entry to the audit trail. Call inside the same transaction as the change.
pub async fn log<'e, E>(
    ex: E,
    user: &CurrentUser,
    action: &str,
    entity: &str,
    entity_id: i64,
    detail: impl AsRef<str>,
) -> AppResult<()>
where
    E: Executor<'e, Database = Any>,
{
    sqlx::query(
        "INSERT INTO activity_logs (organization_id, user_id, user_name, action, entity, entity_id, detail, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(user.org_id)
    .bind(user.id)
    .bind(user.name.as_str())
    .bind(action)
    .bind(entity)
    .bind(entity_id)
    .bind(detail.as_ref())
    .bind(time::now_str())
    .execute(ex)
    .await?;
    Ok(())
}

/// A notification for everyone who runs the kos (owner and staff).
pub async fn notify_staff<'e, E>(
    ex: E,
    org_id: i64,
    kind: &str,
    title: &str,
    body: &str,
    link: &str,
) -> AppResult<()>
where
    E: Executor<'e, Database = Any>,
{
    sqlx::query(
        "INSERT INTO notifications (organization_id, user_id, audience, kind, title, body, link, created_at) \
         VALUES ($1, NULL, 'staff', $2, $3, $4, $5, $6)",
    )
    .bind(org_id)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(link)
    .bind(time::now_str())
    .execute(ex)
    .await?;
    Ok(())
}

/// A notification for the login account of one tenant, if the tenant has one.
pub async fn notify_tenant<'e, E>(
    ex: E,
    org_id: i64,
    tenant_id: i64,
    kind: &str,
    title: &str,
    body: &str,
    link: &str,
) -> AppResult<()>
where
    E: Executor<'e, Database = Any>,
{
    sqlx::query(
        "INSERT INTO notifications (organization_id, user_id, audience, kind, title, body, link, created_at) \
         SELECT $1, u.id, 'user', $2, $3, $4, $5, $6 FROM users u WHERE u.tenant_id = $7 AND u.active = 1",
    )
    .bind(org_id)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(link)
    .bind(time::now_str())
    .bind(tenant_id)
    .execute(ex)
    .await?;
    Ok(())
}
