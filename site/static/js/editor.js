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
const DEFAULT_INCLUDE_BASE_URL = 'https://alliecatowo.github.io/puml/examples/';
const DEFAULT_STDLIB_BASE_URL = 'https://alliecatowo.github.io/puml/stdlib/';

function ensureTrailingSlash(value) {
  const str = String(value || '').trim();
  if (!str) return '';
  return str.endsWith('/') ? str : `${str}/`;
}

/**
 * Resolve a site-relative asset directory (`examples/`, `stdlib/`) from the
 * site base URL (`siteBaseUrl()`), supporting GitHub Pages `/puml/` subpaths
 * as well as loopback `/puml/` and root `/` previews.
 */
export function resolveSiteSubpathUrl(
  subdir,
  {
    explicitOverride,
    siteBase,
    locationHref,
    fallback,
  } = {},
) {
  if (explicitOverride) {
    try {
      const resolvedOverride = locationHref
        ? new URL(explicitOverride, locationHref).href
        : new URL(explicitOverride).href;
      return ensureTrailingSlash(resolvedOverride);
    } catch {
      return ensureTrailingSlash(explicitOverride);
    }
  }

  try {
    let rawBase = siteBase;
    if (rawBase === undefined) {
      const runtimeBase = typeof window !== 'undefined' ? window.__PUML_BASE__ : undefined;
      rawBase = runtimeBase || (typeof document !== 'undefined' ? siteBaseUrl() : '');
    }
    const normalizedBase = ensureTrailingSlash(rawBase);
    if (!normalizedBase) return fallback;
    const resolvedBase = locationHref
      ? new URL(normalizedBase, locationHref)
      : new URL(normalizedBase);
    return new URL(ensureTrailingSlash(subdir), resolvedBase).href;
  } catch {
    return fallback;
  }
}

// Base URL for resolving relative include paths (e.g. `!include sequence/01_basic.puml`).
export function resolveIncludeBaseUrl(options = {}) {
  return resolveSiteSubpathUrl('examples/', {
    explicitOverride: options.explicitOverride !== undefined
      ? options.explicitOverride
      : (typeof window !== 'undefined' ? window.__PUML_INCLUDE_BASE__ : undefined),
    siteBase: options.siteBase,
    locationHref: options.locationHref !== undefined
      ? options.locationHref
      : (typeof window !== 'undefined' ? window.location?.href : undefined),
    fallback: DEFAULT_INCLUDE_BASE_URL,
  });
}

