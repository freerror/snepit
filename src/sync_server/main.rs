//! One private mirror per database. Default to loopback; terminate public HTTPS at a reverse proxy.
//! The mirror keys revisions by Git OID. Snippet and project UUIDs stay inside encrypted snapshots.
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use snepit::sync_wire::{Advance, MAX_PACKET, Packet, full_oid};
use std::{env, sync::Arc};
use subtle::ConstantTimeEq;
use tokio_postgres::{Client, NoTls};
use zeroize::Zeroizing;

type Api<T> = Result<T, StatusCode>;
type Db = Arc<Client>;
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS snepit_revisions (id text PRIMARY KEY, parents text[] NOT NULL, packet bytea NOT NULL);
CREATE TABLE IF NOT EXISTS snepit_head (singleton boolean PRIMARY KEY CHECK(singleton), tip text REFERENCES snepit_revisions(id));
INSERT INTO snepit_head VALUES (true,NULL) ON CONFLICT DO NOTHING";
fn db_error(e: tokio_postgres::Error) -> StatusCode {
    eprintln!("Sync database error: {e}");
    StatusCode::SERVICE_UNAVAILABLE
}

async fn authorize(
    State(key): State<Arc<Zeroizing<String>>>,
    req: Request,
    next: Next,
) -> Api<Response> {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "));
    if !token.is_some_and(|s| bool::from(s.ct_eq(key.as_bytes()))) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(next.run(req).await)
}
async fn head(State(db): State<Db>) -> Api<Json<Option<String>>> {
    Ok(Json(
        db.query_one("SELECT tip FROM snepit_head WHERE singleton", &[])
            .await
            .map_err(db_error)?
            .get(0),
    ))
}
async fn advance(State(db): State<Db>, Json(change): Json<Advance>) -> Api<StatusCode> {
    full_oid(&change.next).map_err(|_| StatusCode::BAD_REQUEST)?;
    // PostgreSQL rechecks the WHERE predicate after a concurrent updater releases the row.
    // The immutable parent DAG also rules out a valid CAS that rewinds or replaces history.
    let n = db
        .execute(
            "WITH RECURSIVE ancestors(id) AS (
        SELECT id FROM snepit_revisions WHERE id=$1 UNION
        SELECT unnest(r.parents) FROM snepit_revisions r JOIN ancestors a ON r.id=a.id)
        UPDATE snepit_head SET tip=$1 WHERE singleton AND tip IS NOT DISTINCT FROM $2::text
        AND EXISTS(SELECT FROM ancestors) AND ($2 IS NULL OR $2 IN (SELECT id FROM ancestors))",
            &[&change.next, &change.expected],
        )
        .await
        .map_err(db_error)?;
    if n == 0 {
        Err(StatusCode::CONFLICT)
    } else {
        Ok(StatusCode::NO_CONTENT)
    }
}
async fn fetch(State(db): State<Db>, Path(id): Path<String>) -> Api<Vec<u8>> {
    Ok(db
        .query_opt("SELECT packet FROM snepit_revisions WHERE id=$1", &[&id])
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?
        .get(0))
}
async fn exists(State(db): State<Db>, Path(id): Path<String>) -> Api<StatusCode> {
    db.query_opt("SELECT 1 FROM snepit_revisions WHERE id=$1", &[&id])
        .await
        .map_err(db_error)?
        .map(|_| StatusCode::OK)
        .ok_or(StatusCode::NOT_FOUND)
}
async fn put(State(db): State<Db>, Path(id): Path<String>, bytes: Bytes) -> Api<StatusCode> {
    let oid = full_oid(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let packet = Packet::parse(&bytes, oid).map_err(|_| StatusCode::BAD_REQUEST)?;
    let parents: Vec<_> = packet.parents.iter().map(ToString::to_string).collect();
    // Only admit complete subgraphs. Replays of an immutable upload are idempotent.
    let n = db.execute("INSERT INTO snepit_revisions SELECT $1,$2::text[],$3 WHERE NOT EXISTS
        (SELECT FROM unnest($2::text[]) p WHERE NOT EXISTS (SELECT FROM snepit_revisions WHERE id=p))
        ON CONFLICT DO NOTHING", &[&id,&parents,&bytes.as_ref()]).await.map_err(db_error)?;
    if n == 0 {
        exists(State(db), Path(id)).await.map_err(|s| {
            if s == StatusCode::NOT_FOUND {
                StatusCode::CONFLICT
            } else {
                s
            }
        })?;
    }
    Ok(StatusCode::NO_CONTENT)
}
fn routes(db: Db, token: Zeroizing<String>) -> Router {
    Router::new()
        .route("/head", get(head).put(advance))
        .route("/revisions/{id}", get(fetch).head(exists).put(put))
        .layer(DefaultBodyLimit::max(MAX_PACKET))
        .with_state(db)
        .layer(middleware::from_fn_with_state(Arc::new(token), authorize))
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    if env::args().skip(1).any(|s| s == "--help" || s == "-h") {
        println!(
            "Serve one encrypted Snepit vault mirror per private PostgreSQL database.\nSet DATABASE_URL (local/private PostgreSQL), SNEPIT_SYNC_TOKEN (random, 32+ characters)\nand optionally SNEPIT_SYNC_PORT (default 8765) and SNEPIT_SYNC_BIND (default 127.0.0.1).\nForward HTTPS from a TLS reverse proxy. Never supply the vault passphrase to the server."
        );
        return Ok(());
    }
    let token = Zeroizing::new(
        env::var("SNEPIT_SYNC_TOKEN")
            .context("Set SNEPIT_SYNC_TOKEN to a random bearer token of at least 32 characters")?,
    );
    ensure!(token.len() >= 32, "Sync token too short");
    let (db, connection) = tokio_postgres::connect(
        &env::var("DATABASE_URL")
            .context("Set DATABASE_URL to a private PostgreSQL database for this vault")?,
        NoTls,
    )
    .await?;
    let connection = tokio::spawn(connection);
    db.batch_execute(SCHEMA).await?;
    let port: u16 = env::var("SNEPIT_SYNC_PORT")
        .unwrap_or_else(|_| "8765".into())
        .parse()?;
    let bind = env::var("SNEPIT_SYNC_BIND")
        .unwrap_or_else(|_| "127.0.0.1".into())
        .parse::<std::net::IpAddr>()
        .context("SNEPIT_SYNC_BIND must be an IP address")?;
    let listener = tokio::net::TcpListener::bind((bind, port)).await?;
    eprintln!(
        "Snepit mirror listening on {} (publish through an HTTPS proxy)",
        listener.local_addr()?
    );
    let api = routes(Arc::new(db), token);
    tokio::select! {
        result = async { axum::serve(listener, api).await } => result?,
        // The API cannot serve without its database; let the supervisor reconnect it.
        result = connection => {
            result?.context("PostgreSQL disconnected")?;
            anyhow::bail!("PostgreSQL connection closed");
        }
    }
    Ok(())
}
