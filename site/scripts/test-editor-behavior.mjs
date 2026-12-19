import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

// Register lightweight in-memory stubs for CodeMirror packages so pure-Node tests
// import the real `site/static/js/editor.js` module without browser import maps
// or node_modules dependencies. Works on Node 20.6+, 22, and 24.
const CODEMIRROR_STUB_LOADER = `
const STUBS = {
  'codemirror': \`
    export const basicSetup = { name: 'basicSetup' };
    export class EditorView {
      constructor({ state, parent } = {}) {
        this.state = state;
        this.parent = parent;
        this.dispatched = [];
        this.focused = false;
      }
      dispatch(spec) {
        this.dispatched.push(spec);
      }
      focus() {
        this.focused = true;
      }
      static theme(spec, opts) {
        return { kind: 'cm-theme', spec, opts };
      }
      static contentAttributes = {
        of(attrs) { return { kind: 'cm-content-attrs', attrs }; },
      };
      static updateListener = {
        of(fn) { return { kind: 'cm-update-listener', fn }; },
      };
    }
  \`,
  '@codemirror/state': \`
    export class Compartment {
      of(ext) { return { kind: 'compartment-of', compartment: this, ext }; }
      reconfigure(ext) { return { kind: 'compartment-reconfigure', compartment: this, ext }; }
    }
    export const EditorState = {
      create(config) {
        return {
          ...config,
          doc: {
            length: (config.doc || '').length,
            toString: () => config.doc || '',
          },
        };
      },
    };
  \`,
  '@codemirror/view': \`
    export const keymap = { of(bindings) { return { kind: 'keymap', bindings }; } };
  \`,
  '@codemirror/commands': \`
    export const defaultKeymap = [];
    export const history = () => ({ kind: 'history' });
    export const historyKeymap = [];
  \`,
  '@codemirror/language': \`
    export const StreamLanguage = { define(parser) { return { kind: 'stream-lang', parser }; } };
    export const syntaxHighlighting = (style) => ({ kind: 'syntax-highlighting', style });
    export const HighlightStyle = { define(specs) { return { kind: 'highlight-style', specs }; } };
  \`,
  '@lezer/highlight': \`
    export const tags = new Proxy({}, { get(_, prop) { return String(prop); } });
  \`,
};

export async function resolve(specifier, context, nextResolve) {
  if (Object.prototype.hasOwnProperty.call(STUBS, specifier)) {
    return {
      shortCircuit: true,
      url: 'stub:///' + encodeURIComponent(specifier),
    };
  }
  return nextResolve(specifier, context);
}

export async function load(url, context, nextLoad) {
  if (url.startsWith('stub:///')) {
    const key = decodeURIComponent(url.slice('stub:///'.length));
    return {
      shortCircuit: true,
      format: 'module',
      source: STUBS[key],
    };
  }
  return nextLoad(url, context);
}
`;

register(`data:text/javascript;base64,${Buffer.from(CODEMIRROR_STUB_LOADER).toString('base64')}`);

globalThis.__PUML_EDITOR_NO_AUTO_INIT__ = true;

import { PreviewViewportController } from '../static/js/preview-viewport.js';

const {
  DEFAULT_SOURCE,
  DRAFT_STORAGE_KEY,
  INCLUDE_PILL_DETAIL_ID,
  resolveIncludeBaseUrl,
  resolveStdlibBaseUrl,
  resolveIncludes,
  normalizeDraftFrontend,
  parseStudioUrlOverrides,
  loadDraft,
  saveDraft,
  clearDraft,
  resolveInitialStudioState,
  makeEditorThemeExtension,
  bindColorSchemeTheme,
  isFullDocumentPasteTransaction,
  shouldReframeForUpdate,
  canRestoreLastGoodSource,
  createLastGoodTracker,
  showDiagnosticsPanel,
  showIncludePill,
  escapeHtml,
} = await import('../static/js/editor.js');

function makeMemoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    getItem(key) {
      return map.has(key) ? map.get(key) : null;
    },
    setItem(key, value) {
      map.set(key, String(value));
    },
    removeItem(key) {
      map.delete(key);
    },
    dump() {
      return Object.fromEntries(map.entries());
    },
  };
}

function makeThrowingStorage(error = new Error('SecurityError: storage denied')) {
  return {
    getItem() { throw error; },
    setItem() { throw error; },
    removeItem() { throw error; },
  };
}

function makeDoc(text) {
  return {
    length: text.length,
    toString: () => text,
  };
}

function makeTransaction({
  oldText,
  newText,
  changes,
  userEvent = 'input.paste',
  docChanged = true,
}) {
  return {
    docChanged,
    startState: { doc: makeDoc(oldText) },
    newDoc: makeDoc(newText),
    isUserEvent(name) {
      return Boolean(userEvent && (userEvent === name || userEvent.startsWith(`${name}.`)));
    },
    changes: {
      iterChanges(cb) {
        for (const c of changes) {
          cb(c.fromA, c.toA, c.fromB, c.toB, makeDoc(c.insert ?? ''));
        }
      },
    },
  };
}

