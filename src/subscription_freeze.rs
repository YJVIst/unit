//! Subscription suspension keeps login and account recovery available.
use crate::{Api, App, auth, bad, secrets};
use sqlx::Row;
pub async fn frozen(s: &App, uid: i64) -> Api<bool> {
    Ok(
        sqlx::query_scalar("SELECT subscription_frozen FROM users WHERE id=$1")
            .bind(uid)
            .fetch_one(&s.db)
            .await?,
    )
}
pub async fn apply(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    uid: i64,
    value: bool,
) -> Api<()> {
    let old: bool = sqlx::query_scalar(
        "SELECT subscription_frozen FROM users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| bad("用户不存在"))?;
    if old == value {
        return Ok(());
    }
    sqlx::query("UPDATE users SET subscription_frozen=$2,edit_version=edit_version+1 WHERE id=$1")
        .bind(uid)
        .bind(value)
        .execute(&mut **tx)
        .await?;
    if value {
        sqlx::query("UPDATE online_devices SET admitted=false WHERE user_id=$1")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM node_online WHERE user_id=$1")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
    } else {
        // Old shared credentials must not become usable again after an administrator releases a freeze.
        let token = auth::random_token();
        sqlx::query(
            "UPDATE proxy_credentials SET token=$2,token_hash=$3,password=$4 WHERE user_id=$1",
        )
        .bind(uid)
        .bind(secrets::seal(s, &token)?)
        .bind(secrets::digest(&token))
        .bind(secrets::seal(s, &uuid::Uuid::new_v4().to_string())?)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
pub async fn disable(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    uid: i64,
    actor: Option<i64>,
) -> Api<()> {
    let u = sqlx::query("SELECT role FROM users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE")
        .bind(uid)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| bad("用户不存在"))?;
    if actor == Some(uid) {
        return Err(bad("不能通过告警停用自己的账户"));
    }
    if u.get::<String,_>("role")=="admin" && !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id<>$1 AND role='admin' AND enabled AND deleted_at IS NULL)").bind(uid).fetch_one(&mut **tx).await? {return Err(bad("必须保留至少一位启用的管理员"));}
    apply(s, tx, uid, true).await?;
    sqlx::query("UPDATE users SET enabled=false,edit_version=edit_version+1 WHERE id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
