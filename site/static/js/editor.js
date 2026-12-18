// Editor page bootstrap.
// Loads CodeMirror 6 from esm.sh (via the import map declared in base.html so
// every @codemirror/* package is a single shared module instance), wires the
// puml StreamLanguage, and renders previews with the WASM renderer built from
// the puml-wasm crate.

import { EditorView, basicSetup } from 'codemirror';
import { EditorState, Compartment } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { syntaxHighlighting, HighlightStyle } from '@codemirror/language';
import { tags as t } from '@lezer/highlight';

import { pumlLanguage } from './puml-lang.js';
import { loadManifest, siteBaseUrl, assetUrl } from './manifest.js';
import { WasmRenderer, diagnosticLabel } from './wasm-renderer.js';
import { PreviewViewportController } from './preview-viewport.js';

// ---------------------------------------------------------------------------
// !include pre-processor
// ---------------------------------------------------------------------------
// Base URL for resolving relative include paths (e.g. `!include path/to/file.puml`).
const INCLUDE_BASE_URL = (() => {
  try {
    // Prefer an explicit override stored by the page (not currently set, but
    // allows future configuration without changing this module).
    return window.__PUML_INCLUDE_BASE__ ||
      new URL('examples/', window.location.origin + (window.__PUML_BASE__ || '/')).toString();
  } catch {
    return 'https://alliecatowo.github.io/puml/examples/';
  }
})();

// Base URL for resolving angle-bracket stdlib includes (e.g. `!include <C4/C4_Context>`).
// The stdlib/ directory is published alongside examples/ by scripts/build-site.mjs.
//
// We can't rely on `window.__PUML_BASE__` here because Zola does not inject it
// into editor.js (it's only injected for templated pages). Derive the base from
// `document.location.pathname` instead: site pages live under `/puml/...` on
// github.io, so the resolved stdlib URL becomes
// `https://alliecatowo.github.io/puml/stdlib/`. Local Zola dev (no /puml/
// prefix) falls back to the origin root, which is correct for `zola serve`.
const STDLIB_BASE_URL = (() => {
  try {
    if (window.__PUML_STDLIB_BASE__) {
      return window.__PUML_STDLIB_BASE__;
    }
    const explicitBase = window.__PUML_BASE__;
    let base = explicitBase || '/';
    if (!explicitBase) {
      // Auto-detect the deploy base by looking at the first path segment when
      // we're on a *.github.io host (which serves projects under /<repo>/).
      const host = window.location.hostname;
      const segments = window.location.pathname.split('/').filter(Boolean);
      if (host.endsWith('.github.io') && segments.length > 0) {
        base = `/${segments[0]}/`;
      }
    }
    return new URL('stdlib/', window.location.origin + base).toString();
  } catch {
    return 'https://alliecatowo.github.io/puml/stdlib/';
  }
})();

// Matches !include / !includeurl / !includesub / !include_many lines.
// Group 1: directive keyword (include, includeurl, includesub, include_many)
// Group 2: the path/url token (including surrounding < > or " " if present)
const INCLUDE_LINE_RE = /^(\s*)!(include(?:url|sub|_many)?)\s+([^\s!][^\s]*)(\s*)$/i;

/**
 * Recursively resolve !include / !includeurl directives by fetching the
 * referenced content and inlining it.  Returns the expanded source string.
 *
 * Angle-bracket stdlib notation (`!include <C4/C4_Context>`) is resolved
 * against STDLIB_BASE_URL with a `.puml` extension appended when the path has
 * no extension. Relative bare-path and double-quoted paths resolve against
 * INCLUDE_BASE_URL. Absolute https:// URLs are used as-is.
 *
 * @param {string} source  PlantUML source that may contain !include lines.
 * @param {number} maxDepth  Maximum recursion depth (default 8).
 * @returns {Promise<{text: string, count: number, errors: string[]}>}
 */
