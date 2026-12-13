// A static server for the web engine and its tests: what the VPS must do
// for the engine, in a few lines.
//   - Cross-origin isolation on every response (COOP same-origin, COEP
//     require-corp, CORP same-origin): SharedArrayBuffer needs it.
//   - Range requests (206): the decoders read media a chunk at a time.
//   - .wasm as application/wasm (compileStreaming needs the type).
// `node web/engine/test/serve.mjs [port]` serves web/engine/ (dist/, test/).
import { createServer } from 'node:http';
import { open, stat } from 'node:fs/promises';
import { extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
// Signal's worklet beside the engine (its js/ and the module cargo built),
// for the test that mounts a rig: `/signal/…`.
const repo = resolve(root, '../..');
// The session's views page (web-canvas's example, built by dx): `/views/…`.
const views = process.env.VIEWS_DIR ?? join(repo, 'target/dx/views/release/web/public');
const signal = {
  js: join(repo, 'apps/signal/web-assembly/js'),
  wasm: join(repo, 'target/wasm32-unknown-unknown/release/signal_web.wasm'),
};
const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.wav': 'audio/wav', '.f32': 'application/octet-stream', '.png': 'image/png', '.css': 'text/css', '.woff2': 'font/woff2', '.ttf': 'font/ttf', '.svg': 'image/svg+xml' };

export const isolation = {
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Embedder-Policy': 'require-corp',
  'Cross-Origin-Resource-Policy': 'same-origin',
};

export function serve(port = 0) {
  const server = createServer(async (request, response) => {
    let pathname = decodeURIComponent(new URL(request.url, 'http://x').pathname);
    const headers = { ...isolation, 'Cache-Control': 'no-store', 'Accept-Ranges': 'bytes' };
    // A fake of Drive's media API (its docs/web.md): signing answers a
    // token for the fixture file named by `hash`, and `/m/{token}` serves
    // it by range. Only the shapes are Drive's: no HMAC, no sign-in.
    if (pathname === '/studio/api/media/sign' && request.method === 'POST') {
      let body = '';
      for await (const part of request) body += part;
      const { hash } = JSON.parse(body);
      response.writeHead(200, { ...headers, 'Content-Type': 'application/json' });
      return response.end(JSON.stringify({ url: `/m/${Buffer.from(hash).toString('base64url')}`, expires: 3600 }));
    }
    const signed = /^\/studio\/api\/m\/([\w-]+)$/.exec(pathname);
    if (signed) pathname = `/dist/fixture/${Buffer.from(signed[1], 'base64url').toString()}`;
    let path = normalize(join(root, pathname));
    // dx's page asks for its bundle at the root: `/assets/…`.
    if (pathname.startsWith('/assets/')) path = normalize(join(views, pathname));
    if (pathname.startsWith('/views/')) path = normalize(join(views, pathname.slice('/views/'.length) || 'index.html'));
    if (pathname === '/signal/signal_web.wasm') path = signal.wasm;
    else if (pathname.startsWith('/signal/')) path = normalize(join(signal.js, pathname.slice('/signal/'.length)));
    try {
      if (!path.startsWith(root) && !path.startsWith(signal.js) && !path.startsWith(views) && path !== signal.wasm) throw new Error('outside');
      const info = await stat(path);
      if (!info.isFile()) throw new Error('not a file');
      headers['Content-Type'] = types[extname(path)] ?? 'application/octet-stream';
      let [start, end] = [0, info.size - 1];
      const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '');
      if (range) {
        start = Number(range[1]);
        end = Math.min(range[2] ? Number(range[2]) : end, info.size - 1);
        if (start > end) {
          response.writeHead(416, { ...headers, 'Content-Range': `bytes */${info.size}` });
          return response.end();
        }
        headers['Content-Range'] = `bytes ${start}-${end}/${info.size}`;
      }
      headers['Content-Length'] = end - start + 1;
      response.writeHead(range ? 206 : 200, headers);
      const file = await open(path);
      file.createReadStream({ start, end }).pipe(response).on('close', () => file.close());
    } catch {
      response.writeHead(404, headers);
      response.end('not found');
    }
  });
  return new Promise((done) => server.listen(port, '127.0.0.1', () => done(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const server = await serve(Number(process.argv[2] ?? 8790));
  console.log(`serving ${root} on http://127.0.0.1:${server.address().port}/`);
}

// ── A fake leader, for the follow test: a WebSocket at /show that answers
// pings in its own clock (this process's, 7 s ahead of anyone's) and
// publishes a transport playing from 1 s, ten times a second. Just enough
// of RFC 6455 for text frames under 64 KB.
import { createHash } from 'node:crypto';

const showClock = () => Number(process.hrtime.bigint() / 1000n) + 7e6;

function frame(text) {
  const body = Buffer.from(text);
  const head = body.length < 126 ? Buffer.from([0x81, body.length]) : Buffer.from([0x81, 126, body.length >> 8, body.length & 255]);
  return Buffer.concat([head, body]);
}

/** The whole text frames at the front of `buffer`, and what's left of it. */
function unframe(buffer) {
  const out = [];
  let at = 0;
  while (at + 2 <= buffer.length) {
    let length = buffer[at + 1] & 127;
    let head = 2;
    if (length === 126) {
      if (at + 4 > buffer.length) break;
      [length, head] = [buffer.readUInt16BE(at + 2), 4];
    }
    if (at + head + 4 + length > buffer.length) break;
    const mask = buffer.subarray(at + head, at + head + 4);
    const body = Buffer.from(buffer.subarray(at + head + 4, at + head + 4 + length));
    for (let i = 0; i < body.length; i++) body[i] ^= mask[i % 4];
    if ((buffer[at] & 15) === 1) out.push(body.toString());
    at += head + 4 + length;
  }
  return [out, buffer.subarray(at)];
}

export function leader(server, { from = 1.0 } = {}) {
  const started = showClock();
  server.on('upgrade', (request, socket) => {
    if (!request.url.startsWith('/show')) return socket.destroy();
    const accept = createHash('sha1').update(request.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    const timer = setInterval(() => {
      const now = showClock();
      socket.write(frame(JSON.stringify({ type: 'position', seconds: from + (now - started) / 1e6, at_micros: now, playing: true, rate: 1 })));
    }, 100);
    let pending = Buffer.alloc(0);
    socket.on('data', (data) => {
      const [texts, rest] = unframe(Buffer.concat([pending, data]));
      pending = rest;
      for (const text of texts) {
        const m = JSON.parse(text);
        if (m.type === 'ping') {
          const t2 = showClock();
          socket.write(frame(JSON.stringify({ type: 'pong', t1: m.t1, t2, t3: showClock() })));
        }
      }
    });
    socket.on('close', () => clearInterval(timer));
    socket.on('error', () => clearInterval(timer));
  });
  return { position: () => from + (showClock() - started) / 1e6 };
}
