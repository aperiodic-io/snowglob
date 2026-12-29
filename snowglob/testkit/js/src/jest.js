// `testEnvironment` for Jest: a database for each test file, there before the file and what it imports are evaluated.
// With testEnvironmentOptions: { scope: "test" }, one for each test instead, there before its beforeEach hooks.
import { NOWHERE, setenv, Testkit, TestkitError } from "./index.js";
import { need } from "./need.js";

/** The same on top of another environment, such as jest-environment-jsdom. */
export function withFork(Base) {
  return class ForkEnvironment extends Base {
    constructor(config, context) {
      super(config, context);
      this.scope = config.projectConfig.testEnvironmentOptions.scope ?? "file";
      if (!["file", "test"].includes(this.scope)) throw new TestkitError(`testEnvironmentOptions: 'scope' is '${this.scope}' but must be one of: file, test.`);
    }

    async setup() {
      await super.setup();
      this.kit = await Testkit.open();
      if (this.scope === "file") await this.renew();
      else setenv(Object.fromEntries(this.kit.config.env.map((name) => [name, NOWHERE])), this.global.process.env);
    }

    async renew() {
      this.fork = await this.kit.fork();
      setenv(this.fork.env, this.global.process.env); // a copy that belongs to this file
    }

    async discard() {
      const f = this.fork;
      this.fork = undefined;
      await f?.drop();
    }

    async handleTestEvent(event, state) {
      await super.handleTestEvent?.(event, state);
      if (this.scope !== "test") return;
      const runs = event.test?.mode !== "skip" && event.test?.mode !== "todo";
      if (event.name === "test_start" && runs) await this.renew();
      if (event.name === "test_done") await this.discard();
    }

    async teardown() {
      try {
        await this.discard();
        await this.kit?.close();
      } finally {
        await super.teardown();
      }
    }
  };
}

const node = await need("jest-environment-node", "snowglob-testkit/jest needs jest-environment-node, which comes with Jest 28 and later");
export default withFork(node.TestEnvironment ?? node.default.TestEnvironment ?? node.default);