async function resolveIncludes(source, maxDepth = 8) {
  let count = 0;
  const errors = [];

  async function expand(src, depth) {
    if (depth <= 0) return src;
    const lines = src.split('\n');
    const out = [];
    for (const line of lines) {
      const m = line.match(INCLUDE_LINE_RE);
      if (!m) { out.push(line); continue; }
      // m[3] = raw target token, may be <C4/C4_Context>, "path", or bare path
      const rawToken = m[3];

      // Detect angle-bracket stdlib notation: <Library/Module>
      const isAngleBracket = /^<[^>]+>$/.test(rawToken);
      // Strip angle-bracket or double-quote delimiters to get the inner path.
      const innerPath = rawToken.replace(/^[<"](.+)[>"]$/, '$1');
      const target = innerPath;

      let url = target;
      if (!/^https?:\/\//i.test(url) && !url.startsWith('data:')) {
        if (isAngleBracket) {
          // Angle-bracket form → resolve against stdlib base, add .puml if no ext.
          const withExt = /\.\w+$/.test(target) ? target : `${target}.puml`;
          try {
            url = new URL(withExt, STDLIB_BASE_URL).toString();
          } catch {
            url = STDLIB_BASE_URL + withExt;
          }
        } else {
          // Relative or double-quoted path → resolve against examples/include base.
          try {
            url = new URL(target, INCLUDE_BASE_URL).toString();
          } catch {
            url = INCLUDE_BASE_URL + target;
          }
        }
      }

      try {
        const resp = await fetch(url, { mode: 'cors' });
        if (!resp.ok) {
          const msg = `include failed: ${url} (HTTP ${resp.status})`;
          errors.push(msg);
          out.push(`' ${msg}`);
          continue;
        }
        const text = await resp.text();
        // Strip @startuml / @enduml wrappers so the content merges cleanly.
        const stripped = text
          .replace(/^\s*@start\w+[^\n]*\n?/im, '')
          .replace(/\n?\s*@end\w+\s*$/im, '');
        count++;
        const inner = await expand(stripped, depth - 1);
        out.push(`' --- begin include ${target} ---`);
        out.push(inner);
        out.push(`' --- end include ${target} ---`);
      } catch (e) {
        let msg = `include failed: ${url} (${e.message})`;
        // Provide a friendlier hint for CORS failures (TypeError with no message
        // or "Failed to fetch" are both typical for CORS-blocked requests).
        if (!e.message || /failed to fetch|networkerror|cors/i.test(e.message)) {
          msg = `include failed: CORS blocked — ${url} — try a proxy or paste content inline`;
        }
        errors.push(msg);
        out.push(`' ${msg}`);
      }
    }
    return out.join('\n');
  }

  const text = await expand(source, maxDepth);
  return { text, count, errors };
}

// Use a minimal sequence diagram as the default; the previous multi-actor
// sign-in flow triggered E_FAMILY_MIXED because it mixed deployment syntax
// into a component diagram context during WASM parsing.
const DEFAULT_SOURCE = `@startuml
title Welcome to puml
Alice -> Bob: Hello
Bob --> Alice: World
@enduml
`;

const STORAGE_KEY = 'puml-editor.source';
const FRONTEND_STORAGE_KEY = 'puml-editor.frontend';

// Browsers may deny storage even on read. Editing still works in memory.
function readSetting(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}

// Map CodeMirror highlight tags (from the StreamLanguage token names) to our
// custom CSS classes. Each class is defined in sass/style.scss.
const highlightStyle = HighlightStyle.define([
  { tag: t.comment,      class: 'tok-comment' },
  { tag: t.meta,         class: 'tok-directive' },
  { tag: t.keyword,      class: 'tok-keyword' },
  { tag: t.atom,         class: 'tok-lifecycle' },
  { tag: t.typeName,     class: 'tok-stereo' },
  { tag: t.operator,     class: 'tok-arrow' },
  { tag: t.string,       class: 'tok-string' },
  { tag: t.number,       class: 'tok-number' },
  { tag: t.literal,      class: 'tok-color' },
  { tag: t.bracket,      class: 'tok-bracket' },
  { tag: t.variableName, color: 'inherit' },
]);

let view;
let engine;
let manifest;
let base;
let previewViewport;
const langCompartment = new Compartment();

