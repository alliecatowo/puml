import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  ZOOM_STEPS,
  parseSvgLengthPx,
  parseViewBox,
  parseIntrinsicSvgSize,
  estimateRefFontPx,
  computeFitScale,
  computeReadableFloorScale,
  computeAutoScale,
  stepZoom,
  clampZoomScale,
  computeStageDimensions,
  computeTopContentFocalScroll,
  computeZoomAnchorScroll,
  computeScrollEdgeCues,
  formatZoomPercent,
  shouldIgnoreKeyboardTarget,
  allowsExpandedEscapeTarget,
  getFocusableElements,
  PreviewViewportController,
} from '../static/js/preview-viewport.js';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '..', '..');

test('parseSvgLengthPx handles absolute units and rejects relative or invalid values', () => {
  assert.equal(parseSvgLengthPx('420'), 420);
  assert.equal(parseSvgLengthPx('420.5px'), 420.5);
  assert.equal(parseSvgLengthPx(' 72pt '), 96);
  assert.equal(parseSvgLengthPx('1in'), 96);
  assert.equal(parseSvgLengthPx(160), 160);
  assert.equal(parseSvgLengthPx('100%'), null);
  assert.equal(parseSvgLengthPx('12em'), null);
  assert.equal(parseSvgLengthPx('auto'), null);
  assert.equal(parseSvgLengthPx('0'), null);
  assert.equal(parseSvgLengthPx('-20px'), null);
  assert.equal(parseSvgLengthPx(''), null);
  assert.equal(parseSvgLengthPx(null), null);
});

test('parseViewBox parses whitespace and comma separated viewBox values', () => {
  assert.deepEqual(parseViewBox('0 0 1297 1846'), {
    minX: 0,
    minY: 0,
    width: 1297,
    height: 1846,
  });
  assert.deepEqual(parseViewBox(' -12.5, 8.25, 640, 480 '), {
    minX: -12.5,
    minY: 8.25,
    width: 640,
    height: 480,
  });
  assert.equal(parseViewBox('0 0 0 100'), null);
  assert.equal(parseViewBox('0 0 100 -5'), null);
  assert.equal(parseViewBox('0 0 100'), null);
  assert.equal(parseViewBox('invalid'), null);
});

test('parseIntrinsicSvgSize prefers viewBox, falls back to width/height and getBBox without mutating', () => {
  const attrs = { viewBox: '0 0 1619 1238', width: '100%', height: '100%' };
  assert.deepEqual(parseIntrinsicSvgSize(attrs), {
    minX: 0,
    minY: 0,
    width: 1619,
    height: 1238,
  });

  assert.deepEqual(parseIntrinsicSvgSize({ width: '640px', height: '320px' }), {
    minX: 0,
    minY: 0,
    width: 640,
    height: 320,
  });

  let mutated = false;
  const mockSvg = {
    getAttribute(name) {
      return name === 'width' ? '100%' : null;
    },
    setAttribute() {
      mutated = true;
    },
    getBBox() {
      return { x: 4, y: 8, width: 300, height: 150 };
    },
  };
  assert.deepEqual(parseIntrinsicSvgSize(mockSvg), {
    minX: 4,
    minY: 8,
    width: 300,
    height: 150,
  });
  assert.equal(mutated, false);
});

test('estimateRefFontPx computes clamped 25th percentile with default 12', () => {
  assert.equal(estimateRefFontPx([]), 12);
  assert.equal(estimateRefFontPx(null), 12);
  assert.equal(estimateRefFontPx([NaN, -4, 0]), 12);

  // Typical deployment diagram: mix of 10px, 11px, 13px, 18px
  assert.equal(estimateRefFontPx([18, 13, 13, 13, 11, 11, 10, 10]), 10.75);
  // Clamping at lower and upper bounds [10, 14]
  assert.equal(estimateRefFontPx([7, 8, 8, 9]), 10);
  assert.equal(estimateRefFontPx([18, 20, 22, 24]), 14);
  // Single label font size
  assert.equal(estimateRefFontPx([13]), 13);
});

test('computeFitScale, computeReadableFloorScale, and computeAutoScale keep small diagrams fitted and wide diagrams readable', () => {
  // Small sequence diagram fits at 100% on 320px phone
  const smallAuto = computeAutoScale({
    svgWidth: 232,
    svgHeight: 172,
    availWidth: 260,
    availHeight: 360,
    refFontPx: 12,
  });
  assert.equal(smallAuto, 1.0);

  // Medium diagram slightly wider than 390px box still fits with 0 scrollbars because fitScale > readableFloor
  const mediumFit = computeFitScale({
    svgWidth: 350,
    svgHeight: 240,
    availWidth: 330,
    availHeight: 400,
  });
  const mediumAuto = computeAutoScale({
    svgWidth: 350,
    svgHeight: 240,
    availWidth: 330,
    availHeight: 400,
    refFontPx: 13,
  });
  assert.equal(mediumAuto, mediumFit);
  assert(13 * mediumAuto >= 11, 'medium diagram keeps 13px labels >= 11px');

  // Wide deployment diagrams at 320px, 375px, 390px, 900px, and 1440px viewports
  const wideCases = [
    { name: 'deployment/05 spec', svgWidth: 1297, svgHeight: 1846, refFontPx: 11 },
    { name: 'deployment/06 spec', svgWidth: 1619, svgHeight: 1238, refFontPx: 10 },
    { name: 'wide 12px diagram', svgWidth: 1600, svgHeight: 1000, refFontPx: 12 },
  ];
  const boxes = [
    { label: '320px phone', availWidth: 258, availHeight: 416 },
    { label: '375px phone', availWidth: 313, availHeight: 372 },
    { label: '390px phone', availWidth: 328, availHeight: 478 },
    { label: '900px desktop', availWidth: 388, availHeight: 400 },
    { label: '1440px desktop', availWidth: 650, availHeight: 500 },
  ];

  for (const diag of wideCases) {
    for (const box of boxes) {
      const autoScale = computeAutoScale({ ...diag, ...box });
      const fitScale = computeFitScale({ ...diag, ...box });
      assert(autoScale <= 1.0, `${diag.name} autoScale capped at 1.0`);
      assert(autoScale >= computeReadableFloorScale(diag.refFontPx));
      assert(13 * autoScale >= 11, `${diag.name} at ${box.label}: 13px node labels >= 11px`);
      assert(10 * autoScale >= 9, `${diag.name} at ${box.label}: 10px labels >= 9px`);

      const fitStage = computeStageDimensions({
        svgWidth: diag.svgWidth,
        svgHeight: diag.svgHeight,
        scale: fitScale,
        mode: 'fit',
      });
      assert(fitStage.width <= box.availWidth, `${diag.name} Fit width <= availWidth at ${box.label}`);
      assert(fitStage.height <= box.availHeight, `${diag.name} Fit height <= availHeight at ${box.label}`);
    }
  }
});

test('stepZoom traverses exact ZOOM_STEPS cleanly in both directions', () => {
  let s = ZOOM_STEPS[0];
  for (let i = 1; i < ZOOM_STEPS.length; i++) {
    s = stepZoom(s, +1);
    assert.equal(s, ZOOM_STEPS[i]);
  }
  assert.equal(stepZoom(4.0, +1), 4.0);

  for (let i = ZOOM_STEPS.length - 2; i >= 0; i--) {
    s = stepZoom(s, -1);
    assert.equal(s, ZOOM_STEPS[i]);
  }
  assert.equal(stepZoom(0.25, -1), 0.25);

  // Fit scale below minimum step steps up cleanly to 0.25
  assert.equal(stepZoom(0.19, +1), 0.25);
  // Near-exact floating values skip duplicate step
  assert.equal(stepZoom(0.999, +1), 1.25);
  assert.equal(stepZoom(1.001, -1), 0.9);
  assert.equal(clampZoomScale(5.5), 4.0);
  assert.equal(clampZoomScale(0.1, 0.25, 4.0), 0.25);
});

