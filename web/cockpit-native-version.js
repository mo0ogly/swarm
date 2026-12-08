/** Native read hook for the existing Version and news dialog. Protocol shape
 * validation only; backend model/actor/source authenticity is not established. */
'use strict';
(() => {
  const HEX40 = /^[0-9a-f]{40}$/;
  const isoDate = (value) => typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value);
  const langText = (value) =>
    !!value && typeof value === 'object' &&
    typeof value.fr === 'string' && value.fr.length > 0 &&
    typeof value.en === 'string' && value.en.length > 0;
  const safeUrl = (value) =>
    typeof value === 'string' && (() => { try { const u = new URL(value); return u.protocol === 'https:' && u.hostname === 'github.com' && !u.username && !u.password; } catch { return false; } })();

  const fail = (code) => { const e = new Error(code); e.code = code; return e; };

  /** Require the real native envelope and explicit nullable compiled metadata.
   * Representation checks cannot attest build authenticity or local Git state. */
  function validateBinary(raw) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw fail('version-contract');
    if (raw.schema_version !== 1) throw fail('version-schema-unsupported');
    const b = raw.binary;
    if (!b || typeof b !== 'object' || Array.isArray(b)) throw fail('version-contract');
    if (typeof b.version !== 'string' || b.version.length === 0) throw fail('version-contract');
    if (b.commit !== null && !(typeof b.commit === 'string' && HEX40.test(b.commit))) throw fail('version-contract');
    if (b.modified !== null && typeof b.modified !== 'boolean') throw fail('version-contract');
    if (b.build_date !== null && typeof b.build_date !== 'string') throw fail('version-contract');
    if (typeof b.provenance !== 'string' || b.provenance.length === 0) throw fail('version-contract');
    return { version: b.version, commit: b.commit, modified: b.modified, build_date: b.build_date, provenance: b.provenance };
  }

  /** Validate embedded FR/EN notes and retained releases before the shared
   * renderer consumes them. Missing notes never become an invented empty list. */
  function validateHistory(raw) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw fail('version-history-contract');
    if (raw.schema_version !== 1) throw fail('version-schema-unsupported');
    const local = raw.local_changes;
    if (!local || typeof local !== 'object' || Array.isArray(local) ||
        !langText(local.summary) || !Array.isArray(local.items) ||
        !local.items.every((item) => item && typeof item === 'object' && langText(item))) {
      throw fail('version-history-contract');
    }
    const releases = raw.releases;
    if (!Array.isArray(releases)) throw fail('version-history-contract');
    for (const release of releases) {
      if (!release || typeof release !== 'object' || Array.isArray(release) ||
          typeof release.version !== 'string' || release.version.length === 0 ||
          !isoDate(release.date) || !langText(release.summary) ||
          typeof release.release_url !== 'string' || !safeUrl(release.release_url) ||
          !Array.isArray(release.commits)) {
        throw fail('version-history-contract');
      }
      for (const commit of release.commits) {
        if (!commit || typeof commit !== 'object' || Array.isArray(commit) ||
            !(typeof commit.sha === 'string' && HEX40.test(commit.sha)) ||
            !safeUrl(commit.url)) {
          throw fail('version-history-contract');
        }
      }
    }
    return {
      available: true,
      local_changes: { summary: local.summary, items: local.items },
      releases: releases.map((release) => ({
        version: release.version,
        date: release.date,
        summary: { fr: release.summary.fr, en: release.summary.en },
        release_url: release.release_url,
        commits: release.commits.map((commit) => ({ sha: commit.sha, url: commit.url })),
      })),
    };
  }

  /** Read only the protected compiled identity/notes. IO/codec/HTTP causes are
   * retained with safe family codes, never raw credential/body text. No retry,
   * timeout, CLI probe, source comparison or runtime-health inference occurs. */
  async function read() {
    let response,payload;
    try { response=await fetch('/api/v1/native-version',{method:'GET',credentials:'same-origin',redirect:'error',headers:{Accept:'application/json'},cache:'no-store'}); }
    catch(cause) { throw new Error('version-network',{cause}); }
    try { payload=await response.json(); }
    catch(cause) { const error=new Error('version-response-invalid',{cause});error.httpStatus=response.status;throw error; }
    if(!response.ok){const error=fail('version-http-'+response.status);error.httpStatus=response.status;error.response=payload;throw error;}
    const binary=validateBinary(payload),history=validateHistory(payload.history);
    return {binary,source:{available:false,observed:false},history};
  }

  globalThis.SwarmNativeVersionHooks = Object.freeze({ read });
})();

