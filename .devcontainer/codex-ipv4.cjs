#!/usr/bin/env node
const http = require('node:http');
const net = require('node:net');
const { spawn } = require('node:child_process');

const destinations = new Map(
  ['auth.openai.com', 'chatgpt.com', 'registry.npmjs.org', 'api.openai.com', 'raw.githubusercontent.com', 'api.github.com'].map(
    host => [`${host}:443`, host]
  )
);

const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const blockedLog = path.join(os.homedir(), ".codex", "proxy-blocked.log");
const blockedHosts = new Set();
const proxy = http.createServer();

proxy.on('connect', (request, client, head) => {
  const host = destinations.get(request.url) ?? /^([a-z0-9.-]+\.chatgpt\.com):443$/i.exec(request.url)?.[1];
  if (!host) {
    if (!blockedHosts.has(request.url)) {
      blockedHosts.add(request.url);
      fs.appendFileSync(blockedLog, `${new Date().toISOString()} ${request.url}\n`);
    }
    client.end('HTTP/1.1 403 Forbidden\r\n\r\n');
    return;
  }

  const upstream = net.connect({ host, port: 443, family: 4 });
  client.on('error', () => upstream.destroy());
  client.on('close', () => upstream.destroy());
  upstream.on('close', () => client.destroy());
  upstream.on('error', error => {
    console.error(`IPv4 connection to ${host} failed: ${error.message}`);
  });

  upstream.on('connect', () => {
    client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
    if (head.length) upstream.write(head);
    client.pipe(upstream).pipe(client);
  });
});

proxy.on('error', error => {
  console.error(`Could not start local proxy: ${error.message}`);
  process.exit(1);
});

proxy.listen(0, '127.0.0.1', () => {
  const url = `http://127.0.0.1:${proxy.address().port}`;
  const codex = spawn('codex', process.argv.slice(2), {
    stdio: 'inherit',
    env: {
      ...process.env,
      HTTPS_PROXY: url,
      https_proxy: url,
      NO_PROXY: '',
      no_proxy: '',
    },
  });

  codex.on('error', error => {
    console.error(`Could not start Codex: ${error.message}`);
    process.exit(1);
  });

  codex.on('exit', (code, signal) => {
    if (signal) console.error(`Codex exited on ${signal}`);
    process.exit(code ?? (signal === 'SIGINT' ? 130 : 1));
  });
});