test('computeTopContentFocalScroll centers narrow top bands (deployment/05) and left-aligns wide top bands (deployment/06)', () => {
  // deployment/05 shape: narrow Internet column centered near x=668, wide tiers below
  const d05Boxes = [
    { x: 598, y: 142, width: 140, height: 44 }, // CDN (top band)
    { x: 584, y: 334, width: 167, height: 44 }, // WAF (y > 142 + 180)
    { x: 142, y: 910, width: 140, height: 44 }, // Redis Primary
    { x: 1393, y: 910, width: 140, height: 44 }, // SQS
  ];
  const d05ScrollPhone = computeTopContentFocalScroll({
    boxes: d05Boxes,
    viewBox: { minX: 0, minY: 0, width: 1660, height: 1520 },
    scale: 1.0,
    availWidth: 330,
  });
  // Center of CDN [598, 738] is 668 -> 668 - 330/2 = 503
  assert.equal(d05ScrollPhone.scrollLeft, 503);
  assert.equal(d05ScrollPhone.scrollTop, 0);

  // deployment/06 shape: top band spans frontend + backend [142 .. 1085] -> wider than viewport
  const d06Boxes = [
    { x: 142, y: 222, width: 140, height: 44 }, // sidecar-logger
    { x: 598, y: 222, width: 140, height: 44 }, // queue-consumer
    { x: 945, y: 222, width: 140, height: 44 }, // envoy-proxy
    { x: 142, y: 990, width: 140, height: 44 }, // postgres-0
  ];
  const d06ScrollPhone = computeTopContentFocalScroll({
    boxes: d06Boxes,
    viewBox: { minX: 0, minY: 0, width: 1245, height: 1178 },
    scale: 1.0,
    availWidth: 330,
  });
  // Left-aligned to max(0, 142 * 1.0 - 16) = 126
  assert.equal(d06ScrollPhone.scrollLeft, 126);
  assert.equal(d06ScrollPhone.scrollTop, 0);

  // Non-zero viewBox minX offset
  const shifted = computeTopContentFocalScroll({
    boxes: [
      { x: 100, y: 50, width: 100, height: 40 },
      { x: 700, y: 50, width: 100, height: 40 },
    ],
    viewBox: { minX: -50, minY: 0, width: 1200, height: 600 },
    scale: 1.0,
    availWidth: 300,
  });
  // bandLeftPx = (100 - (-50)) * 1 = 150 -> max(0, 150 - 16) = 134
  assert.equal(shifted.scrollLeft, 134);
  assert.equal(shifted.scrollTop, 0);

  // Small diagram fitting inside viewport returns (0, 0)
  assert.deepEqual(
    computeTopContentFocalScroll({
      boxes: [{ x: 16, y: 16, width: 80, height: 32 }],
      viewBox: { minX: 0, minY: 0, width: 232, height: 172 },
      scale: 1.0,
      availWidth: 330,
    }),
    { scrollLeft: 0, scrollTop: 0 },
  );
});

test('computeZoomAnchorScroll keeps cursor SVG coordinate stationary across zoom changes', () => {
  const { scrollLeft, scrollTop } = computeZoomAnchorScroll({
    svgRelX: 636,
    svgRelY: 200,
    newScale: 2.0,
    viewportX: 150,
    viewportY: 100,
    stageOffsetLeft: 14,
    stageOffsetTop: 14,
    maxScrollLeft: 3000,
    maxScrollTop: 2500,
  });
  assert.equal(scrollLeft, 14 + 636 * 2 - 150);
  assert.equal(scrollTop, 14 + 200 * 2 - 100);

  // Clamps cleanly when zooming back out
  const clamped = computeZoomAnchorScroll({
    svgRelX: 20,
    svgRelY: 20,
    newScale: 0.5,
    viewportX: 150,
    viewportY: 100,
    stageOffsetLeft: 14,
    stageOffsetTop: 14,
    maxScrollLeft: 0,
    maxScrollTop: 0,
  });
  assert.deepEqual(clamped, { scrollLeft: 0, scrollTop: 0 });
});

test('computeScrollEdgeCues, formatZoomPercent, and shouldIgnoreKeyboardTarget behave accurately', () => {
  assert.deepEqual(
    computeScrollEdgeCues({
      scrollLeft: 0,
      scrollTop: 0,
      clientWidth: 350,
      clientHeight: 400,
      scrollWidth: 350,
      scrollHeight: 400,
    }),
    { left: false, right: false, top: false, bottom: false, pannable: false },
  );

  assert.deepEqual(
    computeScrollEdgeCues({
      scrollLeft: 120,
      scrollTop: 0,
      clientWidth: 350,
      clientHeight: 400,
      scrollWidth: 1660,
      scrollHeight: 1520,
    }),
    { left: true, right: true, top: false, bottom: true, pannable: true },
  );

  assert.equal(formatZoomPercent(1.0), '100%');
  assert.equal(formatZoomPercent(0.9166), '92%');
  assert.equal(formatZoomPercent(NaN), '—');

  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'SELECT' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'INPUT' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'TEXTAREA' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'DIV', isContentEditable: true }), true);
  assert.equal(
    shouldIgnoreKeyboardTarget({
      tagName: 'DIV',
      closest: (sel) => sel.includes('.cm-editor'),
    }),
    true,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({
      tagName: 'DIV',
      closest: () => null,
    }),
    false,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({
      tagName: 'BUTTON',
      closest: () => null,
    }),
    false,
  );
});

test('committed wide deployment SVGs yield readable auto scales on phone and desktop', async () => {
  const fixtures = [
    'docs/examples/deployment/05_three_tier_cloud_onprem.svg',
    'docs/examples/deployment/06_kubernetes_pods_containers.svg',
  ];
  for (const rel of fixtures) {
    const svgText = await readFile(resolve(repoRoot, rel), 'utf8');
    const vbMatch = svgText.match(/viewBox="([^"]+)"/);
    assert(vbMatch, `${rel} must have viewBox`);
    const metrics = parseIntrinsicSvgSize({ viewBox: vbMatch[1] });
    assert(metrics && metrics.width > 1000, `${rel} is a wide diagram`);

    const fontSizes = [...svgText.matchAll(/<text[^>]*font-size="([^"]+)"/g)]
      .map((m) => parseSvgLengthPx(m[1]))
      .filter(Boolean);
    const refFontPx = estimateRefFontPx(fontSizes);
    const autoPhone = computeAutoScale({
      svgWidth: metrics.width,
      svgHeight: metrics.height,
      availWidth: 328,
      availHeight: 478,
      refFontPx,
    });
    assert(autoPhone >= 0.95 && autoPhone <= 1.0, `${rel} opens near 100% readable scale on 390px phone`);
    assert(13 * autoPhone >= 11, `${rel} keeps 13px node labels >= 11px`);
    assert(10 * autoPhone >= 9, `${rel} keeps 10px labels >= 9px`);
  }
});

// ---------------------------------------------------------------------------
// Lightweight mock-DOM harness for PreviewViewportController state machine
// ---------------------------------------------------------------------------

