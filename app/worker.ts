import { llmsTxt } from "./llms.ts";
import { pictureRoute, servePicture } from "./pictures.ts";

export default {
  fetch(
    request: Request,
    env: { SUPABASE_URL: string },
    ctx: { waitUntil(work: Promise<void>): void },
  ) {
    if (new URL(request.url).pathname.startsWith(pictureRoute + "/")) {
      return servePicture(request, env.SUPABASE_URL, {
        cache: (caches as CacheStorage & { default: Cache }).default,
        waitUntil: (work) => ctx.waitUntil(work),
      });
    }
    return llmsTxt(env.SUPABASE_URL);
  },
};
