import js from "@eslint/js";
import tseslint from "typescript-eslint";
import prettierRecommended from "eslint-plugin-prettier/recommended";
import { recommended as stash } from "./lint/index.ts";

export default tseslint.config(
  {
    ignores: [
      "node_modules",
      "server/target",
      "app/dist",
      "supabase/.temp",
      "test-results",
      "playwright-report",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  prettierRecommended,
  stash,
);