function makeMockElement(tagName = 'DIV') {
  const attrs = new Map();
  const classes = new Set();
  const listeners = new Map();
  const el = {
    tagName,
    id: '',
    className: '',
    textContent: '',
    disabled: false,
    hidden: false,
    inert: false,
    title: '',
    style: {},
    parentElement: null,
    parentNode: null,
    children: [],
    scrollLeft: 0,
    scrollTop: 0,
    clientWidth: 358,
    clientHeight: 506,
    focused: false,
    classList: {
      toggle(name, force) {
        const on = force === undefined ? !classes.has(name) : Boolean(force);
        if (on) classes.add(name);
        else classes.delete(name);
        return on;
      },
      add(name) { classes.add(name); },
      remove(name) { classes.delete(name); },
      contains(name) { return classes.has(name); },
    },
    setAttribute(name, val) { attrs.set(name, String(val)); },
    getAttribute(name) { return attrs.has(name) ? attrs.get(name) : null; },
    hasAttribute(name) { return attrs.has(name); },
    removeAttribute(name) { attrs.delete(name); },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) { listeners.get(type)?.delete(fn); },
    dispatch(type, event = {}) {
      const ev = {
        target: el,
        defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
        ...event,
      };
      for (const fn of listeners.get(type) || []) fn(ev);
      return ev;
    },
    focus() {
      el.focused = true;
      if (globalThis.document) {
        globalThis.document.activeElement = el;
      }
    },
    appendChild(child) {
      child.parentElement = el;
      child.parentNode = el;
      el.children.push(child);
      return child;
    },
    contains(other) {
      if (!other) return false;
      if (other === el) return true;
      return el.children.some((child) => child === other || child.contains?.(other));
    },
    closest() { return null; },
    replaceChildren(...nodes) {
      for (const node of nodes) {
        if (node && typeof node === 'object') {
          node.parentElement = el;
          node.parentNode = el;
        }
      }
      el.children = nodes;
    },
    getBoundingClientRect() {
      return { left: 0, top: 0, width: el.clientWidth, height: el.clientHeight };
    },
  };
  return el;
}

function makeMockSvg({ viewBox, fontSizes, boxes }) {
  const textEls = fontSizes.map((fs) => ({
    tagName: 'text',
    textContent: 'Node',
    getAttribute: (n) => (n === 'font-size' ? String(fs) : null),
    closest: () => null,
  }));
  const nodeEls = boxes.map((box) => ({
    tagName: 'rect',
    getAttribute: () => null,
    closest: () => null,
    getBBox: () => box,
  }));
  return {
    tagName: 'svg',
    getAttribute: (n) => (n === 'viewBox' ? viewBox : null),
    querySelectorAll(sel) {
      if (sel === 'text') return textEls;
      if (sel.includes('uml-node')) return nodeEls;
      return [];
    },
  };
}

test('PreviewViewportController preserves state across edits and syntax-error recovery, and reframes on example/page/reset', () => {
  const docListeners = new Map();
  const body = makeMockElement('BODY');
  const stageFactory = { nextSvg: null };

  const prevDocument = globalThis.document;
  const prevGetComputedStyle = globalThis.getComputedStyle;
  const prevRaf = globalThis.requestAnimationFrame;
  const prevCancelRaf = globalThis.cancelAnimationFrame;

  globalThis.document = {
    body,
    activeElement: null,
    createElement(tag) {
      const stage = makeMockElement(tag.toUpperCase());
      let markup = '';
      Object.defineProperty(stage, 'innerHTML', {
        get() { return markup; },
        set(v) {
          markup = v;
          stage._svg = stageFactory.nextSvg;
        },
      });
      stage.querySelector = () => stage._svg || null;
      stage.getBoundingClientRect = () => {
        const w = parseFloat(stage.style.width) || 0;
        const h = parseFloat(stage.style.height) || 0;
        const padLeft = 14;
        const left = w > host.clientWidth - 28
          ? padLeft - host.scrollLeft
          : (host.clientWidth - w) / 2;
        const top = h > host.clientHeight - 28
          ? padLeft - host.scrollTop
          : (host.clientHeight - h) / 2;
        return { left, top, width: w, height: h };
      };
      return stage;
    },
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, new Set());
      docListeners.get(type).add(fn);
    },
    removeEventListener(type, fn) { docListeners.get(type)?.delete(fn); },
  };
  globalThis.getComputedStyle = () => ({
    paddingLeft: '14px',
    paddingRight: '14px',
    paddingTop: '14px',
    paddingBottom: '14px',
  });
  globalThis.requestAnimationFrame = (fn) => { fn(); return 1; };
  globalThis.cancelAnimationFrame = () => {};

  const pane = makeMockElement('SECTION');
  const viewport = makeMockElement('DIV');
  const host = makeMockElement('DIV');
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

  const zoomInBtn = makeMockElement('BUTTON');
  const zoomOutBtn = makeMockElement('BUTTON');
  const fitBtn = makeMockElement('BUTTON');
  const actualBtn = makeMockElement('BUTTON');
  const resetBtn = makeMockElement('BUTTON');
  const expandBtn = makeMockElement('BUTTON');
  const readout = makeMockElement('OUTPUT');

  const controller = new PreviewViewportController({
    pane,
    viewport,
    host,
    zoomInBtn,
    zoomOutBtn,
    fitBtn,
    actualBtn,
    resetBtn,
    expandBtn,
    readout,
  });

  try {
    // 1. Initial mount of wide deployment/05 opens at readable 100% centered on Internet column
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 10, 11, 11, 13, 13, 18],
      boxes: [
        { x: 598, y: 142, width: 140, height: 44 },
        { x: 142, y: 910, width: 140, height: 44 },
      ],
    });
    assert.equal(controller.mountSvg('<svg/>'), true);
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(readout.textContent, '100%');
    assert.equal(host.scrollLeft, 503);
    assert.equal(host.scrollTop, 0);
    assert.equal(host.getAttribute('data-scroll-left'), 'true');
    assert.equal(host.getAttribute('data-scroll-right'), 'true');
    assert.equal(host.getAttribute('data-scroll-top'), 'false');
    assert.equal(host.getAttribute('data-scroll-bottom'), 'true');
    assert.equal(host.getAttribute('data-pannable'), 'true');

    // 2. Explicit Fit fits entire diagram with 0 scroll cues and aria-pressed="true"
    controller.setFit();
    assert.equal(controller.getState().mode, 'fit');
    assert.equal(fitBtn.getAttribute('aria-pressed'), 'true');
    assert.equal(actualBtn.getAttribute('aria-pressed'), 'false');
    assert.equal(host.scrollLeft, 0);
    assert.equal(host.scrollTop, 0);
    assert.equal(host.getAttribute('data-scroll-right'), 'false');
    assert.equal(host.getAttribute('data-pannable'), 'false');
    // Pressing zoomOut below 0.25 must be a no-op (never jump up to 0.25)
    const fitScale = controller.getState().scale;
    assert(fitScale < 0.25);
    controller.zoomOut();
    assert.equal(controller.getState().scale, fitScale);

    // 3. Explicit Actual size (100%) + Zoom in to 125% + keyboard pan
    controller.setActualSize();
    assert.equal(controller.getState().mode, 'actual');
    assert.equal(actualBtn.getAttribute('aria-pressed'), 'true');
    assert.equal(fitBtn.getAttribute('aria-pressed'), 'false');
    assert.equal(readout.textContent, '100%');

    controller.zoomIn();
    assert.equal(controller.getState().mode, 'custom');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(readout.textContent, '125%');

    pane.dispatch('keydown', { key: 'ArrowRight', target: host });
    pane.dispatch('keydown', { key: 'ArrowDown', shiftKey: true, target: host });
    const pannedState = controller.getState();
    assert(pannedState.scrollTop >= 160);

    // 4. Keyboard shortcuts ignored when targeting <select> or .cm-editor
    const selectTarget = { tagName: 'SELECT', closest: () => null };
    const evSelect = pane.dispatch('keydown', { key: 'f', target: selectTarget });
    assert.equal(evSelect.defaultPrevented, false);
    assert.equal(controller.getState().mode, 'custom');

    // 5. Live edit preserves mode, scale, scrollLeft, scrollTop
    controller.mountSvg('<svg/>');
    assert.deepEqual(
      {
        mode: controller.getState().mode,
        scale: controller.getState().scale,
        scrollLeft: controller.getState().scrollLeft,
        scrollTop: controller.getState().scrollTop,
      },
      {
        mode: pannedState.mode,
        scale: pannedState.scale,
        scrollLeft: pannedState.scrollLeft,
        scrollTop: pannedState.scrollTop,
      },
    );

    // 6. Transient syntax error disables zoom controls, clears cues, and preserves saved state on recovery
    controller.showPlaceholder('<div class="preview-placeholder">render error</div>');
    assert.equal(controller.getState().hasSvg, false);
    assert.equal(fitBtn.disabled, true);
    assert.equal(actualBtn.disabled, true);
    assert.equal(resetBtn.disabled, true);
    assert.equal(expandBtn.disabled, false);
    assert.equal(readout.textContent, '—');

    controller.mountSvg('<svg/>');
    assert.equal(controller.getState().hasSvg, true);
    assert.equal(controller.getState().mode, 'custom');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(controller.getState().scrollLeft, pannedState.scrollLeft);
    assert.equal(controller.getState().scrollTop, pannedState.scrollTop);
    assert.equal(readout.textContent, '125%');

    // 7. Reset view restores auto + top-content focal point
    controller.resetView();
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(host.scrollLeft, 503);
    assert.equal(host.scrollTop, 0);

    // 8. Example load (requestReframe) reframes onto new diagram's top content
    controller.setFit();
    assert.equal(controller.getState().mode, 'fit');
    controller.requestReframe();
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1245 1178',
      fontSizes: [10, 10, 10, 11, 13],
      boxes: [
        { x: 142, y: 222, width: 140, height: 44 },
        { x: 945, y: 222, width: 140, height: 44 },
      ],
    });
    controller.mountSvg('<svg/>');
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(host.scrollLeft, 126);
    assert.equal(host.scrollTop, 0);

    // 9. Expand + Escape exits full view and returns focus to #preview-expand-btn
    controller.toggleExpanded();
    assert.equal(controller.isExpanded(), true);
    assert.equal(pane.classList.contains('is-expanded'), true);
    assert.equal(body.classList.contains('has-expanded-preview'), true);
    assert.equal(expandBtn.textContent, 'Exit full view');
    assert.equal(expandBtn.getAttribute('aria-pressed'), 'true');

    expandBtn.focused = false;
    for (const fn of docListeners.get('keydown') || []) {
      fn({ key: 'Escape', defaultPrevented: false, preventDefault() {} });
    }
    assert.equal(controller.isExpanded(), false);
    assert.equal(pane.classList.contains('is-expanded'), false);
    assert.equal(body.classList.contains('has-expanded-preview'), false);
    assert.equal(expandBtn.textContent, 'Expand');
    assert.equal(expandBtn.focused, true);
  } finally {
    controller.destroy();
    globalThis.document = prevDocument;
    globalThis.getComputedStyle = prevGetComputedStyle;
    globalThis.requestAnimationFrame = prevRaf;
    globalThis.cancelAnimationFrame = prevCancelRaf;
  }
});

