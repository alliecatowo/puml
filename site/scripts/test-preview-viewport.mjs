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
    title: '',
    style: {},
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
    focus() { el.focused = true; },
    contains(other) { return other === el || el.children.includes(other); },
    closest() { return null; },
    replaceChildren(...nodes) { el.children = nodes; },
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
