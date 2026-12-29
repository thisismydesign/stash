mod pictures;
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode as Status, header},
    middleware::{Next, from_fn},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};
use tracing_subscriber::EnvFilter;
use umber::{Access, Caller, ClientAddr, Config, Context, Umber, sqlx};
use uuid::Uuid;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,postrust_core=warn,sqlx=warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let app = Umber::new(Config::from_env()?)?
        .function("stash", Access::Public, routes)
        .function("pictures", Access::Session, pictures::routes);
    if std::env::args().nth(1).as_deref() == Some("convert-pictures") {
        return pictures::convert(app.context()).await;
    }
    let address = std::env::var("UMBER_LISTEN").unwrap_or_else(|_| "127.0.0.1:8000".into());
    app.serve(tokio::net::TcpListener::bind(address).await?)
        .await?;
    Ok(())
}

struct Stash {
    ctx: Context,
    docs: Value,
}

type App = Arc<Stash>;
type Error = (Status, Json<Value>);
type Answer = Result<Response, Error>;

fn error(status: Status, message: &str) -> Error {
    (status, Json(json!({"error":message})))
}

fn internal(cause: impl std::fmt::Display) -> Error {
    tracing::error!(%cause, "Stash request failed");
    error(
        Status::INTERNAL_SERVER_ERROR,
        "Could not complete the request.",
    )
}

fn missing() -> Error {
    error(Status::NOT_FOUND, "Not found.")
}

fn routes(ctx: Context) -> Router {
    let mut docs: Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/stash.json"))).unwrap();
    fill(&mut docs, &ctx);
    Router::new()
        .route("/agent", get(agent))
        .route("/openapi.json", get(openapi))
        .route("/rest-openapi.json", get(rest_openapi))
        .route("/signup", post(signup))
        .route("/token", post(token))
        .route("/image", get(image))
        .fallback(async || missing())
        .layer(from_fn(no_store))
        .with_state(Arc::new(Stash { ctx, docs }))
}

fn fill(value: &mut Value, ctx: &Context) {
    match value {
        Value::String(s) => {
            *s = s
                .replace("{{url}}", ctx.public_url.trim_end_matches('/'))
                .replace("{{site}}", ctx.site_url.trim_end_matches('/'))
                .replace("{{key}}", &ctx.publishable_key)
        }
        Value::Array(a) => a.iter_mut().for_each(|v| fill(v, ctx)),
        Value::Object(o) => o.values_mut().for_each(|v| fill(v, ctx)),
        _ => {}
    }
}

async fn no_store(req: axum::extract::Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

async fn agent(State(app): State<App>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        app.docs["agent"].as_str().unwrap().to_owned(),
    )
}

async fn openapi(State(app): State<App>) -> Json<Value> {
    Json(app.docs["openapi"].clone())
}

async fn rest_openapi(State(app): State<App>) -> Answer {
    let mut spec = app.ctx.rest_description().await.map_err(internal)?;
    let api = &app.docs["endpoints"];
    let url = url::Url::parse(api["rest"].as_str().unwrap()).map_err(internal)?;
    for field in ["paths", "definitions"] {
        if let Some(items) = spec[field].as_object_mut() {
            items.retain(|name, _| {
                matches!(
                    name.trim_start_matches('/'),
                    "boards" | "rpc/share_board" | "rpc/unshare_board"
                )
            });
        }
    }
    spec["host"] = json!(&url[url::Position::BeforeHost..url::Position::AfterPort]);
    spec["basePath"] = json!(url.path());
    spec["schemes"] = json!([url.scheme()]);
    spec["info"] = json!({"title":"Stash data","version":"1","description":"The user’s boards, including sharing and unsharing."});
    spec["securityDefinitions"] = json!({
        "apikey":{"type":"apiKey","in":"header","name":"apikey","description":format!("Always {}",app.ctx.publishable_key)},
        "session":{"type":"apiKey","in":"header","name":"Authorization","description":format!("Bearer <access_token> from {}",api["openapi"].as_str().unwrap())}
    });
    spec["security"] = json!([{"apikey":[], "session":[]}]);
    Ok(Json(spec).into_response())
}

