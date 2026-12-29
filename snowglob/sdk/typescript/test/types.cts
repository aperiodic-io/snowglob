// The CommonJS declarations resolve too.
import sdk = require("../dist/cjs/index.js");
async function id(m: sdk.Snowglob): Promise<string> {
  return (await m.machine()).id;
}
export = id;