// Track the source of the currently-selected example so that Reset can restore
// it rather than always falling back to DEFAULT_SOURCE.
let currentExampleSource = null;
let currentExampleId = '';
let exampleRevision = 0;
let examplePending = false;
let previewDownloadReady = false;

function updateDownloadAvailability() {
  document.getElementById('download-btn').disabled = examplePending || !previewDownloadReady;
}

function cancelPendingExample() {
  if (!examplePending) return;
  exampleRevision++;
  examplePending = false;
  document.getElementById('example-picker').value = currentExampleId;
  updateDownloadAvailability();
  setStatus('editor', 'Ready. Ctrl/⌘+Enter to render.', 'ok');
}

async function init() {
  base = siteBaseUrl();
  engine = new WasmRenderer(base);
  const previewPane = document.getElementById('preview-pane');
  const previewHost = document.getElementById('preview-host');
  if (previewPane && previewHost) {
    previewViewport = new PreviewViewportController({
      pane: previewPane,
      viewport: document.getElementById('preview-viewport'),
      host: previewHost,
      zoomInBtn: document.getElementById('zoom-in-btn'),
      zoomOutBtn: document.getElementById('zoom-out-btn'),
      fitBtn: document.getElementById('zoom-fit-btn'),
      actualBtn: document.getElementById('zoom-actual-btn'),
      resetBtn: document.getElementById('preview-reset-btn'),
      expandBtn: document.getElementById('preview-expand-btn'),
      readout: document.getElementById('zoom-readout'),
    });
  }
  setStatus('preview', 'Renderer: loading WASM…', 'warn');

  // Load the example picker manifest in parallel with the WASM init.
  try {
    manifest = await loadManifest(base);
  } catch (e) {
    // Examples are nice-to-have; the renderer doesn't depend on them.
    setStatus('editor', `Could not load example list: ${e.message}`, 'warn', true);
    manifest = { examples: [], families: [] };
  }

  // Populate example picker grouped by family.
  const picker = document.getElementById('example-picker');
  if (picker && manifest.examples.length) {
    const familyMap = new Map();
    for (const ex of manifest.examples) {
      if (!familyMap.has(ex.family)) familyMap.set(ex.family, []);
      familyMap.get(ex.family).push(ex);
    }
    for (const [, items] of [...familyMap.entries()].sort()) {
      const og = document.createElement('optgroup');
      og.label = items[0].familyLabel;
      for (const it of items) {
        const opt = document.createElement('option');
        opt.value = `${it.family}/${it.name}`;
        opt.textContent = it.title;
        og.appendChild(opt);
      }
      picker.appendChild(og);
    }
    picker.addEventListener('change', async (e) => {
      const id = e.target.value;
      if (!id) {
        cancelPendingExample();
        picker.value = currentExampleId;
        return;
      }
      // Do NOT reset e.target.value to '' after selection; the native <select>
      // already shows the chosen option's text, which is the desired UX.
      // Resetting it caused the label to snap back to "Load example…"
      // immediately after the user picked an item (bug 3).
      await openExampleById(id);
    });
  }

  document.getElementById('reset-btn').addEventListener('click', () => {
    // Restore to the currently-selected example when one is active; otherwise
    // fall back to the built-in default (bug 2).
    setSource(currentExampleSource ?? DEFAULT_SOURCE);
    render();
  });

  document.getElementById('copy-btn').addEventListener('click', async () => {
    const text = view.state.doc.toString();
    try {
      await navigator.clipboard.writeText(text);
      if (!examplePending) setStatus('editor', `Copied ${text.length} chars to clipboard.`, 'ok', true);
    } catch {
      if (!examplePending) setStatus('editor', 'Clipboard unavailable.', 'warn', true);
    }
  });

  document.getElementById('render-btn').addEventListener('click', render);
  document.getElementById('page-picker').addEventListener('change', () => {
    const picker = document.getElementById('page-picker');
    const nextIndex = Math.max(0, picker.selectedIndex);
    const changed = nextIndex !== currentPageIndex;
    currentPageIndex = nextIndex;
    showCurrentPage({ reframe: changed });
  });
  document.getElementById('download-btn').addEventListener('click', downloadSvg);
  const sourceJump = document.getElementById('source-jump-link');
  if (sourceJump) {
    sourceJump.addEventListener('click', (e) => {
      e.preventDefault();
      if (previewViewport?.isExpanded()) {
        previewViewport.setExpanded(false, { restoreFocus: false });
      }
      const sourcePane = document.getElementById('source-pane');
      const reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      sourcePane?.scrollIntoView({ behavior: reducedMotion ? 'auto' : 'smooth', block: 'start' });
      if (view?.contentDOM) {
        view.contentDOM.focus({ preventScroll: true });
      } else if (view) {
        view.focus();
      } else {
        sourcePane?.focus({ preventScroll: true });
      }
    });
  }
  const frontendPicker = document.getElementById('frontend-picker');
  if (frontendPicker) {
    const savedFrontend = readSetting(FRONTEND_STORAGE_KEY);
    const queryFrontend = new URLSearchParams(window.location.search).get('frontend')
      || new URLSearchParams(window.location.search).get('dialect');
    frontendPicker.value = queryFrontend || savedFrontend || 'auto';
    frontendPicker.addEventListener('change', () => {
      try { localStorage.setItem(FRONTEND_STORAGE_KEY, frontendPicker.value); } catch {}
      render();
    });
  }

  // Build the editor.
  const initial = readSetting(STORAGE_KEY) || DEFAULT_SOURCE;
  view = new EditorView({
    parent: document.getElementById('editor-host'),
    state: EditorState.create({
      doc: initial,
      extensions: [
        basicSetup,
        history(),
        keymap.of([...defaultKeymap, ...historyKeymap, {
          key: 'Mod-Enter', run: () => { render(); return true; },
        }, {
          key: 'Mod-s', preventDefault: true, run: () => { downloadSvg(); return true; },
        }]),
        langCompartment.of(pumlLanguage),
        syntaxHighlighting(highlightStyle),
        EditorView.theme({}, { dark: true }),
        EditorView.contentAttributes.of({ 'aria-label': 'Diagram source' }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            // An edit or reset must win over a still-loading example.
            const text = u.state.doc.toString();
            try { localStorage.setItem(STORAGE_KEY, text); } catch {}
            scheduleAutoRender();
            cancelPendingExample();
          }
        }),
      ],
    }),
  });

  setStatus('editor', 'Ready. Ctrl/⌘+Enter to render.', 'ok');

  // Open via ?open=family/name; otherwise render the current source.
  const params = new URLSearchParams(window.location.search);
  const open = params.get('open');
  if (open) {
    picker.value = open;
    await openExampleById(open);
  }
  if (currentExampleSource === null) render();
}

