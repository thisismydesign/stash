use super::{Answer, error, internal};
use axum::{
    Extension, Json, Router,
    body::{Body, Bytes, to_bytes},
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, Request, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use image::{ImageFormat, ImageReader};
use serde_json::json;
use std::io::Cursor;
use umber::{Caller, Context};
use uuid::Uuid;

const MAX: usize = 5 * 1024 * 1024;

pub fn routes(ctx: Context) -> Router {
    Router::new()
        .route("/", post(upload))
        .layer(DefaultBodyLimit::max(MAX))
        .with_state(ctx)
}

async fn upload(
    State(ctx): State<Context>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Answer {
    let owner = caller
        .user_id()
        .filter(|_| caller.role == "authenticated")
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "Sign in first."))?;
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|m| m.to_str().ok())
        .unwrap_or("");
    if !matches!(
        mime,
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/avif"
    ) {
        return Err(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Unsupported image.",
        ));
    }
    let pair = Pair::new(&ctx, owner);
    pair.write(&bytes, mime).await.map_err(internal)?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"path":pair.full,"thumbnail":pair.thumb})),
    )
        .into_response())
}

struct Pair<'a> {
    ctx: &'a Context,
    full: String,
    thumb: String,
}

impl<'a> Pair<'a> {
    fn new(ctx: &'a Context, owner: Uuid) -> Self {
        let name = format!("{owner}/{}", Uuid::new_v4());
        Self {
            ctx,
            full: format!("{name}.full"),
            thumb: format!("{name}.thumb"),
        }
    }

    async fn put(&self, method: &str, path: &str, bytes: Bytes, mime: &str) -> anyhow::Result<()> {
        let req = Request::builder()
            .method(method)
            .uri(format!("/storage/v1/object/images/{path}"))
            .header("apikey", &self.ctx.secret_key)
            .header(header::CONTENT_TYPE, mime)
            .body(Body::from(bytes))?;
        let status = self.ctx.send(req).await.status();
        anyhow::ensure!(status.is_success(), "Image storage failed ({status})");
        Ok(())
    }

    async fn render(&self, options: &str) -> Option<(Bytes, String)> {
        let req = Request::builder()
            .uri(format!(
                "/storage/v1/render/image/authenticated/images/{}?format=webp&{options}",
                self.full
            ))
            .header("apikey", &self.ctx.secret_key)
            .body(Body::empty())
            .ok()?;
        let response = self.ctx.send(req).await;
        if !response.status().is_success() {
            return None;
        }
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)?
            .to_str()
            .ok()?
            .to_owned();
        let bytes = to_bytes(response.into_body(), MAX).await.ok()?;
        Some((bytes, mime))
    }

    async fn remove(&self) {
        let req = Request::builder()
            .method("DELETE")
            .uri("/storage/v1/object/images")
            .header("apikey", &self.ctx.secret_key)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"prefixes":[self.full,self.thumb]}).to_string(),
            ))
            .unwrap();
        if !self.ctx.send(req).await.status().is_success() {
            tracing::warn!("Could not remove unused pictures");
        }
    }

    async fn write(&self, original: &Bytes, mime: &str) -> anyhow::Result<()> {
        self.put("POST", &self.full, original.clone(), mime).await?;
        let thumbnail = self
            .render("width=720&height=480&resize=contain&quality=82")
            .await;
        let (bytes, kind) = thumbnail.unwrap_or_else(|| (original.clone(), mime.to_owned()));
        if let Err(e) = self.put("POST", &self.thumb, bytes, &kind).await {
            self.remove().await;
            return Err(e);
        }
        if let Some(size) = static_size(original)
            && let Some((bytes, kind)) = self.render("quality=92").await
            && bytes.len() < original.len()
            && dimensions(&bytes) == Some(size)
        {
            if let Err(e) = self.put("PUT", &self.full, bytes, &kind).await {
                tracing::warn!(%e, "Keeping the original picture");
            }
        }
        Ok(())
    }
}

fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn static_size(data: &[u8]) -> Option<(u32, u32)> {
    match image::guess_format(data).ok()? {
        ImageFormat::Jpeg => dimensions(data),
        ImageFormat::Png if !data.windows(4).any(|w| w == b"acTL") => dimensions(data),
        _ => None,
    }
}

pub fn is_pair(path: &str) -> bool {
    path.strip_suffix(".full")
        .and_then(|stem| stem.split_once('/'))
        .is_some_and(|(owner, id)| {
            [owner, id]
                .iter()
                .all(|part| Uuid::parse_str(part).is_ok_and(|value| value.to_string() == *part))
        })
}

pub async fn convert(ctx: &Context) -> anyhow::Result<()> {
    let mut tx = ctx.begin(&Caller::service()).await?;
    let boards: Vec<(Uuid, Uuid, String, String)> = umber::sqlx::query_as(
        "select b.id, b.owner, b.image, o.version from public.boards b
         join storage.objects o on o.bucket_id='images' and o.name=b.image
         where b.image like b.owner::text || '/%' and o.archived_at is null and not o.is_delete_marker"
    ).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let mut converted = 0;
    for (id, owner, path, version) in boards {
        if is_pair(&path) {
            continue;
        }
        let mut url = url::Url::parse("http://localhost/storage/v1/object/authenticated/images")?;
        anyhow::ensure!(
            !path.split('/').any(|p| matches!(p, "." | ".." | "")),
            "Invalid picture path"
        );
        url.path_segments_mut().unwrap().extend(path.split('/'));
        let req = Request::builder()
            .uri(url.path())
            .header("apikey", &ctx.secret_key)
            .body(Body::empty())?;
        let response = ctx.send(req).await;
        anyhow::ensure!(
            response.status().is_success(),
            "Could not load board picture for {id}"
        );
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .ok_or_else(|| anyhow::anyhow!("Missing image type"))?
            .to_str()?
            .to_owned();
        let original = to_bytes(response.into_body(), MAX).await?;
        let pair = Pair::new(ctx, owner);
        pair.write(&original, &mime).await?;

        let mut tx = ctx.begin(&Caller::service()).await?;
        let edited: Option<String> = umber::sqlx::query_scalar(
            "select b.updated_at::text from public.boards b join storage.objects o on o.name=b.image
             where b.id=$1 and b.owner=$2 and b.image=$3 and o.bucket_id='images' and o.version=$4
             and o.archived_at is null and not o.is_delete_marker for update of b for share of o"
        ).bind(id).bind(owner).bind(&path).bind(&version).fetch_optional(&mut *tx).await?;
        let Some(edited) = edited else {
            tx.rollback().await?;
            pair.remove().await;
            continue;
        };
        umber::sqlx::query("update public.boards set image=$1 where id=$2")
            .bind(&pair.full)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        umber::sqlx::query("update public.boards set updated_at=$1::text::timestamptz where id=$2")
            .bind(edited)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        converted += 1;
    }
    println!("Converted {converted}. Original objects retained.");
    Ok(())
}
