// Loaded by BUN_OPTIONS=--preload in machines of snowglob. Bun keeps a stock of random numbers in its memory, for getRandomValues and for
// all of its UUIDs, so copies of a running program would hand out the same ones. Here they come from the generator behind
// crypto.randomBytes, which asks the system each time. To do without: set BUN_OPTIONS to something else, or to nothing.
const c = require('crypto');
const web = Object.getPrototypeOf(globalThis.crypto);
const { getRandomValues, randomUUID } = web;
const { randomUUID: nodeUUID } = c;
const v7 = Bun.randomUUIDv7;
const uuid = () => {
  const b = c.randomBytes(16);
  b[6] = (b[6] & 15) | 64;
  b[8] = (b[8] & 63) | 128;
  return hex(b);
};
const hex = (b) => b.toString('hex').replace(/^(.{8})(.{4})(.{4})(.{4})/, '$1-$2-$3-$4-');
// The originals run first: whatever Bun refuses, it still gets to refuse.
web.getRandomValues = { getRandomValues(a) {
  getRandomValues.call(this, a);
  c.randomFillSync(new Uint8Array(a.buffer, a.byteOffset, a.byteLength));
  return a;
} }.getRandomValues;
web.randomUUID = { randomUUID() {
  randomUUID.call(this);
  return uuid();
} }.randomUUID;
c.randomUUID = function randomUUID(options) {
  nodeUUID(options);
  return uuid();
};
if (v7) {
  // Its time and count stay; the 62 random bits behind them are new.
  Bun.randomUUIDv7 = function randomUUIDv7(...a) {
    v7(...a);
    const b = v7('buffer', ...a.slice(typeof a[0] === 'string' || a[0] === undefined ? 1 : 0));
    c.randomFillSync(b, 8);
    b[8] = (b[8] & 63) | 128;
    return a[0] === 'buffer' ? b : a[0] === 'base64' || a[0] === 'base64url' ? b.toString(a[0]) : hex(b);
  };
}
// Threads don't load what the main one was told to.
const t = require('worker_threads');
for (const o of [globalThis, t]) {
  const Plain = o.Worker;
  o.Worker = class Worker extends Plain {
    constructor(file, options) {
      super(file, { ...options, preload: [__filename].concat(options?.preload ?? []) });
    }
  };
}