// Base URL for resolving angle-bracket stdlib includes (e.g. `!include <C4/C4_Context>`).
// The stdlib/ directory is published alongside examples/ by scripts/build-site.mjs.
export function resolveStdlibBaseUrl(options = {}) {
  return resolveSiteSubpathUrl('stdlib/', {
    explicitOverride: options.explicitOverride !== undefined
      ? options.explicitOverride
      : (typeof window !== 'undefined' ? window.__PUML_STDLIB_BASE__ : undefined),
    siteBase: options.siteBase,
    locationHref: options.locationHref !== undefined
      ? options.locationHref
      : (typeof window !== 'undefined' ? window.location?.href : undefined),
    fallback: DEFAULT_STDLIB_BASE_URL,
  });
}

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
export async function resolveIncludes(source, maxDepth = 8, options = {}) {
  const includeBaseUrl = options.includeBaseUrl || resolveIncludeBaseUrl();
  const stdlibBaseUrl = options.stdlibBaseUrl || resolveStdlibBaseUrl();
  const fetchFn = options.fetchFn || fetch;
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
            url = new URL(withExt, stdlibBaseUrl).toString();
          } catch {
            url = stdlibBaseUrl + withExt;
          }
        } else {
          // Relative or double-quoted path → resolve against examples/include base.
          try {
            url = new URL(target, includeBaseUrl).toString();
          } catch {
            url = includeBaseUrl + target;
          }
        }
      }

      try {
        const resp = await fetchFn(url, { mode: 'cors' });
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
export const DEFAULT_SOURCE = `@startuml
title Welcome to puml
Alice -> Bob: Hello
Bob --> Alice: World
@enduml
`;

export const DRAFT_STORAGE_KEY = 'puml.studio.draft.v1';
export const INCLUDE_PILL_DETAIL_ID = 'include-pill-detail';

const ALLOWED_FRONTENDS = new Set(['auto', 'plantuml', 'picouml', 'mermaid']);
const START_DIRECTIVE_RE = /^\s*@start([a-z0-9_-]+)/im;
const END_DIRECTIVE_RE = /^\s*@end([a-z0-9_-]+)/im;
const PASTE_REFRAME_REPLACE_RATIO = 0.8;
const ALLOWED_DIAG_SEVERITIES = new Set(['error', 'warn', 'info']);

function getSessionStorageSafe() {
  try {
    return typeof window !== 'undefined' ? window.sessionStorage : null;
  } catch {
    return null;
  }
}

export function normalizeDraftFrontend(frontend) {
  const value = String(frontend || '').trim().toLowerCase();
  return ALLOWED_FRONTENDS.has(value) ? value : 'auto';
}

export function parseStudioUrlOverrides({ search = '', hash = '' } = {}) {
  const query = new URLSearchParams(search);
  const rawHash = String(hash || '').replace(/^#/, '');
  const hashParams = rawHash.includes('=')
    ? new URLSearchParams(rawHash)
    : new URLSearchParams();

  const exampleId = (
    query.get('open')
    || query.get('example')
    || hashParams.get('example')
    || ''
  ).trim();

  const hasCodeOverride = hashParams.has('code') && hashParams.get('code') !== '';
  const code = hasCodeOverride ? hashParams.get('code') : null;

  const frontend = (
    query.get('frontend')
    || query.get('dialect')
    || hashParams.get('frontend')
    || hashParams.get('dialect')
    || ''
  ).trim();

  return {
    exampleId,
    code,
    frontend,
    hasExplicitOverride: Boolean(exampleId || hasCodeOverride),
  };
}

// Browsers may deny storage even on read. Editing still works in memory.
export function loadDraft({
  storage = getSessionStorageSafe(),
  defaultSource = DEFAULT_SOURCE,
} = {}) {
  if (!storage) return null;
  try {
    const raw = storage.getItem(DRAFT_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    if (typeof parsed.source !== 'string') return null;
    const frontend = normalizeDraftFrontend(parsed.frontend);
    if (parsed.source === defaultSource && frontend === 'auto') {
      return null;
    }
    return {
      source: parsed.source,
      frontend,
    };
  } catch {
    return null;
  }
}

export function saveDraft(
  { source, frontend = 'auto' } = {},
  {
    storage = getSessionStorageSafe(),
    defaultSource = DEFAULT_SOURCE,
  } = {},
) {
  if (!storage || typeof source !== 'string') return false;
  const normalizedFrontend = normalizeDraftFrontend(frontend);
  try {
    if (source === defaultSource && normalizedFrontend === 'auto') {
      storage.removeItem(DRAFT_STORAGE_KEY);
      return true;
    }
    storage.setItem(
      DRAFT_STORAGE_KEY,
      JSON.stringify({
        v: 1,
        source,
        frontend: normalizedFrontend,
      }),
    );
    return true;
  } catch {
    return false;
  }
}

export function clearDraft({ storage = getSessionStorageSafe() } = {}) {
  if (!storage) return false;
  try {
    storage.removeItem(DRAFT_STORAGE_KEY);
    return true;
  } catch {
    return false;
  }
}

export function resolveInitialStudioState({
  search = '',
  hash = '',
  storage = getSessionStorageSafe(),
  defaultSource = DEFAULT_SOURCE,
} = {}) {
  const overrides = parseStudioUrlOverrides({ search, hash });
  const savedDraft = overrides.hasExplicitOverride
    ? null
    : loadDraft({ storage, defaultSource });

  const initialSource = overrides.code !== null
    ? overrides.code
    : (savedDraft ? savedDraft.source : defaultSource);

  const initialFrontend = normalizeDraftFrontend(
    overrides.frontend || (savedDraft ? savedDraft.frontend : 'auto'),
  );

  return {
    initialSource,
    initialFrontend,
    exampleId: overrides.code !== null ? '' : overrides.exampleId,
    restoredDraft: Boolean(savedDraft),
    hasExplicitOverride: overrides.hasExplicitOverride,
  };
}

export function makeEditorThemeExtension(isLight) {
  return EditorView.theme({}, { dark: !isLight });
}

export function bindColorSchemeTheme({
  matchMediaFn = (query) => (typeof window !== 'undefined' ? window.matchMedia?.(query) : null),
  onThemeChange,
} = {}) {
  const mql = typeof matchMediaFn === 'function'
    ? matchMediaFn('(prefers-color-scheme: light)')
    : null;
  const isLight = Boolean(mql?.matches);
  let detach = () => {};

  if (mql && typeof onThemeChange === 'function') {
    const handler = (event) => {
      const nextIsLight = typeof event?.matches === 'boolean'
        ? event.matches
        : Boolean(mql.matches);
      onThemeChange(nextIsLight);
    };
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', handler);
      detach = () => mql.removeEventListener?.('change', handler);
    } else if (typeof mql.addListener === 'function') {
      mql.addListener(handler);
      detach = () => mql.removeListener?.(handler);
    }
  }

  return { isLight, mql, detach };
}

/**
 * Detect whether a CodeMirror paste transaction replaces the document as a whole
 * (majority/all of prior text, pasting into an empty editor, or replacing the
 * `@start...` header with a new diagram header or complete diagram block) while
 * leaving incremental edits, small inline pastes, and error->valid recovery
 * untouched so prior zoom and scroll stay preserved.
 */
export function isFullDocumentPasteTransaction(tr, { lastGoodSource = null } = {}) {
  if (!tr || !tr.docChanged) return false;
  if (typeof tr.isUserEvent !== 'function' || !tr.isUserEvent('input.paste')) {
    return false;
  }

  const oldDoc = tr.startState?.doc;
  const newDoc = tr.newDoc ?? tr.state?.doc;
  if (!oldDoc || !newDoc) return false;

  const oldText = oldDoc.toString();
  const newText = newDoc.toString();
  if (newText.trim() === oldText.trim()) return false;
  if (lastGoodSource !== null && newText === lastGoodSource) return false;

  if (!tr.changes || typeof tr.changes.iterChanges !== 'function') {
    return false;
  }

  let replacedChars = 0;
  let insertedChars = 0;
  let minFromA = Infinity;
  let maxToA = -Infinity;
  const insertedChunks = [];

  tr.changes.iterChanges((fromA, toA, fromB, toB, inserted) => {
    replacedChars += Math.max(0, toA - fromA);
    insertedChars += Math.max(0, toB - fromB);
    if (fromA < minFromA) minFromA = fromA;
    if (toA > maxToA) maxToA = toA;
    if (inserted) insertedChunks.push(inserted.toString());
  });

  if (insertedChars === 0) return false;

  const oldLen = oldDoc.length;
  const oldTrimmedLen = oldText.trim().length;

  // Pasting a diagram into an empty or whitespace-only document.
  if (oldTrimmedLen === 0) {
    return newText.trim().length > 0;
  }

  // Paste replaces >= 80% of the prior document length.
  if (oldLen > 0 && replacedChars / oldLen >= PASTE_REFRAME_REPLACE_RATIO) {
    return true;
  }

  // Paste replaces the document's @start... header with a different diagram
  // header or a complete @start...@end... diagram block.
  const oldStartMatch = START_DIRECTIVE_RE.exec(oldText);
  if (oldStartMatch) {
    const startIdx = oldStartMatch.index;
    const startEnd = startIdx + oldStartMatch[0].length;
    const touchesStartHeader = minFromA <= startEnd && maxToA >= startIdx;
    if (touchesStartHeader) {
      const insertedText = insertedChunks.join('\n');
      const newStartMatch = START_DIRECTIVE_RE.exec(insertedText);
      const insertedCompleteBlock = Boolean(newStartMatch && END_DIRECTIVE_RE.test(insertedText));
      const changedDiagramStart = Boolean(
        newStartMatch && newStartMatch[1].toLowerCase() !== oldStartMatch[1].toLowerCase(),
      );
      if (insertedCompleteBlock || changedDiagramStart) {
        return true;
      }
    }
  }

  return false;
}

export function shouldReframeForUpdate(update, options = {}) {
  if (!update || !update.docChanged || !Array.isArray(update.transactions)) {
    return false;
  }
  return update.transactions.some((tr) => isFullDocumentPasteTransaction(tr, options));
}

export function canRestoreLastGoodSource(lastGood, currentSource) {
  return typeof lastGood === 'string' && lastGood.length > 0 && lastGood !== currentSource;
}

export function createLastGoodTracker(initialSource = null) {
  let lastGood = typeof initialSource === 'string' && initialSource.length > 0
    ? initialSource
    : null;
  return {
    get() {
      return lastGood;
    },
    recordSuccess(source, pageCount, includeErrorCount = 0) {
      if (typeof source === 'string' && source.length > 0 && pageCount > 0 && includeErrorCount === 0) {
        lastGood = source;
      }
      return lastGood;
    },
    canRestore(currentSource) {
      return canRestoreLastGoodSource(lastGood, currentSource);
    },
    reset() {
      lastGood = null;
    },
  };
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
const themeCompartment = new Compartment();
let detachColorSchemeListener = null;

// Track the source of the currently-selected example so that Reset can restore
// it rather than always falling back to DEFAULT_SOURCE.
let currentExampleSource = null;
let currentExampleId = '';
let exampleRevision = 0;
let examplePending = false;
let previewDownloadReady = false;
let suppressDraftSave = false;
let pendingPasteReframe = false;
const lastGoodTracker = createLastGoodTracker();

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
    clearDraft();
    pendingPasteReframe = false;
    setSource(currentExampleSource ?? DEFAULT_SOURCE, { persistDraft: false });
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
  const initialState = resolveInitialStudioState({
    search: window.location.search,
    hash: window.location.hash,
  });

  const frontendPicker = document.getElementById('frontend-picker');
  if (frontendPicker) {
    frontendPicker.value = initialState.initialFrontend;
    frontendPicker.addEventListener('change', () => {
      saveDraft({
        source: view ? view.state.doc.toString() : DEFAULT_SOURCE,
        frontend: frontendPicker.value,
      });
      render();
    });
  }

  detachColorSchemeListener?.();
  const initialTheme = bindColorSchemeTheme({
    onThemeChange: (nextIsLight) => {
      if (!view) return;
      view.dispatch({
        effects: themeCompartment.reconfigure(makeEditorThemeExtension(nextIsLight)),
      });
    },
  });
  detachColorSchemeListener = initialTheme.detach;

  // Build the editor.
  view = new EditorView({
    parent: document.getElementById('editor-host'),
    state: EditorState.create({
      doc: initialState.initialSource,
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
        themeCompartment.of(makeEditorThemeExtension(initialTheme.isLight)),
        EditorView.contentAttributes.of({ 'aria-label': 'Diagram source' }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            // An edit or reset must win over a still-loading example.
            const text = u.state.doc.toString();
            if (!suppressDraftSave) {
              saveDraft({
                source: text,
                frontend: document.getElementById('frontend-picker')?.value || 'auto',
              });
            }
            if (shouldReframeForUpdate(u, { lastGoodSource: lastGoodTracker.get() })) {
              pendingPasteReframe = true;
            }
            scheduleAutoRender();
            cancelPendingExample();
          }
        }),
      ],
    }),
  });

  setStatus('editor', 'Ready. Ctrl/⌘+Enter to render.', 'ok');

  // Open via ?open=family/name, ?example=family/name, or #example=family/name;
  // otherwise render the current source (#code= override, restored draft, or default).
  if (initialState.exampleId) {
    if (picker) picker.value = initialState.exampleId;
    await openExampleById(initialState.exampleId);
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

function setSource(text, { persistDraft = false } = {}) {
  const prevSuppress = suppressDraftSave;
  suppressDraftSave = !persistDraft;
  try {
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
    });
  } finally {
    suppressDraftSave = prevSuppress;
  }
}