// Invalidate on edit, before the debounce expires. A previous include can
// finish at any time, including after a manual render or a dialect change.
let renderTimer;
let previewRevision = 0;

function invalidatePreview() {
  clearTimeout(renderTimer);
  previewDownloadReady = false;
  updateDownloadAvailability();
  document.getElementById('page-picker').disabled = true;
  document.getElementById('preview-host').setAttribute('aria-busy', 'true');
  return ++previewRevision;
}

function scheduleAutoRender() {
  invalidatePreview();
  setStatus('preview', 'Updating preview…', 'warn');
  renderTimer = setTimeout(render, 400);
}

function setSource(text) {
  view.dispatch({
    changes: { from: 0, to: view.state.doc.length, insert: text },
  });
}

async function openExampleById(id) {
  if (!manifest || !manifest.examples) return;
  const revision = ++exampleRevision;
  const picker = document.getElementById('example-picker');
  const [family, name] = id.split('/');
  const ex = manifest.examples.find((e) => e.family === family && e.name === name);
  if (!ex) {
    examplePending = false;
    updateDownloadAvailability();
    picker.value = currentExampleId;
    setStatus('editor', `Unknown example: ${id}`, 'bad', true);
    return;
  }
  examplePending = true;
  updateDownloadAvailability();
  setStatus('editor', `Loading ${ex.familyLabel} / ${ex.title}…`, 'warn');
  try {
    const res = await fetch(assetUrl(base, ex.pumlPath));
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const text = await res.text();
    if (revision !== exampleRevision) return;
    examplePending = false;
    currentExampleId = id;
    currentPageIndex = 0;
    document.getElementById('page-picker').selectedIndex = 0;
    previewViewport?.requestReframe();
    // Record source so Reset can restore the example (bug 2).
    currentExampleSource = text;
    setSource(text);
    setStatus('editor', `Loaded ${ex.familyLabel} / ${ex.title}.`, 'ok');
    render();
  } catch (e) {
    if (revision !== exampleRevision) return;
    examplePending = false;
    updateDownloadAvailability();
    picker.value = currentExampleId;
    setStatus('editor', `Failed to load ${id}: ${e.message}`, 'bad', true);
  }
}

