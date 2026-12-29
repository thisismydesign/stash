import { writeFileSync } from "node:fs";
import { MIN_PASSWORD_LENGTH } from "../shared/api.ts";
import { KEY_PREFIX } from "../shared/keys.ts";
import { IMAGE_BUCKET } from "../shared/tables.ts";
import { agentInstructions, endpoints, openapi } from "../supabase/functions/stash/docs.ts";

const api = {
  pictures: "{{url}}/functions/v1/pictures",
  functions: "{{url}}/functions/v1",
  base: "{{url}}/functions/v1/stash",
  supabase: "{{url}}",
  publishableKey: "{{key}}",
  site: "{{site}}",
};

writeFileSync(
  `${process.env.OUT_DIR}/stash.json`,
  JSON.stringify({
    agent: agentInstructions(api),
    endpoints: endpoints(api),
    openapi: openapi(api),
    minPassword: MIN_PASSWORD_LENGTH,
    keyPrefix: KEY_PREFIX,
    bucket: IMAGE_BUCKET,
  }),
);