// ---------------------------------------------------------------------------
// Full Studio DOM tree mock for modal focus containment, keyboard isolation,
// reframe scroll reset, and canonical SVG immutability tests
// ---------------------------------------------------------------------------

function createStudioMockEnv({ initialPaneRole = null, initialPaneAriaModal = null } = {}) {
  const docListeners = new Map();
  const stageFactory = { nextSvg: null };

  const prevDocument = globalThis.document;
  const prevGetComputedStyle = globalThis.getComputedStyle;
  const prevRaf = globalThis.requestAnimationFrame;
  const prevCancelRaf = globalThis.cancelAnimationFrame;

  const html = makeMockElement('HTML');
  const head = makeMockElement('HEAD');
  const body = makeMockElement('BODY');
  html.appendChild(head);
  html.appendChild(body);

  // Outside top-level siblings of <main>
  const nav = makeMockElement('NAV');
  nav.id = 'site-nav';
  const navLink = makeMockElement('A');
  navLink.setAttribute('href', '/');
  nav.appendChild(navLink);

  const main = makeMockElement('MAIN');
  const container = makeMockElement('DIV');
  const h1 = makeMockElement('H1');
  const intro = makeMockElement('P');
  intro.setAttribute('aria-hidden', 'false');
  const introLink = makeMockElement('A');
  introLink.setAttribute('href', '/developer/renderer/');
  intro.appendChild(introLink);

  const editorShell = makeMockElement('DIV');
  const sourcePane = makeMockElement('SECTION');
  sourcePane.id = 'source-pane';
  const cmEditor = makeMockElement('DIV');
  cmEditor.classList.add('cm-editor');
  const cmContent = makeMockElement('DIV');
  cmContent.classList.add('cm-content');
  cmContent.isContentEditable = true;
  cmContent.setAttribute('contenteditable', 'true');
  cmContent.setAttribute('role', 'textbox');
  cmEditor.appendChild(cmContent);
  sourcePane.appendChild(cmEditor);

  const preInertSibling = makeMockElement('DIV');
  preInertSibling.id = 'pre-inert-sibling';
  preInertSibling.inert = true;
  preInertSibling.setAttribute('inert', '');
  preInertSibling.setAttribute('aria-hidden', 'true');

  // Preview pane mirroring site/templates/editor.html
  const pane = makeMockElement('SECTION');
  pane.id = 'preview-pane';
  pane.setAttribute('aria-labelledby', 'preview-title');
  pane.setAttribute('tabindex', '-1');
  if (initialPaneRole !== null) pane.setAttribute('role', initialPaneRole);
  if (initialPaneAriaModal !== null) pane.setAttribute('aria-modal', initialPaneAriaModal);

  const header = makeMockElement('HEADER');
  const heading = makeMockElement('DIV');
  const pagePicker = makeMockElement('SELECT');
  pagePicker.id = 'page-picker';
  pagePicker.hidden = true;
  pagePicker.setAttribute('hidden', '');
  heading.appendChild(pagePicker);

  const controls = makeMockElement('DIV');
  const frontendPicker = makeMockElement('SELECT');
  frontendPicker.id = 'frontend-picker';
  const renderBtn = makeMockElement('BUTTON');
  renderBtn.id = 'render-btn';
  const downloadBtn = makeMockElement('BUTTON');
  downloadBtn.id = 'download-btn';
  controls.appendChild(frontendPicker);
  controls.appendChild(renderBtn);
  controls.appendChild(downloadBtn);

  const sourceJumpLink = makeMockElement('A');
  sourceJumpLink.id = 'source-jump-link';
  sourceJumpLink.classList.add('source-jump');
  sourceJumpLink.setAttribute('href', '#source-pane');

  header.appendChild(heading);
  header.appendChild(controls);
  header.appendChild(sourceJumpLink);

  const toolbar = makeMockElement('DIV');
  toolbar.id = 'preview-viewport-bar';
  const zoomOutBtn = makeMockElement('BUTTON');
  zoomOutBtn.id = 'zoom-out-btn';
  const readout = makeMockElement('OUTPUT');
  readout.id = 'zoom-readout';
  const zoomInBtn = makeMockElement('BUTTON');
  zoomInBtn.id = 'zoom-in-btn';
  const fitBtn = makeMockElement('BUTTON');
  fitBtn.id = 'zoom-fit-btn';
  const actualBtn = makeMockElement('BUTTON');
  actualBtn.id = 'zoom-actual-btn';
  const resetBtn = makeMockElement('BUTTON');
  resetBtn.id = 'preview-reset-btn';
  const expandBtn = makeMockElement('BUTTON');
  expandBtn.id = 'preview-expand-btn';

  toolbar.appendChild(zoomOutBtn);
  toolbar.appendChild(readout);
  toolbar.appendChild(zoomInBtn);
  toolbar.appendChild(fitBtn);
  toolbar.appendChild(actualBtn);
  toolbar.appendChild(resetBtn);
  toolbar.appendChild(expandBtn);

  const viewport = makeMockElement('DIV');
  viewport.id = 'preview-viewport';
  const host = makeMockElement('DIV');
  host.id = 'preview-host';
  host.setAttribute('tabindex', '0');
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
  viewport.appendChild(host);

  const statusBar = makeMockElement('DIV');
  statusBar.id = 'preview-status';

  pane.appendChild(header);
  pane.appendChild(toolbar);
  pane.appendChild(viewport);
  pane.appendChild(statusBar);

  editorShell.appendChild(sourcePane);
  editorShell.appendChild(preInertSibling);
  editorShell.appendChild(pane);

  container.appendChild(h1);
  container.appendChild(intro);
  container.appendChild(editorShell);
  main.appendChild(container);

  const footer = makeMockElement('FOOTER');
  footer.id = 'site-footer';
  const footerLink = makeMockElement('A');
  footerLink.setAttribute('href', 'https://github.com/alliecatowo/puml');
  footer.appendChild(footerLink);

  const scriptEl = makeMockElement('SCRIPT');
  const styleEl = makeMockElement('STYLE');
  const templateEl = makeMockElement('TEMPLATE');

  body.appendChild(nav);
  body.appendChild(main);
  body.appendChild(footer);
  body.appendChild(scriptEl);
  body.appendChild(styleEl);
  body.appendChild(templateEl);

  globalThis.document = {
    documentElement: html,
    body,
    activeElement: body,
    createElement(tag) {
      const stage = makeMockElement(tag.toUpperCase());
      let markup = '';
      Object.defineProperty(stage, 'innerHTML', {
        get() { return markup; },
        set(v) {
          markup = v;
          stage._svg = stageFactory.nextSvg;
        },
      });
      stage.querySelector = () => stage._svg || null;
      stage.getBoundingClientRect = () => {
        const w = parseFloat(stage.style.width) || 0;
        const h = parseFloat(stage.style.height) || 0;
        const padLeft = 14;
        const left = w > host.clientWidth - 28
          ? padLeft - host.scrollLeft
          : (host.clientWidth - w) / 2;
        const top = h > host.clientHeight - 28
          ? padLeft - host.scrollTop
          : (host.clientHeight - h) / 2;
        return { left, top, width: w, height: h };
      };
      return stage;
    },
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, new Set());
      docListeners.get(type).add(fn);
    },
    removeEventListener(type, fn) { docListeners.get(type)?.delete(fn); },
    dispatch(type, event = {}) {
      const ev = {
        target: globalThis.document.activeElement || body,
        defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
        ...event,
      };
      for (const fn of docListeners.get(type) || []) fn(ev);
      return ev;
    },
  };

  globalThis.getComputedStyle = (el) => {
    // Mirror CSS rule: #preview-pane.is-expanded > header > .source-jump { display: none; }
    const hiddenByExpandedCss = el === sourceJumpLink && pane.classList.contains('is-expanded');
    return {
      paddingLeft: '14px',
      paddingRight: '14px',
      paddingTop: '14px',
      paddingBottom: '14px',
      display: hiddenByExpandedCss ? 'none' : (el?.style?.display || 'block'),
      visibility: el?.style?.visibility || 'visible',
    };
  };
  globalThis.requestAnimationFrame = (fn) => { fn(); return 1; };
  globalThis.cancelAnimationFrame = () => {};

  const controller = new PreviewViewportController({
    pane,
    viewport,
    host,
    zoomInBtn,
    zoomOutBtn,
    fitBtn,
    actualBtn,
    resetBtn,
    expandBtn,
    readout,
  });

  function dispatchKey(key, opts = {}) {
    const target = opts.target ?? globalThis.document.activeElement ?? body;
    const ev = {
      key,
      shiftKey: false,
      ctrlKey: false,
      metaKey: false,
      altKey: false,
      isComposing: false,
      target,
      defaultPrevented: false,
      preventDefault() {
        this.defaultPrevented = true;
        ev.defaultPrevented = true;
      },
      ...opts,
    };
    if (pane.contains(target)) {
      const paneEv = pane.dispatch('keydown', ev);
      if (paneEv.defaultPrevented) ev.defaultPrevented = true;
    }
    const docEv = globalThis.document.dispatch('keydown', ev);
    if (docEv.defaultPrevented) ev.defaultPrevented = true;
    return ev;
  }

  function cleanup() {
    controller.destroy();
    globalThis.document = prevDocument;
    globalThis.getComputedStyle = prevGetComputedStyle;
    globalThis.requestAnimationFrame = prevRaf;
    globalThis.cancelAnimationFrame = prevCancelRaf;
  }

  return {
    controller,
    stageFactory,
    dispatchKey,
    cleanup,
    elements: {
      html, head, body, nav, navLink, main, container, h1, intro, introLink,
      editorShell, sourcePane, cmEditor, cmContent, preInertSibling,
      pane, header, pagePicker, frontendPicker, renderBtn, downloadBtn,
      sourceJumpLink, toolbar, zoomOutBtn, readout, zoomInBtn, fitBtn,
      actualBtn, resetBtn, expandBtn, viewport, host, statusBar,
      footer, footerLink, scriptEl, styleEl, templateEl,
    },
  };
}