async function render() {
  if (!view || !engine) return;
  const revision = invalidatePreview();
  const rawSource = view.state.doc.toString();
  const frontend = document.getElementById('frontend-picker')?.value || 'auto';
  const previewHost = document.getElementById('preview-host');

  // --- JS-side !include pre-processor ---
  // Detect whether there are any include directives before paying the async cost.
  const hasIncludes = /^!include/im.test(rawSource);
  let source = rawSource;
  let includeCount = 0;
  let includeErrors = [];
  if (hasIncludes) {
    const includeCount_ = (rawSource.match(/^!include/gim) || []).length;
    setStatus('preview', `Resolving ${includeCount_} include(s)…`, 'warn');
    try {
      const resolved = await resolveIncludes(rawSource);
      source = resolved.text;
      includeCount = resolved.count;
      includeErrors = resolved.errors;
    } catch (e) {
      // Should not normally throw, but guard defensively.
      includeErrors.push(`resolveIncludes error: ${e.message}`);
    }
  }

  let result;
  try {
    if (revision !== previewRevision) return;
    result = await engine.render(source, { frontend });
  } catch (e) {
    result = { ok: false, diagnostics: [{ severity: 'error', message: e.message || String(e) }] };
  }

  if (revision !== previewRevision) return;
  previewHost.setAttribute('aria-busy', 'false');

  // Build diagnostics for any include resolution errors (shown alongside WASM diags).
  const includeDiags = includeErrors.map((msg) => ({ severity: 'warn', message: msg }));

  if (result.ok) {
    setPreviewPages(result.svgs);
    const pages = result.svgs.length;
    let statusMsg = pages > 1 ? `Rendered ${pages} pages.` : 'Rendered.';
    if (includeCount > 0) {
      statusMsg += ` ${includeCount} include(s) resolved.`;
    }
    if (includeErrors.length) {
      setStatus('preview', 'Incomplete preview. Check include diagnostics.', 'warn');
    } else {
      previewDownloadReady = Boolean(previewPages.length && previewHost.querySelector('#preview-stage > svg'));
      updateDownloadAvailability();
      setStatus('preview', statusMsg, 'ok');
    }
    showDiagnosticsPanel(includeDiags);
    // Show the include-count pill when at least one include resolved.
    showIncludePill(includeCount, includeErrors);
  } else {
    setPreviewPages([]);
    const diag = result.diagnostics?.[0];
    // If the WASM still sees an E_INCLUDE_NOT_SUPPORTED_WASM it means the JS
    // pre-processor couldn't resolve the include (e.g. non-URL relative path
    // with no matching base).  Show a clear, actionable message instead of the
    // old "paste inline" banner — the user now knows fetch is happening.
    if (diag?.message?.includes('E_INCLUDE_NOT_SUPPORTED_WASM')) {
      const allDiags = [
        ...includeDiags,
        { severity: 'warn', message: 'Some !include paths could not be resolved by the browser pre-processor. Try an absolute URL (https://…) or paste the content inline.' },
      ];
      const partialSvgs = result.svgs?.length ? result.svgs : [];
      if (partialSvgs.length) {
        if (previewViewport) {
          previewViewport.mountSvg(partialSvgs[0], { reframe: false });
        } else {
          previewHost.innerHTML = partialSvgs.join('\n');
        }
      } else {
        showPreviewPlaceholder(`
          <div class="preview-placeholder">
            <span class="pill">partial render</span>
            <p>Some includes could not be fetched. See the diagnostics panel for details.</p>
          </div>`);
      }
      setStatus('preview', 'Some includes unresolved — see diagnostics.', 'warn');
      showDiagnosticsPanel(allDiags);
      showIncludePill(includeCount, includeErrors);
    } else {
      showPreviewPlaceholder(`
        <div class="preview-placeholder">
          <span class="pill">render error</span>
          <p>${escapeHtml(diagnosticLabel(diag))}</p>
        </div>`);
      setStatus('preview', diag?.line ? `Render error at line ${diag.line}.` : 'Render error.', 'bad');
      showDiagnosticsPanel([...includeDiags, ...(result.diagnostics || [])]);
      showIncludePill(includeCount, includeErrors);
    }
  }
}

