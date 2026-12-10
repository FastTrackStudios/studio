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
const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.wav': 'audio/wav', '.f32': 'application/octet-stream', '.png': 'image/png' };

export const isolation = {
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Embedder-Policy': 'require-corp',
  'Cross-Origin-Resource-Policy': 'same-origin',
};

export function serve(port = 0) {
  const server = createServer(async (request, response) => {
    const path = normalize(join(root, decodeURIComponent(new URL(request.url, 'http://x').pathname)));
    const headers = { ...isolation, 'Cache-Control': 'no-store', 'Accept-Ranges': 'bytes' };
    try {
      if (!path.startsWith(root)) throw new Error('outside');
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
