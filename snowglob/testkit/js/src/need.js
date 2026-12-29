import { createRequire } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { TestkitError } from "./config.js";

/** Internal: the seed was deleted since we last saw it. It is built again. */
export class SeedGone extends Error {}

/** Import a package that the project brings along, wherever this one is installed or linked from. */
export async function need(name, otherwise) {
  let path = name;
  try {
    path = pathToFileURL(createRequire(join(process.cwd(), "_")).resolve(name)).href;
  } catch {
    // Not there; perhaps next to us.
  }
  try {
    return await import(path);
  } catch (e) {
    if (e.code !== "ERR_MODULE_NOT_FOUND") throw e;
    throw new TestkitError(otherwise);
  }
}
