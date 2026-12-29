import assert from "node:assert/strict";
import { test } from "node:test";
import { pictureUrl, servePicture, thumbnail } from "../app/pictures.ts";

const site = "https://example.org";
const api = "https://api.example.org";
const file = crypto.randomUUID() + "/" + crypto.randomUUID() + ".full";
const signed = api + "/storage/v1/object/sign/images/" + file + "?token=valid";
const route = pictureUrl(signed, api);

test("only private Stash pairs use the proxy", () => {
  assert.equal(route, "/_pictures/" + file + "?token=valid");
  assert.equal(thumbnail(file), file.replace(".full", ".thumb"));
  assert.equal(thumbnail("foreign/path.full"), "foreign/path.full");
  assert.equal(pictureUrl(signed, site), signed);
  const legacy = signed.replace(".full", "");
  assert.equal(pictureUrl(legacy, api), legacy);
});

test("the edge cache is scoped to an authorized URL and expires with it", async (t) => {
  const data = new Map<string, Response>();
  const edge = {
    cache: {
      async match(key: string) {
        return data.get(key)?.clone();
      },
      async put(key: string, response: Response) {
        data.set(key, response);
      },
    },
    waitUntil(work: Promise<void>) {
      void work;
    },
  };
  const expires = Date.now() + 60_000;
  const origin = t.mock.method(globalThis, "fetch", async (url: URL) =>
    url.href === signed
      ? new Response("picture", {
          headers: {
            "Content-Type": "image/webp",
            Expires: new Date(expires).toUTCString(),
            "Set-Cookie": "secret=1",
          },
        })
      : new Response("denied", { status: 403 }),
  );
  const get = (path: string, backend = api) =>
    servePicture(new Request(site + path), backend, edge);
  const first = await get(route);
  assert.equal(first.headers.get("X-Stash-Cache"), "MISS");
  assert.equal(await first.text(), "picture");
  const hit = await get(route);
  assert.equal(hit.headers.get("X-Stash-Cache"), "HIT");
  assert.equal(hit.headers.get("Set-Cookie"), null);
  assert.match(hit.headers.get("Cache-Control")!, /^private, max-age=\d+, must-revalidate$/);
  assert.equal(await hit.text(), "picture");
  assert.equal(origin.mock.callCount(), 1);
  for (const path of [
    route.split("?")[0],
    route + "&token=bad",
    route.replace("valid", "bad"),
    route.replace(".full", ".thumb"),
  ]) {
    assert.equal((await get(path)).status, 404);
  }
  assert.equal((await get(route, "https://other.example.org")).status, 404);
  assert.equal(data.size, 1);
  assert.ok(![...data.keys()][0].includes("valid"));
  t.mock.method(Date, "now", () => expires);
  assert.equal((await get(route)).status, 404);
});

test("unsafe or unsigned responses never enter the cache", async (t) => {
  const origin = t.mock.method(globalThis, "fetch");
  for (const [type, expires] of [
    ["text/html", "Thu, 01 Jan 2099 00:00:00 GMT"],
    ["image/png", "invalid"],
  ]) {
    origin.mock.mockImplementation(
      async () => new Response("unsafe", { headers: { "Content-Type": type, Expires: expires } }),
    );
    const response = await servePicture(new Request(site + route), api);
    assert.equal(response.status, 404);
    assert.equal(response.headers.get("Cache-Control"), "no-store");
  }
});