function makeMockElement(tagName) {
  const listeners = new Map();
  const attrs = new Map();
  const classes = new Set();
  const el = {
    tagName: tagName.toUpperCase(),
    id: '',
    type: '',
    title: '',
    hidden: false,
    textContent: '',
    _innerHTML: '',
    style: {},
    dataset: {},
    parentNode: null,
    children: [],
    classList: {
      add(...names) { names.forEach((n) => classes.add(n)); },
      remove(...names) { names.forEach((n) => classes.delete(n)); },
      toggle(n, force) {
        if (force === undefined) {
          if (classes.has(n)) classes.delete(n); else classes.add(n);
        } else if (force) {
          classes.add(n);
        } else {
          classes.delete(n);
        }
      },
      contains(n) { return classes.has(n); },
    },
    set className(val) {
      classes.clear();
      String(val || '').split(/\s+/).filter(Boolean).forEach((n) => classes.add(n));
    },
    get className() {
      return [...classes].join(' ');
    },
    set innerHTML(val) {
      el._innerHTML = String(val);
      el.children = [];
    },
    get innerHTML() {
      return el._innerHTML;
    },
    setAttribute(name, val) {
      if (name === 'id') el.id = String(val);
      attrs.set(name, String(val));
    },
    removeAttribute(name) {
      if (name === 'id') el.id = '';
      attrs.delete(name);
    },
    getAttribute(name) {
      if (name === 'id') return el.id || null;
      return attrs.has(name) ? attrs.get(name) : null;
    },
    hasAttribute(name) {
      return attrs.has(name);
    },
    appendChild(child) {
      child.parentNode = el;
      el.children.push(child);
      return child;
    },
    remove() {
      if (!el.parentNode) return;
      const idx = el.parentNode.children.indexOf(el);
      if (idx >= 0) el.parentNode.children.splice(idx, 1);
      el.parentNode = null;
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    dispatch(type, event = {}) {
      const ev = {
        defaultPrevented: false,
        propagationStopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.propagationStopped = true; },
        target: el,
        ...event,
      };
      for (const fn of [...(listeners.get(type) || [])]) {
        fn(ev);
      }
      return ev;
    },
    querySelector(selector) {
      const match = (node) => {
        if (selector.startsWith('.')) return node.classList.contains(selector.slice(1));
        if (selector.startsWith('#')) return node.id === selector.slice(1);
        return node.tagName === selector.toUpperCase();
      };
      const queue = [...el.children];
      while (queue.length) {
        const cur = queue.shift();
        if (match(cur)) return cur;
        queue.push(...cur.children);
      }
      return null;
    },
    querySelectorAll(selector) {
      const out = [];
      const match = (node) => {
        if (selector.startsWith('.')) return node.classList.contains(selector.slice(1));
        if (selector.startsWith('#')) return node.id === selector.slice(1);
        return node.tagName === selector.toUpperCase();
      };
      const walk = (node) => {
        for (const child of node.children) {
          if (match(child)) out.push(child);
          walk(child);
        }
      };
      walk(el);
      return out;
    },
  };
  return el;
}

// ---------------------------------------------------------------------------
// 1. Relative !include base URL resolution (GitHub Pages /puml/ & loopback)
// ---------------------------------------------------------------------------

test('resolveIncludeBaseUrl & resolveStdlibBaseUrl derive accurately from siteBaseUrl across deploys', () => {
  // GitHub Pages subpath (/puml/) with and without trailing slash
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: 'https://alliecatowo.github.io/puml/',
      locationHref: 'https://alliecatowo.github.io/puml/editor/',
    }),
    'https://alliecatowo.github.io/puml/examples/',
  );
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: 'https://alliecatowo.github.io/puml',
      locationHref: 'https://alliecatowo.github.io/puml/editor/',
    }),
    'https://alliecatowo.github.io/puml/examples/',
  );
  assert.equal(
    resolveStdlibBaseUrl({
      siteBase: 'https://alliecatowo.github.io/puml/',
      locationHref: 'https://alliecatowo.github.io/puml/editor/',
    }),
    'https://alliecatowo.github.io/puml/stdlib/',
  );

  // Loopback /puml/ preview (both absolute meta and relative pathname fallback)
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: 'http://127.0.0.1:4173/puml/',
      locationHref: 'http://127.0.0.1:4173/puml/editor/',
    }),
    'http://127.0.0.1:4173/puml/examples/',
  );
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: '/puml/',
      locationHref: 'http://127.0.0.1:4173/puml/editor/',
    }),
    'http://127.0.0.1:4173/puml/examples/',
  );
  assert.equal(
    resolveStdlibBaseUrl({
      siteBase: '/puml/',
      locationHref: 'http://127.0.0.1:4173/puml/editor/',
    }),
    'http://127.0.0.1:4173/puml/stdlib/',
  );

  // Loopback root / preview
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: 'http://127.0.0.1:1111/',
      locationHref: 'http://127.0.0.1:1111/editor/',
    }),
    'http://127.0.0.1:1111/examples/',
  );
  assert.equal(
    resolveIncludeBaseUrl({
      siteBase: '/',
      locationHref: 'http://127.0.0.1:1111/editor/',
    }),
    'http://127.0.0.1:1111/examples/',
  );

  // Explicit runtime override and offline fallback
  assert.equal(
    resolveIncludeBaseUrl({
      explicitOverride: 'https://cdn.example.com/custom-examples',
      siteBase: 'http://127.0.0.1:1111/',
    }),
    'https://cdn.example.com/custom-examples/',
  );
  assert.equal(
    resolveIncludeBaseUrl({ siteBase: '', locationHref: undefined }),
    'https://alliecatowo.github.io/puml/examples/',
  );
});

