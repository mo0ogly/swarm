'use strict';

const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const {gzipSync} = require('node:zlib');
const puppeteer = require('puppeteer');

const fixtureBody = Buffer.from('\ufeff/* binary HTTP body */\r\n');
const trigger = '.rail-settings-body button';
const status = 'dialog [role=status]';
const run = 'dialog button:first-of-type';
const download = 'dialog a[download]:not([hidden])';
const identity = {
  version: 'fixture', commit: null, modified: null, build_date: null, provenance: 'fixture',
};
const history = {
  schema_version: 1, local_changes: {summary: {fr: 'Fixture', en: 'Fixture'}, items: []},
  releases: [],
};

/** Serve the real cockpit collector alongside a controlled, compressed asset.
 * Switch only the fresh reads, after a valid baseline, to exercise refusal and recovery.
 */
async function main() {
  const verifier = await fs.readFile(path.join(__dirname, '../web/cockpit-native-version.js'));
  const styleNames = ['wattson_themes.css', 'cockpit.css', 'cockpit-ux.css', 'swarm-design.css'];
  const styles = new Map(await Promise.all(styleNames.map(async (name) =>
    ['/' + name, await fs.readFile(path.join(__dirname, '../web', name))])));
  const styleLinks = styleNames.map((name) => '<link rel="stylesheet" href="/' + name + '">').join('');
  let fixtureMode = 'valid';
  let versionReads = 0;
  const server = http.createServer((request, response) => {
    const headers = {'Cache-Control': 'no-store'};
    if (styles.has(request.url)) {
      response.writeHead(200, {...headers, 'Content-Type': 'text/css; charset=utf-8'});
      response.end(styles.get(request.url));
      return;
    }
    switch (request.url) {
      case '/':
        response.writeHead(200, {...headers, 'Content-Type': 'text/html; charset=utf-8', 'Set-Cookie': 'fixture=ok; HttpOnly; SameSite=Strict'});
        response.end('<!doctype html><html lang="fr" data-theme="sombre"><head>' + styleLinks +
          '<script src="/collector.js" defer></script><script src="/fixture.js" defer></script></head><body class="cockpit-page"><div class="rail-settings-body"></div></body></html>');
        break;
      case '/api/v1/native-version': {
        const version = fixtureMode === 'version-change' ? String(++versionReads) : identity.version;
        response.writeHead(200, {...headers, 'Content-Type': 'application/json'});
        response.end(JSON.stringify({schema_version: 1, binary: {...identity, version}, history}));
        break;
      }
      case '/collector.js':
        response.writeHead(200, {...headers, 'Content-Type': 'application/javascript; charset=utf-8'});
        response.end(verifier);
        break;
      case '/fixture.js':
        if (fixtureMode === 'redirect') {
          response.writeHead(302, {...headers, Location: '/'});
          response.end();
          break;
        }
        if (fixtureMode === 'refused' || request.headers.cookie !== 'fixture=ok') {
          response.writeHead(401, {...headers, 'Content-Type': 'text/html'});
          response.end('Sign in');
          break;
        }
        response.writeHead(200, {...headers, 'Content-Type': 'application/javascript', 'Content-Encoding': 'gzip'});
        response.end(gzipSync(fixtureBody));
        break;
      default:
        response.writeHead(404, headers);
        response.end();
    }
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const output = await fs.mkdtemp(path.join(os.tmpdir(), 'swarm-cockpit-js-'));
  let browser;
  try {
    browser = await puppeteer.launch({
      executablePath: process.env.SWARM_CHROME || '/usr/bin/google-chrome',
      headless: true, timeout: 0, protocolTimeout: 0,
    });
    const page = await browser.newPage();
    page.setDefaultTimeout(0);
    await page.setViewport({width: 390, height: 650});
    await page.goto('http://127.0.0.1:' + server.address().port);
    await page.click(trigger);
    assert.match(await page.$eval('dialog h2', (title) => title.textContent), /Vérifier les scripts/);
    assert(await page.$eval('dialog', (dialog) => dialog.getBoundingClientRect().width <= innerWidth));
    await page.click(run);
    await page.waitForSelector(download);
    const session = await browser.target().createCDPSession();
    await session.send('Browser.setDownloadBehavior', {behavior: 'allow', downloadPath: output, eventsEnabled: true});
    const finished = new Promise((resolve, reject) => {
      session.on('Browser.downloadProgress', ({state}) => {
        if (state === 'completed') resolve();
        if (state === 'canceled') reject(new Error('Browser canceled the file download'));
      });
    });
    await page.click(download);
    await finished;
    const original = await fs.readFile(path.join(output, 'swarm-scripts.json'), 'utf8');
    const report = JSON.parse(original);
    assert.deepEqual(report.binaryBefore, report.binaryAfter);
    assert.equal(report.results.length, 2);
    assert.equal(report.network.length, 2);
    assert(report.results.every((row) => row.networkTransferObserved));
    assert(!original.includes('fixture=ok'));
    const fixture = report.results.find((row) => row.url.endsWith('/fixture.js'));
    assert.equal(fixture.bytes, fixtureBody.length);
    assert.equal(fixture.sha256, createHash('sha256').update(fixtureBody).digest('hex'));
    console.log('PASS authenticated compressed body, exact hash, two fresh transfers, JSON download');

    fixtureMode = 'refused';
    await page.click(run);
    await page.waitForFunction((selector) => document.querySelector(selector).textContent.startsWith('1/2'), {}, status);
    const denied = await page.$eval(download, async (link) => (await fetch(link.href)).json());
    const refused = denied.results.find((row) => row.url.endsWith('/fixture.js'));
    assert.equal(refused.result, 'unexpected_response');
    assert.equal(refused.status, 401);
    assert(!refused.sha256);
    console.log('PASS unauthorized response remains visible without a digest');

    fixtureMode = 'redirect';
    await page.click(run);
    await page.waitForFunction((selector) => !document.querySelector(selector).disabled, {}, run);
    const redirected = await page.$eval(download, async (link) => (await fetch(link.href)).json());
    assert.equal(redirected.results.find((row) => row.url.endsWith('/fixture.js')).result, 'request_failed');
    console.log('PASS redirect refusal without hashing the target');

    fixtureMode = 'version-change';
    await page.click(run);
    await page.waitForFunction((selector) => document.querySelector(selector).textContent.includes('a changé'), {}, status);
    assert.equal(await page.$(download), null);
    fixtureMode = 'valid';
    await page.evaluate(() => {
      document.documentElement.lang = 'en';
      document.documentElement.dataset.theme = 'etat';
    });
    await page.click(run);
    await page.waitForFunction((selector) => document.querySelector(selector).textContent.includes('2/2 network transfers'), {}, status);
    await page.keyboard.press('Escape');
    await page.waitForFunction((selector) => document.activeElement === document.querySelector(selector), {}, trigger);
    assert.equal(await page.$eval('dialog', (dialog) => dialog.open), false);
    console.log('PASS changed version invalidates previous export, retry succeeds, EN, Escape and focus');
  } finally {
    try {
      await browser?.close();
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