test('expanded mode sets inert + aria-hidden on outside siblings and role=dialog/aria-modal on pane, restoring exact prior state on collapse and destroy', () => {
  for (const priorAttrs of [
    { initialPaneRole: null, initialPaneAriaModal: null },
    { initialPaneRole: 'region', initialPaneAriaModal: 'false' },
  ]) {
    const env = createStudioMockEnv(priorAttrs);
    const { controller, elements } = env;
    const {
      body, nav, main, container, h1, intro, editorShell, sourcePane,
      preInertSibling, pane, expandBtn, footer, scriptEl, styleEl, templateEl,
      cmContent,
    } = elements;

    try {
      // Focus begins outside #preview-pane (e.g. WebKit click or CodeMirror focus)
      cmContent.focus();
      assert.equal(globalThis.document.activeElement, cmContent);

      // 1. Expand -> outside siblings become inert + aria-hidden, pane becomes modal dialog
      controller.setExpanded(true);
      assert.equal(controller.isExpanded(), true);
      assert.equal(pane.classList.contains('is-expanded'), true);
      assert.equal(body.classList.contains('has-expanded-preview'), true);
      assert.equal(pane.getAttribute('role'), 'dialog');
      assert.equal(pane.getAttribute('aria-modal'), 'true');
      assert.equal(globalThis.document.activeElement, expandBtn, 'focus moves cleanly into expanded preview');

      // Every sibling along the ancestor path to document.body is inert + aria-hidden="true"
      for (const outside of [sourcePane, preInertSibling, h1, intro, nav, footer]) {
        assert.equal(outside.inert, true, `${outside.id || outside.tagName} must be inert while expanded`);
        assert.equal(outside.getAttribute('aria-hidden'), 'true', `${outside.id || outside.tagName} must be aria-hidden while expanded`);
      }

      // Ancestors on the path and #preview-pane itself must NOT be inert or aria-hidden
      for (const pathNode of [pane, editorShell, container, main, body]) {
        assert.equal(pathNode.inert, false, `${pathNode.id || pathNode.tagName} ancestor must remain non-inert`);
        assert.equal(pathNode.getAttribute('aria-hidden'), null, `${pathNode.id || pathNode.tagName} ancestor must not be aria-hidden`);
      }

      // <script>, <style>, <template> siblings must never be touched
      for (const skipped of [scriptEl, styleEl, templateEl]) {
        assert.equal(skipped.inert, false, `${skipped.tagName} must not be marked inert`);
        assert.equal(skipped.getAttribute('aria-hidden'), null, `${skipped.tagName} must not get aria-hidden`);
      }

      // 2. Collapse via setExpanded(false) -> exact prior attributes and focus restored
      expandBtn.focused = false;
      body.focus();
      controller.setExpanded(false);
      assert.equal(controller.isExpanded(), false);
      assert.equal(pane.classList.contains('is-expanded'), false);
      assert.equal(body.classList.contains('has-expanded-preview'), false);
      assert.equal(pane.getAttribute('role'), priorAttrs.initialPaneRole);
      assert.equal(pane.getAttribute('aria-modal'), priorAttrs.initialPaneAriaModal);
      assert.equal(globalThis.document.activeElement, expandBtn);
      assert.equal(expandBtn.focused, true);

      for (const restoredClean of [sourcePane, h1, nav, footer]) {
        assert.equal(restoredClean.inert, false);
        assert.equal(restoredClean.getAttribute('inert'), null);
        assert.equal(restoredClean.getAttribute('aria-hidden'), null);
      }
      // Exact pre-existing aria-hidden="false" preserved
      assert.equal(intro.inert, false);
      assert.equal(intro.getAttribute('aria-hidden'), 'false');
      // Exact pre-existing inert=true and aria-hidden="true" preserved
      assert.equal(preInertSibling.inert, true);
      assert.equal(preInertSibling.getAttribute('inert'), '');
      assert.equal(preInertSibling.getAttribute('aria-hidden'), 'true');

      // 3. setExpanded(false, { restoreFocus: false }) restores attributes without stealing focus
      controller.setExpanded(true);
      expandBtn.focused = false;
      body.focus();
      controller.setExpanded(false, { restoreFocus: false });
      assert.equal(pane.getAttribute('role'), priorAttrs.initialPaneRole);
      assert.equal(sourcePane.inert, false);
      assert.equal(expandBtn.focused, false);

      // 4. Re-expand and call destroy() directly -> exact restoration + focus returned to #preview-expand-btn
      controller.setExpanded(true);
      assert.equal(sourcePane.inert, true);
      assert.equal(pane.getAttribute('role'), 'dialog');
      expandBtn.focused = false;
      body.focus();
      controller.destroy();

      assert.equal(controller.isExpanded(), false);
      assert.equal(pane.classList.contains('is-expanded'), false);
      assert.equal(body.classList.contains('has-expanded-preview'), false);
      assert.equal(pane.getAttribute('role'), priorAttrs.initialPaneRole);
      assert.equal(pane.getAttribute('aria-modal'), priorAttrs.initialPaneAriaModal);
      assert.equal(sourcePane.inert, false);
      assert.equal(sourcePane.getAttribute('aria-hidden'), null);
      assert.equal(intro.getAttribute('aria-hidden'), 'false');
      assert.equal(preInertSibling.inert, true);
      assert.equal(preInertSibling.getAttribute('aria-hidden'), 'true');
      assert.equal(nav.inert, false);
      assert.equal(footer.inert, false);
      assert.equal(expandBtn.focused, true);
      assert.equal(globalThis.document.activeElement, expandBtn);

      // Second destroy() is a safe idempotent no-op
      controller.destroy();
    } finally {
      env.cleanup();
    }
  }
});

