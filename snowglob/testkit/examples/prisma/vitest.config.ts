import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    globalSetup: "snowglob-testkit/setup", // builds the seed
    setupFiles: "snowglob-testkit/vitest-file", // a database for each test file, in DATABASE_URL
  },
});
