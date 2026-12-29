import { IMAGE_BUCKET, IMAGE_MAX_BYTES, IMAGE_TYPES } from "@shared/tables.ts";
import { pictureUrl, thumbnail } from "../../pictures.ts";
import { API_BASE, supabase } from "./supabase.ts";

export const SIGNED_URL_SECONDS = 3600;

const bucket = () => supabase!.storage.from(IMAGE_BUCKET);

/** Puts the file in the owner's folder under a fresh name and returns its path. */
export async function uploadImage(owner: string, file: File): Promise<string> {
  if (!IMAGE_TYPES.includes(file.type)) throw new Error("Use a PNG, JPEG, GIF, WebP or AVIF.");
  if (file.size > IMAGE_MAX_BYTES) throw new Error("Pictures may be up to 5 MB.");
  if (import.meta.env.VITE_UMBER_PICTURES === "true") {
    const { data, error } = await supabase!.functions.invoke<{ path: string }>("pictures", {
      body: file,
      headers: { "Content-Type": file.type },
    });
    if (error || !data?.path) throw new Error("Could not upload the picture.");
    return data.path;
  }
  const path = `${owner}/${crypto.randomUUID()}`;
  const { error } = await bucket().upload(path, file, { contentType: file.type });
  if (error) throw new Error(error.message);
  return path;
}

/** Best effort: a file that outlives its board costs space, not correctness. */
export const removeImage = (path: string) =>
  bucket()
    .remove(imagePaths(path))
    .then(
      () => undefined,
      () => undefined,
    );

export function imagePaths(path: string) {
  const tile = thumbnail(path);
  return path === tile ? [path] : [path, tile];
}

type Signed = Record<string, { url?: string; at: number }>;
const cacheKey = () => "stash:pictures:" + API_BASE;

export function savedImages(owner: string, paths: string[], now: number): Signed {
  try {
    const saved = JSON.parse(sessionStorage.getItem(cacheKey()) ?? "null");
    if (saved?.owner !== owner) return {};
    const valid: Signed = {};
    for (const path of paths) {
      const entry = saved.urls[path];
      if (entry?.url && entry.at <= now && now - entry.at < (SIGNED_URL_SECONDS - 300) * 1000)
        valid[path] = entry;
    }
    return valid;
  } catch {
    return {};
  }
}

export function saveImages(owner: string | undefined, urls: Signed) {
  try {
    if (owner) sessionStorage.setItem(cacheKey(), JSON.stringify({ owner, urls }));
    else sessionStorage.removeItem(cacheKey());
  } catch {
    // Storage can be disabled or full.
  }
}

export async function signImages(paths: string[]): Promise<Record<string, string>> {
  if (paths.length === 0) return {};
  const { data, error } = await bucket().createSignedUrls(paths, SIGNED_URL_SECONDS);
  if (error) throw new Error(error.message);
  return Object.fromEntries(
    data.flatMap((d) =>
      d.signedUrl && d.path ? [[d.path, pictureUrl(d.signedUrl, API_BASE)]] : [],
    ),
  );
}