test('Tab and Shift+Tab wrap strictly inside #preview-pane while expanded, and Escape collapses and restores focus', () => {
  const env = createStudioMockEnv();
  const { controller, stageFactory, dispatchKey, elements } = env;
  const {
    body, pane, pagePicker, frontendPicker, renderBtn, downloadBtn,
    sourceJumpLink, zoomOutBtn, zoomInBtn, fitBtn, actualBtn, resetBtn,
    expandBtn, host, nav, footer, sourcePane,
  } = elements;

  try {
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 11, 13],
      boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg viewBox="0 0 1660 1520"/>');

    // When NOT expanded, Tab is never intercepted
    host.focus();
    const unexpandedTab = dispatchKey('Tab');
    assert.equal(unexpandedTab.defaultPrevented, false);

    // Expand preview
    expandBtn.focus();
    controller.setExpanded(true);

    // Visible enabled focusables exclude hidden #page-picker and display:none #source-jump-link
    const expectedOrder = [
      frontendPicker,
      renderBtn,
      downloadBtn,
      zoomOutBtn,
      zoomInBtn,
      fitBtn,
      actualBtn,
      resetBtn,
      expandBtn,
      host,
    ];
    assert.deepEqual(getFocusableElements(pane), expectedOrder);
    assert.equal(getFocusableElements(pane).includes(sourceJumpLink), false);
    assert.equal(getFocusableElements(pane).includes(pagePicker), false);

    // 25 forward Tab presses stay 100% inside #preview-pane and wrap host -> frontendPicker
    const visitedForward = [];
    for (let i = 0; i < 25; i++) {
      const ev = dispatchKey('Tab');
      assert.equal(ev.defaultPrevented, true, `Tab #${i + 1} must be managed while expanded`);
      const active = globalThis.document.activeElement;
      assert.equal(pane.contains(active), true, `Tab #${i + 1} must stay inside #preview-pane`);
      assert.notEqual(active, sourceJumpLink);
      assert.notEqual(active, pagePicker);
      assert.equal(nav.contains(active), false);
      assert.equal(footer.contains(active), false);
      assert.equal(sourcePane.contains(active), false);
      visitedForward.push(active);
    }
    assert.equal(visitedForward[0], host, 'Tab from expandBtn advances to host');
    assert.equal(visitedForward[1], frontendPicker, 'Tab from last control wraps to first control');
    assert.equal(visitedForward[2], renderBtn);

    // Shift+Tab from first control (#frontend-picker, a <select>!) wraps cleanly to last (#preview-host)
    frontendPicker.focus();
    const wrapBack = dispatchKey('Tab', { shiftKey: true });
    assert.equal(wrapBack.defaultPrevented, true);
    assert.equal(globalThis.document.activeElement, host);

    // Reverse full cycle through all controls
    for (let i = expectedOrder.length - 2; i >= 0; i--) {
      const ev = dispatchKey('Tab', { shiftKey: true });
      assert.equal(ev.defaultPrevented, true);
      assert.equal(globalThis.document.activeElement, expectedOrder[i]);
    }

    // WebKit Option+Tab / Option+Shift+Tab also wrap cleanly; Ctrl+Tab / Meta+Tab are never intercepted
    host.focus();
    const webkitTab = dispatchKey('Tab', { altKey: true });
    assert.equal(webkitTab.defaultPrevented, true);
    assert.equal(globalThis.document.activeElement, frontendPicker);

    const webkitBack = dispatchKey('Tab', { altKey: true, shiftKey: true });
    assert.equal(webkitBack.defaultPrevented, true);
    assert.equal(globalThis.document.activeElement, host);

    const ctrlTab = dispatchKey('Tab', { ctrlKey: true });
    assert.equal(ctrlTab.defaultPrevented, false);
    const metaTab = dispatchKey('Tab', { metaKey: true });
    assert.equal(metaTab.defaultPrevented, false);

    // Multi-page picker becoming visible enters Tab order as the new first control
    pagePicker.hidden = false;
    pagePicker.removeAttribute('hidden');
    host.focus();
    dispatchKey('Tab');
    assert.equal(globalThis.document.activeElement, pagePicker);
    dispatchKey('Tab', { shiftKey: true });
    assert.equal(globalThis.document.activeElement, host);
    pagePicker.hidden = true;
    pagePicker.setAttribute('hidden', '');

    // Disabled controls are dynamically skipped (e.g. error placeholder disables zoom/fit/reset)
    downloadBtn.disabled = true;
    controller.showPlaceholder('<div class="preview-placeholder">error</div>');
    const errorOrder = [frontendPicker, renderBtn, expandBtn, host];
    assert.deepEqual(getFocusableElements(pane), errorOrder);
    renderBtn.focus();
    dispatchKey('Tab');
    assert.equal(globalThis.document.activeElement, expandBtn);

    // Focus landing on document.body or pane enters first/last focusable cleanly
    body.focus();
    dispatchKey('Tab', { target: body });
    assert.equal(globalThis.document.activeElement, frontendPicker);
    body.focus();
    dispatchKey('Tab', { shiftKey: true, target: body });
    assert.equal(globalThis.document.activeElement, host);

    // Defensive focusin redirect if focus somehow escapes outside #preview-pane
    globalThis.document.activeElement = nav;
    globalThis.document.dispatch('focusin', { target: nav });
    assert.equal(pane.contains(globalThis.document.activeElement), true);

    // Escape collapses expanded preview, restores inert/role/aria-modal, and focuses #preview-expand-btn
    host.focus();
    expandBtn.focused = false;
    const esc = dispatchKey('Escape');
    assert.equal(esc.defaultPrevented, true);
    assert.equal(controller.isExpanded(), false);
    assert.equal(pane.getAttribute('role'), null);
    assert.equal(pane.getAttribute('aria-modal'), null);
    assert.equal(sourcePane.inert, false);
    assert.equal(nav.inert, false);
    assert.equal(footer.inert, false);
    assert.equal(globalThis.document.activeElement, expandBtn);
    assert.equal(expandBtn.focused, true);
  } finally {
    env.cleanup();
  }
});