// Keep a single SVG in the DOM. Pages can reuse IDs for markers and filters.
let previewPages = [];
let currentPageIndex = 0;

function showPreviewPlaceholder(html) {
  if (previewViewport) {
    previewViewport.showPlaceholder(html);
  } else {
    const host = document.getElementById('preview-host');
    if (host) host.innerHTML = html;
  }
}

function setPreviewPages(pages) {
  const picker = document.getElementById('page-picker');
  previewPages = pages;
  picker.hidden = pages.length < 2;
  picker.disabled = picker.hidden;
  picker.replaceChildren(...pages.map((_, index) =>
    new Option(`Page ${index + 1} of ${pages.length}`, String(index + 1))));
  if (pages.length) {
    const nextIndex = Math.max(0, Math.min(currentPageIndex, pages.length - 1));
    const pageChanged = nextIndex !== currentPageIndex;
    currentPageIndex = nextIndex;
    picker.selectedIndex = nextIndex;
    showCurrentPage({ reframe: pageChanged });
  }
}

function showCurrentPage({ reframe = false } = {}) {
  const index = Math.max(0, document.getElementById('page-picker').selectedIndex);
  const svgMarkup = previewPages[index];
  if (!svgMarkup) return;
  if (previewViewport) {
    previewViewport.mountSvg(svgMarkup, reframe ? { reframe: true } : undefined);
  } else {
    const host = document.getElementById('preview-host');
    host.innerHTML = svgMarkup;
    host.scrollTo(0, 0);
  }
}

function downloadSvg() {
  // The editor's keyboard shortcut also reaches this handler.
  if (document.getElementById('download-btn').disabled) return;
  const index = Math.max(0, document.getElementById('page-picker').selectedIndex);
  const svgMarkup = previewPages[index];
  if (!svgMarkup) {
    setStatus('preview', 'Nothing to download yet.', 'warn', true);
    return;
  }
  const blob = new Blob([svgMarkup], { type: 'image/svg+xml' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  const page = document.getElementById('page-picker').value;
  a.download = previewPages.length > 1 ? `diagram-${page}.svg` : 'diagram.svg';
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

// ---------- Diagnostics sidebar panel ----------

/**
 * Populate (or clear) the diagnostics panel that sits between the editor and
 * the status bar.  Each diagnostic gets a clickable "line N, col M" link that
 * moves the CodeMirror cursor to the reported position.
 *
 * @param {Array<{severity?: string, message?: string, line?: number, column?: number}>} diags
 */
function showDiagnosticsPanel(diags) {
  const panel = document.getElementById('diagnostics-panel');
  if (!panel) return;
  if (!diags || diags.length === 0) {
    panel.hidden = true;
    panel.innerHTML = '';
    return;
  }
  panel.hidden = false;
  panel.innerHTML = diags.map((d) => {
    const sev = d.severity || 'error';
    const msg = escapeHtml(d.message || 'Render failed.');
    let locHtml = '';
    if (d.line) {
      const col = d.column || 1;
      // The link text and aria-label describe the position; clicking it jumps
      // the CM6 cursor to that line/col without scrolling the page.
      locHtml = `<button class="diag-loc" data-line="${d.line}" data-col="${col}" title="Jump to line ${d.line}, col ${col}" aria-label="Jump to line ${d.line}, col ${col}">line ${d.line}${d.column ? `, col ${col}` : ''}</button>`;
    }
    return `<div class="diag-row diag-${sev}">${locHtml}<span class="diag-msg">${msg}</span></div>`;
  }).join('');

  // Wire up jump-to-line buttons.
  panel.querySelectorAll('.diag-loc').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (!view) return;
      const line = parseInt(btn.dataset.line, 10);
      const col = parseInt(btn.dataset.col, 10) || 1;
      jumpToPosition(line, col);
    });
  });
}