test('resolveIncludes fetches relative paths against GitHub Pages /puml/examples/ and stdlib against /puml/stdlib/', async () => {
  const prevDoc = globalThis.document;
  const prevWin = globalThis.window;
  globalThis.document = {
    querySelector(sel) {
      if (sel === 'meta[name="site-base"]') {
        return { content: 'https://alliecatowo.github.io/puml/' };
      }
      return null;
    },
  };
  globalThis.window = {
    location: {
      href: 'https://alliecatowo.github.io/puml/editor/',
      pathname: '/puml/editor/',
    },
  };

  try {
    const requestedUrls = [];
    const fakeFetch = async (url) => {
      requestedUrls.push(url);
      if (url.endsWith('/examples/sequence/01_basic.puml')) {
        return { ok: true, status: 200, text: async () => '@startuml\nAlice -> Bob: Included\n@enduml' };
      }
      if (url.endsWith('/stdlib/C4/C4_Context.puml')) {
        return { ok: true, status: 200, text: async () => "' C4 stub" };
      }
      return { ok: false, status: 404, text: async () => '' };
    };

    const res = await resolveIncludes(
      '@startuml\n!include sequence/01_basic.puml\n!include <C4/C4_Context>\n@enduml',
      8,
      { fetchFn: fakeFetch },
    );

    assert.deepEqual(requestedUrls, [
      'https://alliecatowo.github.io/puml/examples/sequence/01_basic.puml',
      'https://alliecatowo.github.io/puml/stdlib/C4/C4_Context.puml',
    ]);
    assert.equal(res.count, 2);
    assert.deepEqual(res.errors, []);
    assert.match(res.text, /Alice -> Bob: Included/);
  } finally {
    globalThis.document = prevDoc;
    globalThis.window = prevWin;
  }
});

// ---------------------------------------------------------------------------
// 2. Reactive dark/light CodeMirror theme binding
// ---------------------------------------------------------------------------

test('bindColorSchemeTheme initializes from matchMedia and handles live addEventListener + legacy addListener changes', () => {
  assert.deepEqual(makeEditorThemeExtension(false).opts, { dark: true });
  assert.deepEqual(makeEditorThemeExtension(true).opts, { dark: false });

  // Modern MediaQueryList (addEventListener / removeEventListener)
  const modernListeners = new Set();
  const modernMql = {
    matches: false,
    addEventListener(type, fn) { if (type === 'change') modernListeners.add(fn); },
    removeEventListener(type, fn) { if (type === 'change') modernListeners.delete(fn); },
  };
  const modernUpdates = [];
  const modernBinding = bindColorSchemeTheme({
    matchMediaFn: (q) => {
      assert.equal(q, '(prefers-color-scheme: light)');
      return modernMql;
    },
    onThemeChange: (isLight) => modernUpdates.push(makeEditorThemeExtension(isLight).opts),
  });

  assert.equal(modernBinding.isLight, false);
  assert.equal(modernListeners.size, 1);

  modernMql.matches = true;
  for (const fn of modernListeners) fn({ matches: true });
  modernMql.matches = false;
  for (const fn of modernListeners) fn({ matches: false });
  assert.deepEqual(modernUpdates, [{ dark: false }, { dark: true }]);

  modernBinding.detach();
  assert.equal(modernListeners.size, 0);

  // Legacy MediaQueryList fallback (addListener / removeListener)
  const legacyListeners = new Set();
  const legacyMql = {
    matches: true,
    addListener(fn) { legacyListeners.add(fn); },
    removeListener(fn) { legacyListeners.delete(fn); },
  };
  const legacyUpdates = [];
  const legacyBinding = bindColorSchemeTheme({
    matchMediaFn: () => legacyMql,
    onThemeChange: (isLight) => legacyUpdates.push(isLight),
  });
  assert.equal(legacyBinding.isLight, true);
  for (const fn of legacyListeners) fn({ matches: false });
  assert.deepEqual(legacyUpdates, [false]);
  legacyBinding.detach();
  assert.equal(legacyListeners.size, 0);

  // Unavailable matchMedia defaults safely to dark mode
  const fallbackBinding = bindColorSchemeTheme({
    matchMediaFn: () => null,
    onThemeChange: () => { throw new Error('should not fire'); },
  });
  assert.equal(fallbackBinding.isLight, false);
});

// ---------------------------------------------------------------------------
// 3. Accessible native <button> include disclosure pill semantics
// ---------------------------------------------------------------------------