test('keyboard shortcuts ignore editable inputs, CodeMirror, contenteditable, select, IME composition, and Ctrl/Meta/Alt combos', () => {
  // Pure predicate checks
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'INPUT' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'TEXTAREA' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'SELECT' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'OPTION' }), true);
  assert.equal(shouldIgnoreKeyboardTarget({ tagName: 'DIV', isContentEditable: true }), true);
  assert.equal(
    shouldIgnoreKeyboardTarget({ tagName: 'DIV', getAttribute: (n) => (n === 'contenteditable' ? '' : null) }),
    true,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({ tagName: 'DIV', getAttribute: (n) => (n === 'contenteditable' ? 'plaintext-only' : null) }),
    true,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({ tagName: 'DIV', getAttribute: (n) => (n === 'contenteditable' ? 'false' : null) }),
    false,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({ tagName: 'DIV', classList: { contains: (c) => c === 'cm-content' } }),
    true,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({
      nodeType: 3,
      parentElement: { tagName: 'DIV', closest: (sel) => sel.includes('.cm-content') },
    }),
    true,
  );
  assert.equal(
    shouldIgnoreKeyboardTarget({ tagName: 'DIV', getAttribute: (n) => (n === 'role' ? 'textbox' : null) }),
    true,
  );

  const env = createStudioMockEnv();
  const { controller, stageFactory, dispatchKey, elements } = env;
  const { host, pane, frontendPicker, cmContent } = elements;

  try {
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 11, 13],
      boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg viewBox="0 0 1660 1520"/>');
    controller.setActualSize();
    controller.zoomIn(); // 125%, custom mode
    host.scrollLeft = 220;
    host.scrollTop = 180;
    controller.setExpanded(true);

    const baseline = controller.getState();

    const inputEl = makeMockElement('INPUT');
    const textareaEl = makeMockElement('TEXTAREA');
    const editableEl = makeMockElement('DIV');
    editableEl.setAttribute('contenteditable', 'plaintext-only');
    const cmLineText = { nodeType: 3, parentElement: cmContent };
    const editableTargets = [inputEl, textareaEl, frontendPicker, cmContent, editableEl, cmLineText];
    const shortcutKeys = [
      '+', '=', '-', '_', 'f', 'F', '1', '0', 'Home', 'Escape',
      'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown',
    ];

    for (const target of editableTargets) {
      for (const key of shortcutKeys) {
        // Escape on a <select> intentionally dismisses expanded preview (covered separately below)
        if (key === 'Escape' && target === frontendPicker) continue;
        const paneEv = pane.dispatch('keydown', { key, target });
        assert.equal(paneEv.defaultPrevented, false, `pane keydown "${key}" must ignore ${target.tagName || 'text'}`);
        const docEv = globalThis.document.dispatch('keydown', { key, target });
        assert.equal(docEv.defaultPrevented, false, `document keydown "${key}" must ignore ${target.tagName || 'text'}`);
      }
    }
    assert.deepEqual(controller.getState(), baseline, 'editable targets must not mutate viewport state');

    // Modifier combos (Ctrl / Meta / Alt) and IME composition must never be intercepted
    for (const mod of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }, { isComposing: true }]) {
      for (const key of shortcutKeys) {
        const ev = dispatchKey(key, { target: host, ...mod });
        assert.equal(ev.defaultPrevented, false, `modified key "${key}" (${JSON.stringify(mod)}) must not be intercepted`);
      }
    }
    assert.deepEqual(controller.getState(), baseline, 'modifier combos must not mutate viewport state');

    // Positive check: unmodified shortcuts on #preview-host still work
    assert.equal(dispatchKey('f', { target: host }).defaultPrevented, true);
    assert.equal(controller.getState().mode, 'fit');
    assert.equal(dispatchKey('1', { target: host }).defaultPrevented, true);
    assert.equal(controller.getState().mode, 'actual');
    assert.equal(dispatchKey('=', { target: host }).defaultPrevented, true);
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(dispatchKey('_', { target: host }).defaultPrevented, true);
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(dispatchKey('0', { target: host }).defaultPrevented, true);
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(dispatchKey('Escape', { target: host }).defaultPrevented, true);
    assert.equal(controller.isExpanded(), false);
  } finally {
    env.cleanup();
  }
});

test('Escape from a focused <select> inside expanded preview collapses it and restores focus (#1681)', () => {
  // Predicate: non-text form controls allow Escape dismissal; text entry never does
  assert.equal(allowsExpandedEscapeTarget(null), false);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'SELECT' }), true);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'select' }), true);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'OPTION' }), true);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'INPUT', type: 'checkbox' }), true);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'INPUT', getAttribute: (n) => (n === 'type' ? 'Range' : null) }), true);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'INPUT' }), false);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'INPUT', type: 'text' }), false);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'INPUT', type: 'search' }), false);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'TEXTAREA' }), false);
  assert.equal(allowsExpandedEscapeTarget({ tagName: 'DIV', isContentEditable: true }), false);
  assert.equal(allowsExpandedEscapeTarget({ nodeType: 3, parentElement: { tagName: 'SELECT' } }), true);

  for (const pickerName of ['frontendPicker', 'pagePicker']) {
    for (const via of ['pane', 'document']) {
      const env = createStudioMockEnv();
      const { controller, stageFactory, dispatchKey, elements } = env;
      const { pane, expandBtn, sourcePane, nav, footer } = elements;
      const picker = elements[pickerName];
      try {
        stageFactory.nextSvg = makeMockSvg({
          viewBox: '0 0 1660 1520',
          fontSizes: [10, 11, 13],
          boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
        });
        controller.mountSvg('<svg viewBox="0 0 1660 1520"/>');
        picker.hidden = false;
        picker.removeAttribute('hidden');
        expandBtn.focus();
        controller.setExpanded(true);
        picker.value = pickerName === 'frontendPicker' ? 'mermaid' : '2';
        const valueBefore = picker.value;

        picker.focus();
        expandBtn.focused = false;
        const ev = via === 'pane'
          ? dispatchKey('Escape', { target: picker })
          : globalThis.document.dispatch('keydown', { key: 'Escape', target: picker });

        const label = `${pickerName} via ${via}`;
        assert.equal(ev.defaultPrevented, true, `${label}: Escape must be handled`);
        assert.equal(controller.isExpanded(), false, `${label}: Escape must collapse expanded preview`);
        assert.equal(pane.getAttribute('aria-modal'), null, `${label}: aria-modal cleared`);
        assert.equal(sourcePane.inert, false, `${label}: source pane no longer inert`);
        assert.equal(nav.inert, false, `${label}: nav no longer inert`);
        assert.equal(footer.inert, false, `${label}: footer no longer inert`);
        assert.equal(globalThis.document.activeElement, expandBtn, `${label}: focus returns to Expand`);
        assert.equal(expandBtn.focused, true, `${label}: Expand button focused`);
        assert.equal(picker.value, valueBefore, `${label}: picker selection is preserved`);

        // Once collapsed, Escape on the select is left alone (native behaviour preserved)
        picker.focus();
        const after = dispatchKey('Escape', { target: picker });
        assert.equal(after.defaultPrevented, false, `${label}: collapsed Escape on select is not intercepted`);
      } finally {
        env.cleanup();
      }
    }
  }

  // Modifier/IME Escape on a select is still never intercepted while expanded
  const env = createStudioMockEnv();
  const { controller, dispatchKey, elements } = env;
  try {
    controller.setExpanded(true);
    for (const mod of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }, { isComposing: true }]) {
      const ev = dispatchKey('Escape', { target: elements.frontendPicker, ...mod });
      assert.equal(ev.defaultPrevented, false, `modified Escape ${JSON.stringify(mod)} must not be intercepted`);
      assert.equal(controller.isExpanded(), true);
    }
  } finally {
    env.cleanup();
  }
});