(() => {
  // Snapshot the native page's declared, versioned scripts after the HTML parser has
  // finished. A fixed build reference is supplied separately during qualification.
  const cockpitScriptPaths = Array.from(document.querySelectorAll('script[src]'), (script) =>
    new URL(script.src));
  const evidenceStrings = {
    fr: {
      title: 'Vérifier les scripts du cockpit',
      help: 'Swarm recharge les scripts dans votre session et mesure les réponses. Le rapport contient leurs empreintes et les données Réseau disponibles.',
      run: 'Mesurer les réponses',
      download: 'Télécharger le rapport JSON',
      close: 'Fermer',
      running: 'Mesure en cours…',
      ready: (measured, total, fresh) => measured + '/' + total +
        ' réponses mesurées · ' + fresh + '/' + total + ' transferts réseau observés.',
      error: 'Mesure interrompue. Vérifiez que la session est toujours ouverte, puis relancez.',
      unsupported: 'Cette page ne permet pas la mesure ou un service worker contrôle les requêtes.',
      changed: 'La version ou le contrôle des requêtes a changé pendant la mesure. Rechargez la page.',
    },
    en: {
      title: 'Verify cockpit scripts',
      help: 'Swarm fetches the scripts again in your session and measures the responses. The report includes their hashes and the available network data.',
      run: 'Measure responses',
      download: 'Download JSON report',
      close: 'Close',
      running: 'Measuring responses…',
      ready: (measured, total, fresh) => measured + '/' + total +
        ' responses measured · ' + fresh + '/' + total + ' network transfers observed.',
      error: 'Measurement stopped. Check that your session is still open, then try again.',
      unsupported: 'Measurement is unavailable on this page or a service worker controls the requests.',
      changed: 'The version or request control changed during measurement. Reload the page.',
    },
  };

  /**
   * Read one declared script through the protected session. Return only its status,
   * MIME, byte count and SHA-256 of the decoded body. HTTP and IO failures remain
   * explicit observations and never contribute a digest.
   */
  async function measureCockpitScript(url) {
    let response;
    try {
      response = await fetch(url, {credentials: 'same-origin', cache: 'no-store', redirect: 'error'});
    } catch {
      return {url, result: 'request_failed'};
    }
    const type = response.headers.get('Content-Type') || '';
    const metadata = {url, finalUrl: response.url, status: response.status, type};
    if (response.status !== 200 || response.redirected || response.url !== url ||
        !/^(application|text)\/(java|ecma)script(?:\s*;|$)/i.test(type) ||
        response.headers.has('Content-Range')) {
      return {...metadata, result: 'unexpected_response'};
    }
    try {
      const bytes = await response.arrayBuffer();
      const digest = await crypto.subtle.digest('SHA-256', bytes);
      const sha256 = Array.from(new Uint8Array(digest), (byte) =>
        byte.toString(16).padStart(2, '0')).join('');
      return {...metadata, bytes: bytes.byteLength, sha256, result: 'measured'};
    } catch {
      return {...metadata, result: 'body_or_digest_failed'};
    }
  }

  /**
   * Bind fresh observations to the declared script set and compiled version metadata.
   * Resource Timing provides network observations for these fetches. Missing or
   * ambiguous entries remain visible. This report requires independent comparison
   * to a build archive and cannot establish process identity.
   */
  async function collectCockpitScriptEvidence() {
    const urls = [...new Set(cockpitScriptPaths.map((url) => url.href))];
    if (!urls.length || !crypto.subtle || !globalThis.PerformanceObserver ||
        navigator.serviceWorker?.controller ||
        cockpitScriptPaths.some((url) => url.origin !== location.origin ||
          !url.pathname.endsWith('.js') || url.search || url.hash || url.username || url.password)) {
      throw new Error('unsupported');
    }

    const {binary: before} = await globalThis.SwarmNativeVersionHooks.read();
    const timings = [];
    const observer = new PerformanceObserver((list) => timings.push(...list.getEntries()));
    let controllerChanged = false;
    const noteControllerChange = () => { controllerChanged = true; };
    navigator.serviceWorker?.addEventListener('controllerchange', noteControllerChange);
    try {
      if (navigator.serviceWorker?.controller) throw new Error('changed');
      observer.observe({entryTypes: ['resource']});
      const startedAt = performance.now();
      const startedAtUtc = new Date().toISOString();
      const results = [];
      for (const url of urls) results.push(await measureCockpitScript(url));
      const {binary: after} = await globalThis.SwarmNativeVersionHooks.read();
      if (controllerChanged || navigator.serviceWorker?.controller ||
          JSON.stringify(before) !== JSON.stringify(after)) {
        throw new Error('changed');
      }
      timings.push(...observer.takeRecords());
      const network = timings.filter((entry) => entry.startTime >= startedAt &&
        entry.initiatorType === 'fetch' && urls.includes(entry.name)).map((entry) => ({
        url: entry.name,
        status: entry.responseStatus ?? null,
        transferSize: entry.transferSize,
        encodedBodySize: entry.encodedBodySize,
        decodedBodySize: entry.decodedBodySize,
        workerStart: entry.workerStart,
        redirectStart: entry.redirectStart,
        deliveryType: entry.deliveryType ?? null,
      }));
      for (const row of results) {
        const matching = network.filter((entry) => entry.url === row.url);
        const [entry] = matching;
        row.networkTransferObserved = row.result === 'measured' && matching.length === 1 &&
          entry.status === 200 && entry.transferSize > 0 && entry.workerStart === 0 &&
          entry.redirectStart === 0 && entry.deliveryType === '' && entry.decodedBodySize === row.bytes;
      }
      return {
        schemaVersion: 1, origin: location.origin, startedAt: startedAtUtc,
        finishedAt: new Date().toISOString(), binaryBefore: before, binaryAfter: after,
        results, network,
      };
    } finally {
      observer.disconnect();
      navigator.serviceWorker?.removeEventListener('controllerchange', noteControllerChange);
    }
  }

  /**
   * Add a native keyboard-operable report dialog to the cockpit tools menu.
   * A completed measurement exposes one local download. Closing during a read
   * hides the dialog and lets the read finish. Reopening shows the same attempt.
   */
  function installCockpitScriptEvidence() {
    const tools = document.querySelector('.rail-settings-body');
    if (!tools) return;

    const dialog = document.createElement('dialog');
    const header = document.createElement('header');
    header.className = 'modal-header';
    const heading = document.createElement('h2');
    heading.id = 'cockpit-script-evidence-title';
    header.append(heading);
    dialog.setAttribute('aria-labelledby', heading.id);
    const body = document.createElement('div');
    body.className = 'modal-body';
    const help = document.createElement('p');
    help.id = 'cockpit-script-evidence-help';
    dialog.setAttribute('aria-describedby', help.id);
    const status = document.createElement('p');
    status.setAttribute('role', 'status');
    const run = document.createElement('button');
    run.type = 'button';
    run.className = 'primary';
    const download = document.createElement('a');
    download.download = 'swarm-scripts.json';
    download.hidden = true;
    const close = document.createElement('button');
    close.type = 'button';
    body.append(help, status, run, document.createTextNode(' '), download,
      document.createTextNode(' '), close);
    dialog.append(header, body);
    document.body.append(dialog);

    const trigger = document.createElement('button');
    trigger.type = 'button';
    trigger.setAttribute('aria-haspopup', 'dialog');
    tools.append(trigger);

    const getStrings = () => document.documentElement.lang === 'en' ? evidenceStrings.en : evidenceStrings.fr;
    let report;
    let state = '';
    let objectUrl;
    const render = () => {
      const strings = getStrings();
      trigger.textContent = heading.textContent = strings.title;
      help.textContent = strings.help;
      run.textContent = strings.run;
      download.textContent = strings.download;
      close.textContent = strings.close;
      run.disabled = state === 'running';
      status.textContent = state === 'ready'
        ? strings.ready(report.results.filter((row) => row.result === 'measured').length,
          report.results.length, report.results.filter((row) => row.networkTransferObserved).length)
        : strings[state] || '';
    };
    new MutationObserver(render).observe(document.documentElement, {attributes: true, attributeFilter: ['lang']});
    render();

    trigger.addEventListener('click', () => {
      render();
      dialog.showModal();
      globalThis.SwarmShell?.focusWindowStart(dialog);
    });
    close.addEventListener('click', () => dialog.close());
    dialog.addEventListener('close', () => trigger.focus());
    run.addEventListener('click', async () => {
      if (objectUrl) URL.revokeObjectURL(objectUrl);
      download.removeAttribute('href');
      download.hidden = true;
      state = 'running';
      render();
      try {
        report = await collectCockpitScriptEvidence();
        objectUrl = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], {type: 'application/json'}));
        download.href = objectUrl;
        download.hidden = false;
        state = 'ready';
      } catch (error) {
        state = ['unsupported', 'changed'].includes(error?.message) ? error.message : 'error';
      } finally {
        render();
      }
    });
  }

  installCockpitScriptEvidence();
})();