async fn throttle(
    ctx: &Context,
    ip: ClientAddr,
    route: &str,
    limit: i64,
    message: &str,
) -> Result<(), Error> {
    let mut tx = ctx.begin(&Caller::service()).await.map_err(internal)?;
    let caller = ip.0.to_string();
    sqlx::query("select pg_advisory_xact_lock(hashtext($1), hashtext($2))")
        .bind(&caller)
        .bind(route)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    sqlx::query("delete from public.throttle where at < now() - interval '1 day'")
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    let result = sqlx::query("insert into public.throttle(caller,route) select $1,$2
        where (select count(*) from public.throttle where caller=$1 and route=$2 and at >= now() - interval '1 hour') < $3")
        .bind(&caller).bind(route).bind(limit).execute(&mut *tx).await.map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    if result.rows_affected() == 0 {
        return Err(error(Status::TOO_MANY_REQUESTS, message));
    }
    Ok(())
}

static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").unwrap());

async fn signup(
    State(app): State<App>,
    Extension(ip): Extension<ClientAddr>,
    body: Bytes,
) -> Answer {
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let email = body["email"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !EMAIL.is_match(&email) {
        return Err(error(Status::BAD_REQUEST, "A valid email is required."));
    }
    let min = app.docs["minPassword"].as_u64().unwrap() as usize;
    let chosen = body.get("password");
    let password = match chosen {
        None => URL_SAFE_NO_PAD.encode(rand::random::<[u8; 18]>()),
        Some(Value::String(p)) if p.encode_utf16().count() >= min => p.clone(),
        _ => {
            return Err(error(
                Status::BAD_REQUEST,
                &format!("The password needs at least {min} characters."),
            ));
        }
    };
    throttle(
        &app.ctx,
        ip,
        "signup",
        5,
        "Too many sign-ups from this address. Try again in an hour.",
    )
    .await?;
    let user = app.ctx.create_user(&email, &password).await.map_err(|e| {
        if e.code == "email_exists" {
            error(
                Status::CONFLICT,
                "This email already has an account. Sign in instead.",
            )
        } else if e.status == Status::UNPROCESSABLE_ENTITY {
            error(Status::BAD_REQUEST, &e.message)
        } else {
            internal(e)
        }
    })?;
    let session = match app.ctx.mint_session(&user.email).await {
        Ok(session) => session,
        Err(e) => {
            if let Err(cleanup) = app.ctx.delete_user(user.id).await {
                tracing::error!(%cleanup, "Could not undo signup");
            }
            return Err(internal(e));
        }
    };
    let mut response = json!({"email":email, "session":session, "api":app.docs["endpoints"]});
    if chosen.is_none() {
        response["password"] = json!(password);
    }
    Ok((Status::CREATED, Json(response)).into_response())
}

async fn token(
    State(app): State<App>,
    Extension(ip): Extension<ClientAddr>,
    headers: HeaderMap,
) -> Answer {
    throttle(
        &app.ctx,
        ip,
        "token",
        60,
        "Too many attempts from this address. Try again in an hour.",
    )
    .await?;
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let key = match auth.split_once(char::is_whitespace) {
        Some((scheme, value)) if scheme.eq_ignore_ascii_case("Bearer") => value.trim(),
        _ => auth,
    };
    if !key.starts_with(app.docs["keyPrefix"].as_str().unwrap()) {
        return Err(error(
            Status::UNAUTHORIZED,
            "Send the agent key as Authorization: Bearer <key>.",
        ));
    }
    let hash = format!("{:x}", Sha256::digest(key.as_bytes()));
    let mut tx = app.ctx.begin(&Caller::service()).await.map_err(internal)?;
    let owner: Uuid = sqlx::query_scalar("update public.api_keys set last_used_at=now() where key_hash=$1 and revoked_at is null returning owner")
        .bind(hash).fetch_optional(&mut *tx).await.map_err(internal)?
        .ok_or_else(|| error(Status::UNAUTHORIZED, "Unknown or revoked key."))?;
    tx.commit().await.map_err(internal)?;
    let user = app.ctx.user(owner).await.map_err(internal)?;
    if user.email.is_empty() {
        return Err(error(
            Status::UNAUTHORIZED,
            "The key's owner no longer exists.",
        ));
    }
    let session = app.ctx.mint_session(&user.email).await.map_err(internal)?;
    Ok(Json(json!({"session":session, "api":app.docs["endpoints"]})).into_response())
}

async fn image(State(app): State<App>, Query(params): Query<HashMap<String, String>>) -> Answer {
    let token = params
        .get("token")
        .filter(|s| !s.is_empty())
        .ok_or_else(missing)?;
    let mut tx = app.ctx.begin(&Caller::service()).await.map_err(internal)?;
    let path: String = sqlx::query_scalar(
        "select image from public.boards where share_token=$1 and image like owner::text || '/%'",
    )
    .bind(token)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?
    .ok_or_else(missing)?;
    tx.commit().await.map_err(internal)?;
    let location = app
        .ctx
        .sign_object(app.docs["bucket"].as_str().unwrap(), &path, 3600)
        .await
        .map_err(|_| missing())?;
    let location = if pictures::is_pair(&path) {
        let (_, query) = location.split_once('?').ok_or_else(missing)?;
        format!(
            "{}/_pictures/{path}?{query}",
            app.ctx.site_url.trim_end_matches('/')
        )
    } else {
        location
    };
    Ok((Status::FOUND, [(header::LOCATION, location)]).into_response())
}