test('requestReframe clears stale scroll across new diagram mounts while normal edits and error recovery preserve zoom/scroll', () => {
  const env = createStudioMockEnv();
  const { controller, stageFactory, elements } = env;
  const { host } = elements;

  try {
    // 1. Mount wide Diagram 1, zoom to 125%, and pan deeply
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 11, 13],
      boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg id="wide-1"/>');
    controller.setActualSize();
    controller.zoomIn();
    host.scrollLeft = 620;
    host.scrollTop = 380;
    host.dispatch('scroll');
    const saved = controller.getState();
    assert.equal(saved.mode, 'custom');
    assert.equal(saved.scale, 1.25);
    assert.equal(saved.scrollLeft, 620);
    assert.equal(saved.scrollTop, 380);

    // 2. Normal incremental edit preserves zoom and scroll
    controller.mountSvg('<svg id="wide-1-edit"/>');
    assert.equal(controller.getState().mode, 'custom');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(host.scrollLeft, 620);
    assert.equal(host.scrollTop, 380);

    // 3. Transient syntax error -> recovery without requestReframe preserves zoom and scroll
    controller.showPlaceholder('<div class="preview-placeholder">syntax error</div>');
    assert.equal(host.scrollLeft, 0);
    assert.equal(host.scrollTop, 0);
    controller.mountSvg('<svg id="wide-1-recovered"/>');
    assert.equal(controller.getState().mode, 'custom');
    assert.equal(controller.getState().scale, 1.25);
    assert.equal(host.scrollLeft, 620);
    assert.equal(host.scrollTop, 380);

    // 4. requestReframe() before pasting a small diagram clears stale scroll — even across
    //    a trailing scroll event, an intermediate placeholder, and an invalid mount!
    controller.requestReframe();
    host.scrollLeft = 700;
    host.scrollTop = 440;
    host.dispatch('scroll'); // trailing scroll from outgoing diagram must not pollute next mount
    controller.showPlaceholder('<div class="preview-placeholder">transient paste error</div>');
    stageFactory.nextSvg = null;
    assert.equal(controller.mountSvg('<div>no svg yet</div>'), false);

    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 232 172',
      fontSizes: [12, 12],
      boxes: [{ x: 16, y: 16, width: 80, height: 32 }],
    });
    assert.equal(controller.mountSvg('<svg id="small-pasted"/>'), true);
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(host.scrollLeft, 0);
    assert.equal(host.scrollTop, 0);
    assert.equal(controller.getState().scrollLeft, 0);
    assert.equal(controller.getState().scrollTop, 0);

    // 5. requestReframe() before mounting a metricless SVG also clears stale scroll
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 11, 13],
      boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg id="wide-again"/>', { reframe: true });
    controller.zoomIn();
    host.scrollLeft = 540;
    host.scrollTop = 310;
    host.dispatch('scroll');

    controller.requestReframe();
    stageFactory.nextSvg = {
      tagName: 'svg',
      getAttribute: () => null,
      querySelectorAll: () => [],
    };
    assert.equal(controller.mountSvg('<svg id="metricless"/>'), true);
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(controller.getState().scale, 1.0);
    assert.equal(host.scrollLeft, 0);
    assert.equal(host.scrollTop, 0);
    assert.equal(controller.getState().scrollLeft, 0);
    assert.equal(controller.getState().scrollTop, 0);

    // 6. requestReframe() before mounting a new wide diagram resets scrollTop=0 and frames top content
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1660 1520',
      fontSizes: [10, 11, 13],
      boxes: [{ x: 598, y: 142, width: 140, height: 44 }],
    });
    controller.mountSvg('<svg id="wide-before-d06"/>', { reframe: true });
    host.scrollLeft = 750;
    host.scrollTop = 490;
    host.dispatch('scroll');

    controller.requestReframe();
    stageFactory.nextSvg = makeMockSvg({
      viewBox: '0 0 1245 1178',
      fontSizes: [10, 10, 11, 13],
      boxes: [
        { x: 142, y: 222, width: 140, height: 44 },
        { x: 945, y: 222, width: 140, height: 44 },
      ],
    });
    controller.mountSvg('<svg id="wide-d06"/>');
    assert.equal(controller.getState().mode, 'auto');
    assert.equal(host.scrollLeft, 126);
    assert.equal(host.scrollTop, 0);
  } finally {
    env.cleanup();
  }
});

test('canonical SVG markup and mounted <svg> DOM stay byte-identical and unmutated across Fit, 100%, 125%, pan, and Expand transitions', async () => {
  const canonicalSvg = await readFile(
    resolve(repoRoot, 'docs/examples/deployment/05_three_tier_cloud_onprem.svg'),
    'utf8',
  );
  const vbMatch = canonicalSvg.match(/viewBox="([^"]+)"/);
  assert(vbMatch, 'fixture SVG must include viewBox');

  const env = createStudioMockEnv();
  const { controller, stageFactory, dispatchKey, elements } = env;
  const { host, readout } = elements;

  let svgMutations = 0;
  const recordMutation = () => { svgMutations++; };

  const immutableText = {
    tagName: 'text',
    textContent: 'CDN',
    getAttribute: (n) => (n === 'font-size' ? '11' : null),
    setAttribute: recordMutation,
    removeAttribute: recordMutation,
    closest: () => null,
  };
  const immutableNode = {
    tagName: 'rect',
    getAttribute: () => null,
    setAttribute: recordMutation,
    removeAttribute: recordMutation,
    closest: () => null,
    getBBox: () => ({ x: 598, y: 142, width: 140, height: 44 }),
  };
  const immutableSvg = {
    tagName: 'svg',
    getAttribute: (n) => (n === 'viewBox' ? vbMatch[1] : null),
    setAttribute: recordMutation,
    removeAttribute: recordMutation,
    style: new Proxy({}, {
      set() {
        svgMutations++;
        return true;
      },
    }),
    querySelectorAll(sel) {
      if (sel === 'text') return [immutableText];
      if (sel.includes('uml-node')) return [immutableNode];
      return [];
    },
  };

  try {
    stageFactory.nextSvg = immutableSvg;
    assert.equal(controller.mountSvg(canonicalSvg), true);
    assert.equal(controller.stage.innerHTML, canonicalSvg);

    // Transition 1: Fit
    controller.setFit();
    assert.equal(controller.getState().mode, 'fit');
    assert.equal(controller.stage.innerHTML, canonicalSvg);
    assert.equal(svgMutations, 0);

    // Transition 2: 100% -> 125% + keyboard pan
    controller.setActualSize();
    assert.equal(readout.textContent, '100%');
    controller.zoomIn();
    assert.equal(readout.textContent, '125%');
    host.focus();
    dispatchKey('ArrowRight', { target: host });
    dispatchKey('ArrowDown', { shiftKey: true, target: host });
    assert.equal(controller.stage.innerHTML, canonicalSvg);
    assert.equal(svgMutations, 0);

    // Transition 3: Expand to larger fullscreen viewport and back
    host.clientWidth = 1440;
    host.clientHeight = 900;
    controller.setExpanded(true);
    assert.equal(controller.isExpanded(), true);
    assert.equal(controller.stage.innerHTML, canonicalSvg);
    assert.equal(svgMutations, 0);

    controller.setFit();
    assert.equal(controller.stage.innerHTML, canonicalSvg);
    assert.equal(svgMutations, 0);

    host.clientWidth = 358;
    host.clientHeight = 506;
    controller.setExpanded(false);
    assert.equal(controller.isExpanded(), false);
    controller.resetView();
    assert.equal(controller.stage.innerHTML, canonicalSvg);
    assert.equal(svgMutations, 0, 'viewport transitions must never mutate canonical <svg> DOM or export string');
  } finally {
    env.cleanup();
  }
});
