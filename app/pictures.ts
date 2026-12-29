const prefix = "/storage/v1/object/sign/images/";
export const pictureRoute = "/_pictures";
const uuid = "[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}";
const object = new RegExp("^" + uuid + "/" + uuid + "[.](full|thumb)$");

export function thumbnail(path: string) {
  return object.test(path) ? path.replace(/\.full$/, ".thumb") : path;
}

export function pictureUrl(signed: string, backend: string) {
  const url = new URL(signed);
  if (url.origin !== new URL(backend).origin || !url.pathname.startsWith(prefix)) return signed;
  const path = url.pathname.slice(prefix.length);
  return object.test(path) ? pictureRoute + "/" + path + url.search : signed;
}

type EdgeCache = {
  match(key: string): Promise<Response | undefined>;
  put(key: string, value: Response): Promise<void>;
};

type Edge = { cache: EdgeCache; waitUntil(work: Promise<void>): void };

const refuse = () => new Response(null, { status: 404, headers: { "Cache-Control": "no-store" } });

export async function servePicture(request: Request, backend: string, edge?: Edge) {
  const url = new URL(request.url);
  const path = url.pathname.slice(pictureRoute.length + 1);
  if (
    request.method !== "GET" ||
    !url.pathname.startsWith(pictureRoute + "/") ||
    !object.test(path) ||
    !/^\?token=[\w.-]+$/.test(url.search)
  )
    return refuse();

  const source = new URL(prefix + path + url.search, backend);
  // A path alone is never a credential. Bind the cache entry to the backend and the entire signed URL.
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(source.href));
  const hash = Array.from(new Uint8Array(digest), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
  const key = url.origin + "/_picture-cache/" + hash;
  const hit = await edge?.cache.match(key).catch(() => undefined);
  const response = hit ?? (await fetch(source, { redirect: "manual", cache: "no-store" }));
  const mime = response.headers.get("Content-Type")?.split(";")[0];
  if (response.status !== 200 || !mime || !/^image\/(png|jpeg|gif|webp|avif)$/.test(mime))
    return refuse();
  const expires = Date.parse(response.headers.get("Expires") ?? "");
  const ttl = Math.min(3600, Math.floor((expires - Date.now()) / 1000));
  if (!Number.isFinite(ttl) || ttl <= 0) return refuse();
  const headers = {
    "Content-Type": mime,
    "Cache-Control": "private, max-age=" + ttl + ", must-revalidate",
    "Content-Security-Policy": "default-src 'none'; sandbox",
    "X-Content-Type-Options": "nosniff",
    "X-Robots-Tag": "noindex",
    "Referrer-Policy": "no-referrer",
    "X-Stash-Cache": hit ? "HIT" : "MISS",
  };
  const result = new Response(response.body, { headers });
  if (edge && !hit) {
    const copy = result.clone();
    copy.headers.set("Cache-Control", "public, max-age=" + ttl);
    copy.headers.set("Expires", new Date(expires).toUTCString());
    edge.waitUntil(edge.cache.put(key, copy).catch(() => undefined));
  }
  return result;
}
