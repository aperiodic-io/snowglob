// Loaded by NODE_OPTIONS=--require in machines of snowglob. crypto.randomUUID() takes its numbers from a stock of 128 that lies in the
// program's memory, so copies of a running program would hand out the same ones. Node has an option against that; this sets it for
// every call. To do without: set NODE_OPTIONS to something else, or to nothing.
'use strict';
try {
  const c = require('crypto');
  const draw = c.randomUUID;
  const web = c.webcrypto && Object.getPrototypeOf(c.webcrypto);
  const webDraw = web && web.randomUUID;
  const fresh = { disableEntropyCache: true };
  const replace = (o, value) => Object.defineProperty(o, 'randomUUID', { ...Object.getOwnPropertyDescriptor(o, 'randomUUID'), value });
  if (draw) {
    replace(c, function randomUUID(options) {
      const object = typeof options === 'object' && options && !Array.isArray(options);
      const known = object && ['undefined', 'boolean'].includes(typeof options.disableEntropyCache);
      // Whatever Node refuses, it still gets to refuse.
      return draw(known || options === undefined ? fresh : options);
    });
  }
  if (webDraw) {
    // A method, as the original: it can't be called with `new`.
    replace(web, { randomUUID() { return this === c.webcrypto ? draw(fresh) : webDraw.call(this); } }.randomUUID);
  }
  // A thread that gets an environment of its own doesn't see NODE_OPTIONS, and has a stock of its own, too.
  const t = require('worker_threads');
  const Plain = t.Worker;
  t.Worker = class Worker extends Plain {
    constructor(file, options) {
      const own = options && typeof options.env === 'object' && options.env;
      const args = own && (options.execArgv ?? process.execArgv);
      super(file, Array.isArray(args) ? { ...options, execArgv: [`--require=${__filename}`, ...args] } : options);
    }
  };
  require('module').syncBuiltinESMExports();
} catch { /* A Node without crypto. */ }