export function restoreLastGoodSource() {
  if (!view) return false;
  const lastGood = lastGoodTracker.get();
  if (!canRestoreLastGoodSource(lastGood, view.state.doc.toString())) {
    return false;
  }
  pendingPasteReframe = false;
  setSource(lastGood, { persistDraft: true });
  render();
  view.focus();
  return true;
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
    pendingPasteReframe = false;
    previewViewport?.requestReframe();
    // Record source so Reset can restore the example (bug 2).
    currentExampleSource = text;
    clearDraft();
    setSource(text, { persistDraft: false });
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
    const pages = result.svgs.length;
    if (pendingPasteReframe) {
      pendingPasteReframe = false;
      if (rawSource !== lastGoodTracker.get()) {
        currentPageIndex = 0;
        const pagePicker = document.getElementById('page-picker');
        if (pagePicker) pagePicker.selectedIndex = 0;
        previewViewport?.requestReframe();
      }
    }
    setPreviewPages(result.svgs);
    lastGoodTracker.recordSuccess(rawSource, pages, includeErrors.length);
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
    const allowRestoreLastGood = lastGoodTracker.canRestore(rawSource);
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
      showDiagnosticsPanel(allDiags, { allowRestoreLastGood });
      showIncludePill(includeCount, includeErrors);
    } else {
      showPreviewPlaceholder(`
        <div class="preview-placeholder">
          <span class="pill">render error</span>
          <p>${escapeHtml(diagnosticLabel(diag))}</p>
        </div>`);
      setStatus('preview', diag?.line ? `Render error at line ${diag.line}.` : 'Render error.', 'bad');
      showDiagnosticsPanel([...includeDiags, ...(result.diagnostics || [])], { allowRestoreLastGood });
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
export function showDiagnosticsPanel(
  diags,
  { allowRestoreLastGood = false, onRestoreLastGood = restoreLastGoodSource } = {},
) {
  const panel = document.getElementById('diagnostics-panel');
  if (!panel) return;
  const rows = Array.isArray(diags) ? diags : [];
  if (rows.length === 0 && !allowRestoreLastGood) {
    panel.hidden = true;
    panel.innerHTML = '';
    return;
  }
  panel.hidden = false;
  const effectiveRows = rows.length > 0
    ? rows
    : [{ severity: 'error', message: 'Render failed.' }];
  const rowsHtml = effectiveRows.map((d) => {
    const sev = ALLOWED_DIAG_SEVERITIES.has(d?.severity) ? d.severity : 'error';
    const msg = escapeHtml(d?.message || 'Render failed.');
    let locHtml = '';
    const lineNum = Number.isInteger(d?.line) && d.line > 0 ? d.line : 0;
    if (lineNum) {
      const hasExplicitCol = Number.isInteger(d?.column) && d.column > 0;
      const colNum = hasExplicitCol ? d.column : 1;
      // The link text and aria-label describe the position; clicking it jumps
      // the CM6 cursor to that line/col without scrolling the page.
      locHtml = `<button type="button" class="diag-loc" data-line="${lineNum}" data-col="${colNum}" title="Jump to line ${lineNum}, col ${colNum}" aria-label="Jump to line ${lineNum}, col ${colNum}">line ${lineNum}${hasExplicitCol ? `, col ${colNum}` : ''}</button>`;
    }
    return `<div class="diag-row diag-${sev}">${locHtml}<span class="diag-msg">${msg}</span></div>`;
  }).join('');

  const restoreHtml = allowRestoreLastGood
    ? '<div class="diag-actions"><button id="restore-last-good-btn" class="diag-restore-btn" type="button">Restore last valid source</button></div>'
    : '';

  panel.innerHTML = rowsHtml + restoreHtml;

  // Wire up jump-to-line buttons.
  panel.querySelectorAll('.diag-loc').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (!view) return;
      const line = parseInt(btn.dataset.line, 10);
      const col = parseInt(btn.dataset.col, 10) || 1;
      jumpToPosition(line, col);
    });
  });

  const restoreBtn = panel.querySelector('#restore-last-good-btn');
  if (restoreBtn && typeof onRestoreLastGood === 'function') {
    restoreBtn.addEventListener('click', () => {
      onRestoreLastGood();
    });
  }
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

