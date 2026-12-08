// Run from the repository root with Node, OpenSSL and Cargo on PATH.
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const dir = mkdtempSync(join(tmpdir(), 'snepit-tls-'));
const servers = [];
async function listen(server, scheme) {
  servers.push(server);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return `${scheme}://127.0.0.1:${server.address().port}`;
}

try {
  const cert = join(dir, 'cert.pem');
  const key = join(dir, 'key.pem');
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-noenc', '-days', '1',
    '-subj', '/CN=snepit-loopback-test', '-addext', 'subjectAltName=IP:127.0.0.1',
    '-keyout', key, '-out', cert], { stdio: ['ignore', 'ignore', 'pipe'] });
  let tlsRequests = 0, redirects = 0, followed = 0;
  const tlsUrl = await listen(https.createServer({ cert: readFileSync(cert), key: readFileSync(key) }, (_, res) => {
    tlsRequests++;
    res.end('null');
  }), 'https');
  const redirectUrl = await listen(http.createServer((req, res) => {
    if (req.url === '/head') {
      redirects++;
      res.writeHead(302, { Location: '/redirected' }).end();
    } else {
      followed++;
      res.end('null');
    }
  }), 'http');
  const child = spawn('cargo', ['test', '--locked', '--no-default-features', '--features', 'sync-client',
    '--lib', 'store::sync::tests::native_tls_and_redirect_policy', '--', '--exact', '--ignored'], {
    stdio: 'inherit', env: { ...process.env, NO_PROXY: '127.0.0.1', SNEPIT_TEST_CERT: cert,
      SNEPIT_TEST_HTTPS_URL: tlsUrl, SNEPIT_TEST_REDIRECT_URL: redirectUrl },
  });
  assert.equal((await once(child, 'exit'))[0], 0, 'transport test failed');
  assert.equal(tlsRequests, 1, 'only the explicitly trusting control should reach HTTP');
  assert.equal(redirects, 1);
  assert.equal(followed, 0, 'mirror followed a redirect');
} finally {
  for (const server of servers) server.close();
  rmSync(dir, { recursive: true, force: true });
}