test('showIncludePill uses native <button type="button"> with synchronized aria-expanded, aria-controls, and Escape dismissal', () => {
  const prevDoc = globalThis.document;
  const docKeydownListeners = new Set();
  const previewStatus = makeMockElement('div');
  previewStatus.id = 'preview-status';

  globalThis.document = {
    getElementById(id) {
      return id === 'preview-status' ? previewStatus : null;
    },
    createElement(tag) {
      return makeMockElement(tag);
    },
    addEventListener(type, fn) {
      if (type === 'keydown') docKeydownListeners.add(fn);
    },
    removeEventListener(type, fn) {
      if (type === 'keydown') docKeydownListeners.delete(fn);
    },
  };

  try {
    const pill = showIncludePill(1, ['include failed: missing.puml (HTTP 404)']);
    assert(pill, 'pill is created');
    assert.equal(pill.tagName, 'BUTTON');
    assert.equal(pill.type, 'button');
    assert.equal(pill.hasAttribute('role'), false, 'native button must not duplicate role="button"');
    assert.equal(pill.hasAttribute('tabindex'), false, 'native button must not set redundant tabindex');
    assert.equal(pill.getAttribute('aria-expanded'), 'false');
    assert.equal(pill.getAttribute('aria-controls'), INCLUDE_PILL_DETAIL_ID);

    const detail = pill.querySelector('.include-pill-detail');
    assert(detail, 'detail popover element exists');
    assert.equal(detail.id, INCLUDE_PILL_DETAIL_ID);
    assert.equal(detail.hidden, true);
    assert.equal(detail.style.display, 'none');

    // Click opens disclosure
    pill.dispatch('click');
    assert.equal(pill.getAttribute('aria-expanded'), 'true');
    assert.equal(detail.hidden, false);
    assert.equal(detail.style.display, '');
    assert.equal(docKeydownListeners.size, 1);

    // Escape on pill collapses disclosure and cleans up document listener
    const escOnPill = pill.dispatch('keydown', { key: 'Escape' });
    assert.equal(escOnPill.defaultPrevented, true);
    assert.equal(escOnPill.propagationStopped, true);
    assert.equal(pill.getAttribute('aria-expanded'), 'false');
    assert.equal(detail.hidden, true);
    assert.equal(detail.style.display, 'none');
    assert.equal(docKeydownListeners.size, 0);

    // Re-open, then dismiss via document-level Escape
    pill.dispatch('click');
    assert.equal(pill.getAttribute('aria-expanded'), 'true');
    assert.equal(docKeydownListeners.size, 1);
    const docEv = {
      key: 'Escape',
      defaultPrevented: false,
      propagationStopped: false,
      preventDefault() { this.defaultPrevented = true; },
      stopPropagation() { this.propagationStopped = true; },
    };
    for (const fn of [...docKeydownListeners]) fn(docEv);
    assert.equal(docEv.defaultPrevented, true);
    assert.equal(pill.getAttribute('aria-expanded'), 'false');
    assert.equal(detail.hidden, true);
    assert.equal(docKeydownListeners.size, 0);

    // Clearing removes pill cleanly
    showIncludePill(0, []);
    assert.equal(previewStatus.querySelector('.include-pill'), null);
    assert.equal(docKeydownListeners.size, 0);
  } finally {
    globalThis.document = prevDoc;
  }
});

// ---------------------------------------------------------------------------
// 4. Paste-reframe detection vs incremental edit & recovery preservation
// ---------------------------------------------------------------------------