let cleanupIncludePillDismiss = null;

function detachIncludePillDismiss() {
  if (typeof cleanupIncludePillDismiss === 'function') {
    cleanupIncludePillDismiss();
    cleanupIncludePillDismiss = null;
  }
}

export function setIncludeDetailExpanded(pill, expanded) {
  if (!pill) return false;
  const detail = pill.querySelector('.include-pill-detail');
  if (!detail) {
    pill.setAttribute('aria-expanded', 'false');
    detachIncludePillDismiss();
    return false;
  }
  const next = Boolean(expanded);
  pill.setAttribute('aria-expanded', next ? 'true' : 'false');
  detail.hidden = !next;
  detail.style.display = next ? '' : 'none';
  if (!next) {
    detachIncludePillDismiss();
  }
  return next;
}

/**
 * Update (or hide) the include-resolved pill in the preview status bar.
 * @param {number} count  Number of includes successfully fetched.
 * @param {string[]} errors  List of error messages from failed includes.
 */
export function showIncludePill(count, errors = []) {
  const bar = document.getElementById('preview-status');
  if (!bar) return null;
  // Remove any existing pill and Escape listener first.
  detachIncludePillDismiss();
  bar.querySelector('.include-pill')?.remove();
  if (count === 0 && errors.length === 0) return null;

  const pill = document.createElement('button');
  pill.type = 'button';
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

  const detail = document.createElement('span');
  detail.id = INCLUDE_PILL_DETAIL_ID;
  detail.className = 'include-pill-detail';
  const lines = [];
  if (count > 0) lines.push(`${count} resolved`);
  errors.forEach((e) => lines.push(`✗ ${e}`));
  detail.textContent = lines.join(' | ');
  detail.hidden = true;
  detail.style.display = 'none';
  detail.style.textAlign = 'left';
  pill.appendChild(detail);

  pill.setAttribute('aria-expanded', 'false');
  pill.setAttribute('aria-controls', INCLUDE_PILL_DETAIL_ID);

  const onDocumentKeyDown = (e) => {
    if (e.key !== 'Escape') return;
    if (pill.getAttribute('aria-expanded') !== 'true') {
      detachIncludePillDismiss();
      return;
    }
    e.preventDefault();
    e.stopPropagation?.();
    setIncludeDetailExpanded(pill, false);
  };

  pill.addEventListener('click', () => {
    const willExpand = pill.getAttribute('aria-expanded') !== 'true';
    setIncludeDetailExpanded(pill, willExpand);
    if (willExpand) {
      detachIncludePillDismiss();
      document.addEventListener('keydown', onDocumentKeyDown, true);
      cleanupIncludePillDismiss = () => document.removeEventListener('keydown', onDocumentKeyDown, true);
    }
  });
  pill.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && pill.getAttribute('aria-expanded') === 'true') {
      e.preventDefault();
      e.stopPropagation?.();
      setIncludeDetailExpanded(pill, false);
    }
  });
  bar.appendChild(pill);
  return pill;
}

export function escapeHtml(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

if (typeof document !== 'undefined' && !globalThis.__PUML_EDITOR_NO_AUTO_INIT__) {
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
}