/**
 * Move the CodeMirror 6 cursor to the given 1-based line and column, and
 * scroll the line into view.
 */
function jumpToPosition(line, col) {
  if (!view) return;
  const doc = view.state.doc;
  // Clamp to document bounds.
  const lineObj = doc.line(Math.min(line, doc.lines));
  const pos = Math.min(lineObj.from + (col - 1), lineObj.to);
  view.dispatch({
    selection: { anchor: pos },
    scrollIntoView: true,
  });
  view.focus();
}

const statusTimers = new Map();

function setStatus(which, message, kind = 'ok', revertAfter = false) {
  const bar = document.getElementById(`${which}-status`);
  const txt = document.getElementById(`${which}-status-text`);
  if (!bar || !txt) return;
  clearTimeout(statusTimers.get(which));
  bar.classList.remove('ok', 'warn', 'bad');
  if (kind) bar.classList.add(kind);
  txt.textContent = message;
  if (revertAfter) {
    statusTimers.set(which, setTimeout(() => {
      if (which === 'preview') txt.textContent = engine ? engine.describe() : '';
      if (which === 'editor') txt.textContent = 'Ready. Ctrl/⌘+Enter to render.';
    }, 2500));
  }
}

/**
 * Update (or hide) the include-resolved pill in the preview status bar.
 * @param {number} count  Number of includes successfully fetched.
 * @param {string[]} errors  List of error messages from failed includes.
 */
function showIncludePill(count, errors) {
  const bar = document.getElementById('preview-status');
  if (!bar) return;
  // Remove any existing pill first.
  bar.querySelector('.include-pill')?.remove();
  if (count === 0 && errors.length === 0) return;

  const pill = document.createElement('span');
  pill.className = 'include-pill';
  const hasErrors = errors.length > 0;
  if (count > 0 && !hasErrors) {
    pill.textContent = `🔗 ${count} include(s) resolved`;
    pill.title = `${count} !include directive(s) were fetched and inlined by the browser pre-processor.`;
    pill.classList.add('include-pill-ok');
  } else if (count > 0 && hasErrors) {
    pill.textContent = `🔗 ${count} ok / ${errors.length} failed`;
    pill.title = errors.join('\n');
    pill.classList.add('include-pill-warn');
  } else {
    pill.textContent = `⚠️ ${errors.length} include(s) failed`;
    pill.title = errors.join('\n');
    pill.classList.add('include-pill-warn');
  }
  // Make the pill expandable: clicking shows a tooltip-style popover with URLs.
  pill.setAttribute('role', 'button');
  pill.setAttribute('tabindex', '0');
  pill.addEventListener('click', () => toggleIncludeDetail(pill, count, errors));
  pill.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); toggleIncludeDetail(pill, count, errors); }
  });
  bar.appendChild(pill);
}

function toggleIncludeDetail(pill, count, errors) {
  const existing = pill.querySelector('.include-pill-detail');
  if (existing) { existing.remove(); return; }
  const detail = document.createElement('span');
  detail.className = 'include-pill-detail';
  const lines = [];
  if (count > 0) lines.push(`${count} resolved`);
  errors.forEach((e) => lines.push(`✗ ${e}`));
  detail.textContent = lines.join(' | ');
  pill.appendChild(detail);
}

function escapeHtml(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

init().catch((err) => {
  setStatus('editor', `Editor failed to start: ${err.message || err}`, 'bad');
  // Also surface in the preview pane so users see something went wrong even
  // if they don't notice the status bar.
  showPreviewPlaceholder(`
    <div class="preview-placeholder">
      <span class="pill">startup error</span>
      <p>${escapeHtml(err.message || String(err))}</p>
    </div>`);
  console.error(err);
});