test('paste-reframe detection reframes full/majority diagram pastes while preserving incremental edits and recovery', () => {
  const existingDoc = [
    '@startuml',
    'title Existing Deployment',
    'node "Frontend" as fe',
    'node "Backend" as be',
    'fe --> be : HTTPS',
    '@enduml',
  ].join('\n');

  const dep05 = [
    '@startuml',
    'title Three-Tier Cloud',
    'cloud "Internet" { node CDN }',
    'node "App Tier" as app',
    'CDN --> app',
    '@enduml',
  ].join('\n');

  // 1. Full-document paste replacement -> reframe
  const fullPaste = makeTransaction({
    oldText: existingDoc,
    newText: dep05,
    changes: [{ fromA: 0, toA: existingDoc.length, fromB: 0, toB: dep05.length, insert: dep05 }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(fullPaste, { lastGoodSource: existingDoc }), true);
  assert.equal(shouldReframeForUpdate({ docChanged: true, transactions: [fullPaste] }, { lastGoodSource: existingDoc }), true);

  // 2. Majority (>= 80%) paste replacement -> reframe
  const cut = Math.ceil(existingDoc.length * 0.82);
  const majorityPaste = makeTransaction({
    oldText: existingDoc,
    newText: dep05,
    changes: [{ fromA: 0, toA: cut, fromB: 0, toB: dep05.length, insert: dep05 }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(majorityPaste), true);

  // 3. Pasting into empty or whitespace-only editor -> reframe
  const emptyPaste = makeTransaction({
    oldText: '   \n',
    newText: dep05,
    changes: [{ fromA: 0, toA: 4, fromB: 0, toB: dep05.length, insert: dep05 }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(emptyPaste), true);

  // 4. Replacing @startuml with @startmindmap header via paste -> reframe
  const mindmapHeader = '@startmindmap\n* Root';
  const startHeaderSwap = makeTransaction({
    oldText: existingDoc,
    newText: mindmapHeader + existingDoc.slice(9),
    changes: [{ fromA: 0, toA: 9, fromB: 0, toB: mindmapHeader.length, insert: mindmapHeader }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(startHeaderSwap), true);

  // 5. Pasting a complete @start...@end... block over @startuml -> reframe
  const completeBlockOverHeader = makeTransaction({
    oldText: existingDoc,
    newText: dep05 + '\n' + existingDoc.slice(9),
    changes: [{ fromA: 0, toA: 9, fromB: 0, toB: dep05.length, insert: dep05 }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(completeBlockOverHeader), true);

  // 6. Small inline paste in middle of diagram -> MUST NOT reframe (preserve zoom/scroll)
  const inlineInsert = '\nnode "Cache" as cache';
  const inlinePos = existingDoc.indexOf('@enduml');
  const smallPaste = makeTransaction({
    oldText: existingDoc,
    newText: existingDoc.slice(0, inlinePos) + inlineInsert + '\n@enduml',
    changes: [{ fromA: inlinePos, toA: inlinePos, fromB: inlinePos, toB: inlinePos + inlineInsert.length, insert: inlineInsert }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(smallPaste), false);

  // 7. Minor tweak over @startuml keeping same diagram header (no @end, <80%) -> MUST NOT reframe
  const commentOverStart = "@startuml\n' comment";
  const headerCommentPaste = makeTransaction({
    oldText: existingDoc,
    newText: existingDoc.replace('@startuml', commentOverStart),
    changes: [{ fromA: 0, toA: 9, fromB: 0, toB: commentOverStart.length, insert: commentOverStart }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(headerCommentPaste), false);

  // 8. Incremental typing / fill / undo / programmatic replacement -> MUST NOT reframe
  for (const ev of ['input.type', 'input', 'undo', 'redo', null]) {
    const nonPaste = makeTransaction({
      oldText: existingDoc,
      newText: dep05,
      changes: [{ fromA: 0, toA: existingDoc.length, fromB: 0, toB: dep05.length, insert: dep05 }],
      userEvent: ev,
    });
    assert.equal(
      isFullDocumentPasteTransaction(nonPaste),
      false,
      `userEvent=${String(ev)} must preserve zoom/scroll`,
    );
  }

  // 9. Error -> valid recovery pasting exact lastGoodSource -> MUST NOT reframe
  const brokenDoc = '@startuml\n!!!invalid syntax!!!\n@enduml';
  const recoverByPaste = makeTransaction({
    oldText: brokenDoc,
    newText: existingDoc,
    changes: [{ fromA: 0, toA: brokenDoc.length, fromB: 0, toB: existingDoc.length, insert: existingDoc }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(recoverByPaste, { lastGoodSource: existingDoc }), false);

  // 10. Pasting a brand-new diagram over broken syntax (differs from lastGoodSource) -> reframe
  const newDiagramOverBroken = makeTransaction({
    oldText: brokenDoc,
    newText: dep05,
    changes: [{ fromA: 0, toA: brokenDoc.length, fromB: 0, toB: dep05.length, insert: dep05 }],
    userEvent: 'input.paste',
  });
  assert.equal(isFullDocumentPasteTransaction(newDiagramOverBroken, { lastGoodSource: existingDoc }), true);
});

// ---------------------------------------------------------------------------
// 5A. Draft storage save/restore/clear & URL parameter precedence
// ---------------------------------------------------------------------------

test('draft storage persists to puml.studio.draft.v1, clears on default/clearDraft, and tolerates denied storage', () => {
  const storage = makeMemoryStorage();
  const customSource = '@startuml\nAlice -> Bob: Draft\n@enduml\n';

  // Empty initially
  assert.equal(loadDraft({ storage }), null);

  // Saving default source + auto frontend removes/avoids storing redundant draft
  assert.equal(saveDraft({ source: DEFAULT_SOURCE, frontend: 'auto' }, { storage }), true);
  assert.equal(storage.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(loadDraft({ storage }), null);

  // Saving modified source + frontend persists under namespaced key
  assert.equal(saveDraft({ source: customSource, frontend: 'mermaid' }, { storage }), true);
  assert.ok(storage.getItem(DRAFT_STORAGE_KEY));
  assert.deepEqual(loadDraft({ storage }), { source: customSource, frontend: 'mermaid' });

  // Unknown frontend values normalize safely to 'auto'
  assert.equal(normalizeDraftFrontend('bogus'), 'auto');
  storage.setItem(DRAFT_STORAGE_KEY, JSON.stringify({ v: 1, source: customSource, frontend: 'bogus' }));
  assert.deepEqual(loadDraft({ storage }), { source: customSource, frontend: 'auto' });

  // Clear removes saved draft
  assert.equal(clearDraft({ storage }), true);
  assert.equal(storage.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(loadDraft({ storage }), null);

  // Malformed JSON never throws
  storage.setItem(DRAFT_STORAGE_KEY, '{not valid json');
  assert.equal(loadDraft({ storage }), null);

  // Restricted / throwing storage fails safely
  const denied = makeThrowingStorage();
  assert.equal(loadDraft({ storage: denied }), null);
  assert.equal(saveDraft({ source: customSource, frontend: 'plantuml' }, { storage: denied }), false);
  assert.equal(clearDraft({ storage: denied }), false);
});

test('resolveInitialStudioState restores draft only when URL has no explicit example/code override', () => {
  const storage = makeMemoryStorage();
  const draftSource = '@startuml\nAlice -> Bob: Saved Draft\n@enduml\n';
  saveDraft({ source: draftSource, frontend: 'plantuml' }, { storage });

  // Clean URL restores saved draft + frontend
  assert.deepEqual(
    resolveInitialStudioState({ search: '', hash: '', storage }),
    {
      initialSource: draftSource,
      initialFrontend: 'plantuml',
      exampleId: '',
      restoredDraft: true,
      hasExplicitOverride: false,
    },
  );

  // Anchor-only hash (#preview-pane) is NOT an override — draft still restores
  assert.deepEqual(
    resolveInitialStudioState({ search: '', hash: '#preview-pane', storage }),
    {
      initialSource: draftSource,
      initialFrontend: 'plantuml',
      exampleId: '',
      restoredDraft: true,
      hasExplicitOverride: false,
    },
  );

  // ?example= override suppresses draft restoration
  assert.deepEqual(
    resolveInitialStudioState({ search: '?example=sequence/01_basic', hash: '', storage }),
    {
      initialSource: DEFAULT_SOURCE,
      initialFrontend: 'auto',
      exampleId: 'sequence/01_basic',
      restoredDraft: false,
      hasExplicitOverride: true,
    },
  );

  // ?open= override (gallery links) suppresses draft restoration
  assert.deepEqual(
    resolveInitialStudioState({ search: '?open=deployment/05_three_tier_cloud_onprem', hash: '', storage }),
    {
      initialSource: DEFAULT_SOURCE,
      initialFrontend: 'auto',
      exampleId: 'deployment/05_three_tier_cloud_onprem',
      restoredDraft: false,
      hasExplicitOverride: true,
    },
  );

  // #example= override suppresses draft restoration
  assert.deepEqual(
    resolveInitialStudioState({ search: '', hash: '#example=class/14_nested_packages', storage }),
    {
      initialSource: DEFAULT_SOURCE,
      initialFrontend: 'auto',
      exampleId: 'class/14_nested_packages',
      restoredDraft: false,
      hasExplicitOverride: true,
    },
  );

  // #code= override loads inline code and suppresses draft restoration
  const encoded = encodeURIComponent('@startuml\nBob -> Alice: From Hash\n@enduml');
  assert.deepEqual(
    resolveInitialStudioState({ search: '', hash: `#code=${encoded}`, storage }),
    {
      initialSource: '@startuml\nBob -> Alice: From Hash\n@enduml',
      initialFrontend: 'auto',
      exampleId: '',
      restoredDraft: false,
      hasExplicitOverride: true,
    },
  );

  // Explicit ?frontend= overrides draft frontend while keeping draft source when no example/code override
  assert.deepEqual(
    resolveInitialStudioState({ search: '?frontend=mermaid', hash: '', storage }),
    {
      initialSource: draftSource,
      initialFrontend: 'mermaid',
      exampleId: '',
      restoredDraft: true,
      hasExplicitOverride: false,
    },
  );

  // Direct parseStudioUrlOverrides check with combined hash params
  assert.deepEqual(
    parseStudioUrlOverrides({ search: '', hash: '#example=sequence/01_basic&dialect=picouml' }),
    {
      exampleId: 'sequence/01_basic',
      code: null,
      frontend: 'picouml',
      hasExplicitOverride: true,
    },
  );
});

// ---------------------------------------------------------------------------
// 5B. Last-good recovery state transitions & diagnostic security contracts
// ---------------------------------------------------------------------------

test('createLastGoodTracker tracks valid multi-page/single-page renders and gates recovery cleanly', () => {
  const tracker = createLastGoodTracker();
  const valid1 = '@startuml\nAlice -> Bob: v1\n@enduml';
  const valid2 = '@startuml\nAlice -> Bob: v2\n@enduml';
  const broken = '@startuml\n!!!broken!!!\n@enduml';

  assert.equal(tracker.get(), null);
  assert.equal(tracker.canRestore(broken), false);
  assert.equal(canRestoreLastGoodSource(null, broken), false);

  // 0 pages never counts as valid
  tracker.recordSuccess(valid1, 0);
  assert.equal(tracker.get(), null);

  // Incomplete preview with include errors does not overwrite last good
  tracker.recordSuccess(valid1, 1, 1);
  assert.equal(tracker.get(), null);

  // Valid render with pages > 0 records lastGoodSource
  tracker.recordSuccess(valid1, 1, 0);
  assert.equal(tracker.get(), valid1);
  assert.equal(tracker.canRestore(valid1), false, 'do not offer restore when source matches lastGoodSource');
  assert.equal(tracker.canRestore(broken), true, 'offer restore when broken source differs from lastGoodSource');

  // Subsequent valid render advances lastGoodSource
  tracker.recordSuccess(valid2, 2, 0);
  assert.equal(tracker.get(), valid2);
  assert.equal(tracker.canRestore(broken), true);

  // Subsequent failed/0-page render preserves lastGoodSource
  tracker.recordSuccess(broken, 0, 0);
  assert.equal(tracker.get(), valid2);
});

test('showDiagnosticsPanel escapes HTML, renders #restore-last-good-btn only when eligible, and wires recovery click', () => {
  const prevDoc = globalThis.document;
  const panel = makeMockElement('div');
  panel.id = 'diagnostics-panel';
  let restoreBtnEl = null;

  // Intercept innerHTML to verify escaped markup and synthesize #restore-last-good-btn for click wiring.
  const origDescriptor = Object.getOwnPropertyDescriptor(panel, 'innerHTML');
  Object.defineProperty(panel, 'innerHTML', {
    get() { return origDescriptor.get.call(this); },
    set(html) {
      origDescriptor.set.call(this, html);
      restoreBtnEl = null;
      if (String(html).includes('id="restore-last-good-btn"')) {
        const btn = makeMockElement('button');
        btn.id = 'restore-last-good-btn';
        btn.type = 'button';
        btn.className = 'diag-restore-btn';
        btn.textContent = 'Restore last valid source';
        panel.appendChild(btn);
        restoreBtnEl = btn;
      }
    },
  });

  globalThis.document = {
    getElementById(id) {
      return id === 'diagnostics-panel' ? panel : null;
    },
  };

  try {
    // 1. Escapes XSS payload and sanitizes severity; omits restore button when ineligible
    showDiagnosticsPanel(
      [{ severity: 'error" onclick="alert(1)', message: '<img src=x onerror="alert(1)">', line: 2, column: 3 }],
      { allowRestoreLastGood: false },
    );
    assert.equal(panel.hidden, false);
    assert.doesNotMatch(panel.innerHTML, /<img\b/i);
    assert.doesNotMatch(panel.innerHTML, /onclick=/i);
    assert.match(panel.innerHTML, /&lt;img src=x onerror=&quot;alert\(1\)&quot;&gt;/);
    assert.match(panel.innerHTML, /class="diag-row diag-error"/);
    assert.equal(panel.innerHTML.includes('id="restore-last-good-btn"'), false);

    // 2. Renders native button id="restore-last-good-btn" without .diag-loc when eligible, and wires click
    let restoreCalls = 0;
    showDiagnosticsPanel(
      [{ severity: 'error', message: 'Syntax error', line: 2 }],
      {
        allowRestoreLastGood: true,
        onRestoreLastGood: () => { restoreCalls++; },
      },
    );
    assert.equal(panel.hidden, false);
    assert.match(
      panel.innerHTML,
      /<button id="restore-last-good-btn" class="diag-restore-btn" type="button">Restore last valid source<\/button>/,
    );
    assert.ok(restoreBtnEl, '#restore-last-good-btn wired');
    assert.equal(restoreBtnEl.classList.contains('diag-loc'), false, 'restore button must not steal .diag-loc');
    restoreBtnEl.dispatch('click');
    assert.equal(restoreCalls, 1);

    // 3. Clearing diagnostics hides panel and wipes HTML
    showDiagnosticsPanel([]);
    assert.equal(panel.hidden, true);
    assert.equal(panel.innerHTML, '');

    // 4. escapeHtml handles all 5 HTML metacharacters
    assert.equal(escapeHtml(`&<>"'`), '&amp;&lt;&gt;&quot;&#39;');
  } finally {
    globalThis.document = prevDoc;
  }
});

test('end-to-end viewport + last-good + paste-reframe lifecycle preserves [180, 90] at 1.25x on recovery and reframes on full paste', () => {
  const prevDoc = globalThis.document;
  const prevGetComputedStyle = globalThis.getComputedStyle;
  const prevRaf = globalThis.requestAnimationFrame;
  const prevCancelRaf = globalThis.cancelAnimationFrame;

  const makeViewportEl = (tag) => {
    const el = makeMockElement(tag);
    el.clientWidth = 358;
    el.clientHeight = 400;
    el.scrollLeft = 0;
    el.scrollTop = 0;
    el.disabled = false;
    el.focus = () => { el.focused = true; };
    el.replaceChildren = (...nodes) => {
      el.children = [];
      for (const n of nodes) el.appendChild(n);
    };
    el.getBoundingClientRect = () => ({
      left: 0, top: 0, width: el.clientWidth, height: el.clientHeight,
      right: el.clientWidth, bottom: el.clientHeight,
    });
    return el;
  };

  const makeMockSvg = ({ viewBox, fontSizes, boxes }) => ({
    tagName: 'svg',
    getAttribute(name) { return name === 'viewBox' ? viewBox : null; },
    querySelectorAll(selector) {
      if (selector === 'text') {
        return fontSizes.map((px) => ({
          tagName: 'text',
          textContent: 'label',
          getAttribute: (a) => (a === 'font-size' ? `${px}px` : null),
          closest: () => null,
          style: {},
        }));
      }
      if (selector === '[data-uml-kind], .uml-node') {
        return boxes.map((b) => ({
          tagName: 'g',
          closest: () => null,
          getAttribute: () => null,
          getBBox: () => b,
        }));
      }
      return [];
    },
  });

  const body = makeViewportEl('body');
  const stageFactory = { nextSvg: null };
  globalThis.document = {
    body,
    activeElement: null,
    createElement(tag) {
      const el = makeViewportEl(tag);
      const origDesc = Object.getOwnPropertyDescriptor(el, 'innerHTML');
      Object.defineProperty(el, 'innerHTML', {
        get() { return origDesc.get.call(this); },
        set(val) {
          origDesc.set.call(this, val);
          if (String(val).includes('<svg') && stageFactory.nextSvg) {
            el._svg = stageFactory.nextSvg;
          } else {
            el._svg = null;
          }
        },
      });
      const origQs = el.querySelector.bind(el);
      el.querySelector = (sel) => {
        if ((sel === ':scope > svg' || sel === 'svg') && el._svg) return el._svg;
        return origQs(sel);
      };
      return el;
    },
    addEventListener() {},
    removeEventListener() {},
  };
  globalThis.getComputedStyle = () => ({
    paddingLeft: '14px', paddingRight: '14px', paddingTop: '14px', paddingBottom: '14px',
  });
  globalThis.requestAnimationFrame = (fn) => { fn(); return 1; };
  globalThis.cancelAnimationFrame = () => {};

  const pane = makeViewportEl('section');
  const viewport = makeViewportEl('div');
  const host = makeViewportEl('div');
  Object.defineProperty(host, 'scrollWidth', {
    get() {
      const stage = host.children[0];
      const w = stage ? (parseFloat(stage.style.width) || 0) + 28 : 0;
      return Math.max(host.clientWidth, w);
    },
  });
  Object.defineProperty(host, 'scrollHeight', {
    get() {
      const stage = host.children[0];
      const h = stage ? (parseFloat(stage.style.height) || 0) + 28 : 0;
      return Math.max(host.clientHeight, h);
    },
  });

  const zoomInBtn = makeViewportEl('button');
  const zoomOutBtn = makeViewportEl('button');
  const fitBtn = makeViewportEl('button');
  const actualBtn = makeViewportEl('button');
  const resetBtn = makeViewportEl('button');
  const expandBtn = makeViewportEl('button');
  const readout = makeViewportEl('output');

  const controller = new PreviewViewportController({
    pane, viewport, host, zoomInBtn, zoomOutBtn, fitBtn, actualBtn, resetBtn, expandBtn, readout,
  });

  const d06Source = '@startuml\nnode "sidecar-logger"\nnode "envoy-proxy"\n@enduml';
  const d06Edited = '@startuml\nnode "sidecar-logger"\nnode "envoy-proxy"\n\' edit\n@enduml';
  const brokenSource = '@startuml\n!!!broken!!!\n@enduml';
  const dep05Source = '@startuml\ncloud "Internet" { node CDN }\nnode "App"\nCDN --> App\n@enduml';
  const tracker = createLastGoodTracker();

  try {
    // 1. Initial mount of deployment/06
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1245 1178',
      fontSizes: [10, 10, 11, 13],
      boxes: [{ x: 142, y: 222, width: 140, height: 44 }, { x: 945, y: 222, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg/>');
    tracker.recordSuccess(d06Source, 1, 0);

    // Zoom to 1.25x and pan to [180, 90]
    controller.setActualSize();
    controller.zoomIn();
    host.scrollLeft = 180;
    host.scrollTop = 90;
    host.dispatch('scroll');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(controller.getState().scrollLeft, 180);
    assert.equal(controller.getState().scrollTop, 90);

    // 2. Incremental typing edit preserves 1.25x & [180, 90]
    const typingTr = makeTransaction({
      oldText: d06Source,
      newText: d06Edited,
      changes: [{ fromA: d06Source.length - 7, toA: d06Source.length - 7, fromB: d06Source.length - 7, toB: d06Source.length, insert: "' edit\n" }],
      userEvent: 'input.type',
    });
    assert.equal(shouldReframeForUpdate({ docChanged: true, transactions: [typingTr] }, { lastGoodSource: tracker.get() }), false);
    controller.mountSvg('<svg/>');
    tracker.recordSuccess(d06Edited, 1, 0);
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(controller.getState().scrollLeft, 180);
    assert.equal(controller.getState().scrollTop, 90);

    // 3. Syntax error clears preview stage, disables viewport controls, enables last-good restore
    controller.showPlaceholder('<div class="preview-placeholder">render error</div>');
    assert.equal(host.querySelector('#preview-stage'), null);
    assert.equal(fitBtn.disabled, true);
    assert.equal(actualBtn.disabled, true);
    assert.equal(resetBtn.disabled, true);
    assert.equal(tracker.canRestore(brokenSource), true);

    // 4. Restoring last valid source mounts without reframe -> preserves 1.25x & [180, 90]
    controller.mountSvg('<svg/>');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(controller.getState().scrollLeft, 180);
    assert.equal(controller.getState().scrollTop, 90);

    // 5. Full-document paste of dep05 requests reframe -> centers on top CDN column (scrollLeft=503, scrollTop=0)
    const pasteTr = makeTransaction({
      oldText: d06Edited,
      newText: dep05Source,
      changes: [{ fromA: 0, toA: d06Edited.length, fromB: 0, toB: dep05Source.length, insert: dep05Source }],
      userEvent: 'input.paste',
    });
    assert.equal(shouldReframeForUpdate({ docChanged: true, transactions: [pasteTr] }, { lastGoodSource: tracker.get() }), true);
    controller.requestReframe();
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 10, 11, 13, 18],
      boxes: [
        { x: 598, y: 142, width: 140, height: 44 },
        { x: 142, y: 910, width: 140, height: 44 },
      ],
    });
    controller.mountSvg('<svg/>');
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(host.scrollLeft, 503);
    assert.equal(host.scrollTop, 0);
  } finally {
    controller.destroy();
    globalThis.document = prevDoc;
    globalThis.getComputedStyle = prevGetComputedStyle;
    globalThis.requestAnimationFrame = prevRaf;
    globalThis.cancelAnimationFrame = prevCancelRaf;
  }
});
