// Preview viewport controller and pure scale/framing math for Studio.
// Keeps wide SVGs readable by default while supporting explicit Fit, Actual
// size (100%), step zoom, pinch/wheel zoom, mouse drag-to-pan, keyboard
// navigation, full-viewport inspection, and viewport persistence across edits.

export const ZOOM_STEPS = Object.freeze([
  0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0,
]);

export const MIN_FIT_SCALE = 0.05;
export const MAX_ZOOM_SCALE = 4.0;
export const DEFAULT_REF_FONT_PX = 12;
export const MIN_REF_FONT_PX = 10;
export const MAX_REF_FONT_PX = 14;
export const READABLE_TARGET_PX = 11;
export const TOP_BAND_HEIGHT = 180;
export const LEFT_ALIGN_MARGIN = 16;
export const KEYBOARD_PAN_STEP = 48;
export const KEYBOARD_PAN_STEP_LARGE = 160;

const STEP_EPSILON = 0.005;
const SCROLL_EDGE_EPSILON = 2;

const LENGTH_UNITS_PX = Object.freeze({
  '': 1,
  px: 1,
  pt: 96 / 72,
  pc: 16,
  in: 96,
  cm: 96 / 2.54,
  mm: 96 / 25.4,
});

/**
 * Parse a positive absolute SVG length (unitless, px, pt, pc, in, cm, mm) into
 * CSS pixels. Relative lengths such as `%`, `em`, or `rem` return `null`.
 */
export function parseSvgLengthPx(raw) {
  if (raw === null || raw === undefined) return null;
  if (typeof raw === 'number') {
    return Number.isFinite(raw) && raw > 0 ? raw : null;
  }
  const str = String(raw).trim();
  if (!str) return null;
  const match = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*(px|pt|pc|in|cm|mm)?$/i.exec(str);
  if (!match) return null;
  const value = Number(match[1]);
  const factor = LENGTH_UNITS_PX[(match[2] || '').toLowerCase()];
  if (!Number.isFinite(value) || !factor) return null;
  const px = value * factor;
  return Number.isFinite(px) && px > 0 ? px : null;
}

/**
 * Parse an SVG `viewBox` string into `{ minX, minY, width, height }`.
 */
export function parseViewBox(raw) {
  if (!raw || typeof raw !== 'string') return null;
  const parts = raw.trim().split(/[\s,]+/);
  if (parts.length !== 4) return null;
  const [minX, minY, width, height] = parts.map(Number);
  if (
    !Number.isFinite(minX) ||
    !Number.isFinite(minY) ||
    !Number.isFinite(width) ||
    !Number.isFinite(height) ||
    width <= 0 ||
    height <= 0
  ) {
    return null;
  }
  return { minX, minY, width, height };
}

/**
 * Parse intrinsic SVG dimensions without mutating the element.
 * Prefers `viewBox`, falls back to `width`/`height` attributes, then `getBBox`.
 * Accepts either a DOM SVG element or a plain `{ viewBox, width, height }` object.
 */
export function parseIntrinsicSvgSize(svgOrAttrs) {
  if (!svgOrAttrs) return null;
  const isDom = typeof svgOrAttrs.getAttribute === 'function';
  const viewBoxRaw = isDom ? svgOrAttrs.getAttribute('viewBox') : svgOrAttrs.viewBox;
  const vb = parseViewBox(viewBoxRaw);
  if (vb) return vb;

  const widthRaw = isDom ? svgOrAttrs.getAttribute('width') : svgOrAttrs.width;
  const heightRaw = isDom ? svgOrAttrs.getAttribute('height') : svgOrAttrs.height;
  const width = parseSvgLengthPx(widthRaw);
  const height = parseSvgLengthPx(heightRaw);
  if (width && height) {
    return { minX: 0, minY: 0, width, height };
  }

  if (isDom && typeof svgOrAttrs.getBBox === 'function') {
    try {
      const box = svgOrAttrs.getBBox();
      if (
        box &&
        Number.isFinite(box.width) &&
        Number.isFinite(box.height) &&
        box.width > 0 &&
        box.height > 0
      ) {
        return {
          minX: Number.isFinite(box.x) ? box.x : 0,
          minY: Number.isFinite(box.y) ? box.y : 0,
          width: box.width,
          height: box.height,
        };
      }
    } catch {
      // Ignore getBBox failures on detached or hidden SVGs.
    }
  }
  return null;
}

/**
 * Estimate reference label font size from collected `<text>` font sizes using
 * the 25th percentile clamped to `[10, 14]` (default `12`).
 */
export function estimateRefFontPx(fontSizes) {
  if (!Array.isArray(fontSizes) || fontSizes.length === 0) {
    return DEFAULT_REF_FONT_PX;
  }
  const valid = fontSizes
    .filter((v) => Number.isFinite(v) && v > 0)
    .sort((a, b) => a - b);
  if (valid.length === 0) return DEFAULT_REF_FONT_PX;

  const pos = (valid.length - 1) * 0.25;
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  const p25 = valid[lo] + (valid[hi] - valid[lo]) * (pos - lo);
  return Math.min(MAX_REF_FONT_PX, Math.max(MIN_REF_FONT_PX, p25));
}

/**
 * Compute exact whole-diagram fit scale capped at `1.0`.
 */
export function computeFitScale({ svgWidth, svgHeight, availWidth, availHeight }) {
  if (
    !Number.isFinite(svgWidth) || svgWidth <= 0 ||
    !Number.isFinite(svgHeight) || svgHeight <= 0 ||
    !Number.isFinite(availWidth) || availWidth <= 0 ||
    !Number.isFinite(availHeight) || availHeight <= 0
  ) {
    return 1.0;
  }
  return Math.max(
    MIN_FIT_SCALE,
    Math.min(1.0, availWidth / svgWidth, availHeight / svgHeight),
  );
}

/**
 * Minimum readable default scale so body/node labels remain legible.
 */
export function computeReadableFloorScale(refFontPx = DEFAULT_REF_FONT_PX) {
  const clamped = Number.isFinite(refFontPx) && refFontPx > 0
    ? Math.min(MAX_REF_FONT_PX, Math.max(MIN_REF_FONT_PX, refFontPx))
    : DEFAULT_REF_FONT_PX;
  return Math.min(1.0, READABLE_TARGET_PX / clamped);
}

/**
 * Default Auto scale: fit small/medium diagrams cleanly with zero scrollbars,
 * while clamping wide diagrams at the readable floor (`<= 1.0`).
 */
export function computeAutoScale({ svgWidth, svgHeight, availWidth, availHeight, refFontPx }) {
  const fitScale = computeFitScale({ svgWidth, svgHeight, availWidth, availHeight });
  const readableFloor = computeReadableFloorScale(refFontPx);
  return Math.min(1.0, Math.max(fitScale, readableFloor));
}

/**
 * Step zoom up (`direction > 0`) or down (`direction < 0`) along `ZOOM_STEPS`.
 */
export function stepZoom(currentScale, direction) {
  const scale = Number.isFinite(currentScale) && currentScale > 0 ? currentScale : 1.0;
  if (direction > 0) {
    for (const step of ZOOM_STEPS) {
      if (step > scale + STEP_EPSILON) return step;
    }
    return ZOOM_STEPS[ZOOM_STEPS.length - 1];
  }
  if (direction < 0) {
    for (let i = ZOOM_STEPS.length - 1; i >= 0; i--) {
      if (ZOOM_STEPS[i] < scale - STEP_EPSILON) return ZOOM_STEPS[i];
    }
    return ZOOM_STEPS[0];
  }
  return scale;
}

/**
 * Clamp continuous interactive zoom scales (pinch or Ctrl/Meta+wheel).
 */
export function clampZoomScale(scale, minScale = ZOOM_STEPS[0], maxScale = MAX_ZOOM_SCALE) {
  const lo = Number.isFinite(minScale) && minScale > 0 ? minScale : ZOOM_STEPS[0];
  const hi = Number.isFinite(maxScale) && maxScale >= lo ? maxScale : MAX_ZOOM_SCALE;
  if (!Number.isFinite(scale) || scale <= 0) return 1.0;
  return Math.min(hi, Math.max(lo, scale));
}

/**
 * Compute pixel width/height for `.preview-stage`. Uses `Math.floor` in `fit`
 * mode so fractional rounding never introduces a spurious 1 px scrollbar.
 */
export function computeStageDimensions({ svgWidth, svgHeight, scale, mode }) {
  const round = mode === 'fit' ? Math.floor : Math.round;
  return {
    width: Math.max(1, round(svgWidth * scale)),
    height: Math.max(1, round(svgHeight * scale)),
  };
}

/**
 * Compute the deterministic top-content focal scroll position for a freshly
 * framed diagram so wide SVGs never open onto empty margins or dead whitespace.
 */
export function computeTopContentFocalScroll({
  boxes,
  viewBox,
  scale,
  availWidth,
  bandHeight = TOP_BAND_HEIGHT,
  leftMargin = LEFT_ALIGN_MARGIN,
  maxScrollLeft,
}) {
  const vbX = Number.isFinite(viewBox?.minX) ? viewBox.minX : 0;
  const svgW = Number.isFinite(viewBox?.width) ? viewBox.width : 0;
  const effectiveScale = Number.isFinite(scale) && scale > 0 ? scale : 1.0;
  const effectiveAvailW = Number.isFinite(availWidth) && availWidth > 0 ? availWidth : 1;
  const maxLeft = Number.isFinite(maxScrollLeft)
    ? Math.max(0, maxScrollLeft)
    : Math.max(0, svgW * effectiveScale - effectiveAvailW);

  if (maxLeft <= 0 || !Array.isArray(boxes) || boxes.length === 0) {
    return { scrollLeft: 0, scrollTop: 0 };
  }

  const valid = boxes.filter(
    (b) =>
      b &&
      Number.isFinite(b.x) &&
      Number.isFinite(b.y) &&
      Number.isFinite(b.width) &&
      Number.isFinite(b.height) &&
      (b.width > 0 || b.height > 0),
  );
  if (valid.length === 0) {
    return { scrollLeft: 0, scrollTop: 0 };
  }

  let minY = Infinity;
  for (const b of valid) {
    if (b.y < minY) minY = b.y;
  }

  const topBand = valid.filter((b) => b.y <= minY + bandHeight);
  let bandLeft = Infinity;
  let bandRight = -Infinity;
  for (const b of topBand) {
    if (b.x < bandLeft) bandLeft = b.x;
    const right = b.x + b.width;
    if (right > bandRight) bandRight = right;
  }

  const bandWidthPx = (bandRight - bandLeft) * effectiveScale;
  const bandLeftPx = (bandLeft - vbX) * effectiveScale;
  const bandCenterPx = ((bandLeft + bandRight) / 2 - vbX) * effectiveScale;

  const rawLeft = bandWidthPx <= effectiveAvailW
    ? bandCenterPx - effectiveAvailW / 2
    : Math.max(0, bandLeftPx - leftMargin);

  return {
    scrollLeft: Math.round(Math.max(0, Math.min(maxLeft, rawLeft))),
    scrollTop: 0,
  };
}

/**
 * Compute scroll offsets that keep SVG point `(svgRelX, svgRelY)` stationary
 * under viewport point `(viewportX, viewportY)` across a zoom change.
 */
export function computeZoomAnchorScroll({
  svgRelX,
  svgRelY,
  newScale,
  viewportX,
  viewportY,
  stageOffsetLeft = 0,
  stageOffsetTop = 0,
  maxScrollLeft = Infinity,
  maxScrollTop = Infinity,
}) {
  const rawLeft = stageOffsetLeft + svgRelX * newScale - viewportX;
  const rawTop = stageOffsetTop + svgRelY * newScale - viewportY;
  const maxL = Number.isFinite(maxScrollLeft) ? Math.max(0, maxScrollLeft) : Infinity;
  const maxT = Number.isFinite(maxScrollTop) ? Math.max(0, maxScrollTop) : Infinity;
  return {
    scrollLeft: Math.max(0, Math.min(maxL, rawLeft)),
    scrollTop: Math.max(0, Math.min(maxT, rawTop)),
  };
}

/**
 * Compute boolean edge-scroll cues and pannability from container scroll metrics.
 */
export function computeScrollEdgeCues({
  scrollLeft,
  scrollTop,
  clientWidth,
  clientHeight,
  scrollWidth,
  scrollHeight,
  epsilon = SCROLL_EDGE_EPSILON,
}) {
  return {
    left: scrollLeft > epsilon,
    right: scrollLeft + clientWidth < scrollWidth - epsilon,
    top: scrollTop > epsilon,
    bottom: scrollTop + clientHeight < scrollHeight - epsilon,
    pannable: scrollWidth > clientWidth + epsilon || scrollHeight > clientHeight + epsilon,
  };
}

export function formatZoomPercent(scale) {
  if (!Number.isFinite(scale) || scale <= 0) return '—';
  return `${Math.round(scale * 100)}%`;
}

const NON_TEXT_INPUT_TYPES = new Set([
  'button', 'checkbox', 'color', 'file', 'image', 'radio', 'range', 'reset', 'submit',
]);

/**
 * Return `true` when the target is a non-text form control (e.g. `<select>`,
 * checkbox, range) where Escape carries no editing meaning, so the expanded
 * preview may still be dismissed with Escape. Text-entry fields, CodeMirror and
 * contenteditable regions are excluded so Escape never interrupts typing.
 */
export function allowsExpandedEscapeTarget(target) {
  if (!target) return false;
  const el = target.nodeType === 3 ? target.parentElement : target;
  if (!el) return false;
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'SELECT' || tag === 'OPTION') return true;
  if (tag === 'INPUT') {
    const rawType = typeof el.type === 'string' && el.type
      ? el.type
      : (typeof el.getAttribute === 'function' ? el.getAttribute('type') : '');
    return NON_TEXT_INPUT_TYPES.has(String(rawType || '').toLowerCase());
  }
  return false;
}

/**
 * Return `true` when keyboard events target an editable or native form control
 * whose keys must never be hijacked by preview viewport shortcuts.
 */
export function shouldIgnoreKeyboardTarget(target) {
  if (!target) return false;
  const el = target.nodeType === 3 ? target.parentElement : target;
  if (!el) return false;
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'OPTION') {
    return true;
  }
  if (el.isContentEditable) return true;
  if (typeof el.getAttribute === 'function') {
    const ce = el.getAttribute('contenteditable');
    if (ce !== null && ce.toLowerCase() !== 'false') {
      return true;
    }
    const role = (el.getAttribute('role') || '').toLowerCase();
    if (role === 'textbox' || role === 'searchbox' || role === 'combobox') {
      return true;
    }
  }
  if (el.classList?.contains?.('cm-content') || el.classList?.contains?.('cm-editor')) {
    return true;
  }
  if (typeof el.closest === 'function') {
    if (
      el.closest(
        'input, textarea, select, [contenteditable]:not([contenteditable="false"]), .cm-editor, .cm-content',
      )
    ) {
      return true;
    }
  }
  return false;
}

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'summary',
  'iframe',
  '[contenteditable]:not([contenteditable="false"])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

const INERT_SKIP_TAGS = new Set(['SCRIPT', 'STYLE', 'TEMPLATE']);

function parseTabIndexAttr(el) {
  const raw = typeof el.getAttribute === 'function' ? el.getAttribute('tabindex') : null;
  if (raw === null || raw === undefined) return null;
  const trimmed = String(raw).trim();
  if (!/^[+-]?\d+$/.test(trimmed)) return null;
  return Number.parseInt(trimmed, 10);
}

function isNativelyFocusableElement(el) {
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (
    tag === 'BUTTON' ||
    tag === 'SELECT' ||
    tag === 'TEXTAREA' ||
    tag === 'SUMMARY' ||
    tag === 'IFRAME'
  ) {
    return true;
  }
  if (tag === 'INPUT') {
    const type = typeof el.getAttribute === 'function'
      ? (el.getAttribute('type') || el.type || '')
      : (el.type || '');
    return String(type).toLowerCase() !== 'hidden';
  }
  if (tag === 'A' || tag === 'AREA') {
    return (
      (typeof el.hasAttribute === 'function' && el.hasAttribute('href')) ||
      (typeof el.getAttribute === 'function' && el.getAttribute('href') !== null)
    );
  }
  if (el.isContentEditable) return true;
  const ce = typeof el.getAttribute === 'function' ? el.getAttribute('contenteditable') : null;
  return ce !== null && ce.toLowerCase() !== 'false';
}

function isFocusableCandidate(el) {
  if (!el || typeof el.focus !== 'function') return false;
  const tabIndex = parseTabIndexAttr(el);
  if (tabIndex !== null) {
    return tabIndex >= 0;
  }
  return isNativelyFocusableElement(el);
}

function isElementVisibleForFocus(el, root) {
  if (!isFocusableCandidate(el)) return false;
  if (el.disabled) return false;
  if (typeof el.getAttribute === 'function' && el.getAttribute('disabled') !== null) {
    return false;
  }
  if (typeof el.matches === 'function') {
    try {
      if (el.matches(':disabled')) return false;
    } catch {
      // Ignore selector errors on mock elements.
    }
  }

  let node = el;
  while (node) {
    if (node.hidden || node.inert) return false;
    if (typeof node.getAttribute === 'function') {
      if (node.getAttribute('hidden') !== null || node.getAttribute('inert') !== null) {
        return false;
      }
    }
    if (node.style) {
      if (node.style.display === 'none') return false;
      const vis = node.style.visibility;
      if (vis === 'hidden' || vis === 'collapse') {
        if (node === el || el.style?.visibility !== 'visible') return false;
      }
    }
    if (typeof getComputedStyle === 'function') {
      try {
        const cs = getComputedStyle(node);
        if (cs) {
          if (cs.display === 'none') return false;
          if (node === el && (cs.visibility === 'hidden' || cs.visibility === 'collapse')) {
            return false;
          }
        }
      } catch {
        // Ignore computed style failures on mock or detached nodes.
      }
    }
    if (node === root) break;
    node = node.parentElement ?? (node.parentNode && node.parentNode !== node ? node.parentNode : null);
  }
  return true;
}

function collectTreeCandidates(node, out) {
  if (!node || !node.children) return;
  for (const child of node.children) {
    if (!child) continue;
    if (isFocusableCandidate(child)) {
      out.push(child);
    }
    collectTreeCandidates(child, out);
  }
}

/**
 * Return visible, non-disabled, non-inert focusable elements inside `root` in
 * sequential keyboard Tab order.
 */
export function getFocusableElements(root, fallbackControls = []) {
  if (!root) return [];
  let candidates;
  if (typeof root.querySelectorAll === 'function') {
    candidates = Array.from(root.querySelectorAll(FOCUSABLE_SELECTOR));
  } else if (root.children && root.children.length > 0) {
    candidates = [];
    collectTreeCandidates(root, candidates);
  } else {
    candidates = [];
    const seen = new Set();
    for (const ctrl of fallbackControls) {
      if (ctrl && !seen.has(ctrl)) {
        seen.add(ctrl);
        candidates.push(ctrl);
      }
    }
  }

  const visible = candidates.filter((el) => isElementVisibleForFocus(el, root));
  if (visible.length <= 1) return visible;

  const positive = [];
  const normal = [];
  for (const el of visible) {
    const ti = parseTabIndexAttr(el);
    if (ti !== null && ti > 0) {
      positive.push({ el, ti });
    } else {
      normal.push(el);
    }
  }
  if (positive.length === 0) return normal;
  positive.sort((a, b) => a.ti - b.ti);
  return [...positive.map((item) => item.el), ...normal];
}

// ---------------------------------------------------------------------------
// Non-mutating DOM SVG inspection helpers
// ---------------------------------------------------------------------------

function isNonRenderableSvgChild(el) {
  if (!el) return true;
  if (typeof el.closest === 'function') {
    if (el.closest('defs, marker, clipPath, mask, pattern, symbol')) return true;
  }
  if (typeof el.getAttribute === 'function') {
    if (el.getAttribute('display') === 'none' || el.getAttribute('visibility') === 'hidden') {
      return true;
    }
  }
  return false;
}

function readElementFontSizePx(el) {
  if (!el) return null;
  const attr = typeof el.getAttribute === 'function' ? el.getAttribute('font-size') : null;
  let px = parseSvgLengthPx(attr);
  if (!px && el.style?.fontSize) {
    px = parseSvgLengthPx(el.style.fontSize);
  }
  if (!px && typeof getComputedStyle === 'function') {
    try {
      px = parseSvgLengthPx(getComputedStyle(el).fontSize);
    } catch {
      px = null;
    }
  }
  return px && px >= 4 && px <= 96 ? px : null;
}

export function readSvgFontSizes(svgEl) {
  if (!svgEl || typeof svgEl.querySelectorAll !== 'function') return [];
  const sizes = [];
  for (const textEl of svgEl.querySelectorAll('text')) {
    if (isNonRenderableSvgChild(textEl)) continue;
    if (!textEl.textContent || !textEl.textContent.trim()) continue;
    const px = readElementFontSizePx(textEl);
    if (px) sizes.push(px);
  }
  return sizes;
}

function safeGetBBox(el) {
  if (!el || typeof el.getBBox !== 'function') return null;
  try {
    const b = el.getBBox();
    if (
      b &&
      Number.isFinite(b.x) &&
      Number.isFinite(b.y) &&
      Number.isFinite(b.width) &&
      Number.isFinite(b.height) &&
      (b.width > 0 || b.height > 0)
    ) {
      return { x: b.x, y: b.y, width: b.width, height: b.height };
    }
  } catch {
    return null;
  }
  return null;
}

export function collectPrimaryContentBoxes(svgEl, viewBox, refFontPx = DEFAULT_REF_FONT_PX) {
  if (!svgEl || typeof svgEl.querySelectorAll !== 'function') return [];

  const primary = [];
  for (const el of svgEl.querySelectorAll('[data-uml-kind], .uml-node')) {
    if (isNonRenderableSvgChild(el)) continue;
    const box = safeGetBBox(el);
    if (box) primary.push(box);
  }
  if (primary.length > 0) return primary;

  const svgW = viewBox?.width || 0;
  const svgH = viewBox?.height || 0;
  const titleFontThreshold = Math.max(16, refFontPx * 1.25);
  const fallback = [];

  for (const el of svgEl.querySelectorAll('rect, circle, ellipse, polygon, path, text')) {
    if (isNonRenderableSvgChild(el)) continue;
    if (el.classList) {
      if (
        el.classList.contains('uml-group-frame') ||
        el.classList.contains('uml-relation') ||
        el.classList.contains('uml-edge-label') ||
        el.classList.contains('uml-edge-label-bg') ||
        el.classList.contains('uml-title')
      ) {
        continue;
      }
    }

    const tag = (el.tagName || '').toLowerCase();
    if (tag === 'rect') {
      const wAttr = el.getAttribute?.('width');
      const hAttr = el.getAttribute?.('height');
      if (wAttr === '100%' || hAttr === '100%') continue;
    }
    if (tag === 'text') {
      if (!el.textContent || !el.textContent.trim()) continue;
      if (el.getAttribute?.('data-uml-label-role') === 'title') continue;
      const fs = readElementFontSizePx(el);
      if (fs && fs >= titleFontThreshold) continue;
    }

    const box = safeGetBBox(el);
    if (!box) continue;
    if (svgW > 0 && svgH > 0 && box.width >= svgW * 0.9 && box.height >= svgH * 0.9) {
      continue;
    }
    if ((tag === 'path' || tag === 'polygon') && box.width < 2 && box.height < 2) {
      continue;
    }
    fallback.push(box);
  }
  return fallback;
}

// ---------------------------------------------------------------------------
// Interactive DOM controller
// ---------------------------------------------------------------------------

export class PreviewViewportController {
  constructor({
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
  }) {
    this.pane = pane;
    this.viewport = viewport;
    this.host = host;
    this.zoomInBtn = zoomInBtn;
    this.zoomOutBtn = zoomOutBtn;
    this.fitBtn = fitBtn;
    this.actualBtn = actualBtn;
    this.resetBtn = resetBtn;
    this.expandBtn = expandBtn;
    this.readout = readout;

    this.hasSvg = false;
    this.hasMountedOnce = false;
    this.pendingReframe = true;
    this.stage = null;
    this.svg = null;
    this.svgMetrics = null;
    this.refFontPx = DEFAULT_REF_FONT_PX;

    this.mode = 'auto';
    this.scale = 1.0;
    this.expanded = false;
    this.hasUserPanned = false;
    this.isUpdatingLayout = false;
    this.expectedScrollLeft = 0;
    this.expectedScrollTop = 0;

    this.savedState = {
      mode: 'auto',
      scale: 1.0,
      scrollLeft: 0,
      scrollTop: 0,
    };

    this.lastAvailWidth = 0;
    this.lastAvailHeight = 0;
    this.scrollRaf = 0;
    this.dragState = null;
    this.pinchState = null;
    this._expandedModalState = null;
    this._onPaneKeyDown = null;
    this._onDocumentKeyDown = null;
    this._onDocumentFocusIn = null;

    this._bindEvents();
    this.updateControls();
    this._applyScrollCueAttributes({
      left: false,
      right: false,
      top: false,
      bottom: false,
      pannable: false,
    });
  }

  requestReframe() {
    this.pendingReframe = true;
    this.hasUserPanned = false;
    this.savedState = {
      mode: 'auto',
      scale: 1.0,
      scrollLeft: 0,
      scrollTop: 0,
    };
  }

  isExpanded() {
    return this.expanded;
  }

  getState() {
    return {
      mode: this.mode,
      scale: this.scale,
      scrollLeft: this.savedState.scrollLeft,
      scrollTop: this.savedState.scrollTop,
      expanded: this.expanded,
      hasSvg: this.hasSvg,
    };
  }

  /**
   * Mount a rendered SVG string inside `#preview-stage` without mutating the
   * SVG markup or broadening sanitization. Preserves viewport state on live
   * edits and transient syntax-error recovery unless `reframe` is requested.
   */
  mountSvg(svgMarkup, { reframe } = {}) {
    const shouldReframe = typeof reframe === 'boolean'
      ? reframe
      : (this.pendingReframe || !this.hasMountedOnce);

    this._cancelGestures();

    const stage = document.createElement('div');
    stage.className = 'preview-stage';
    stage.id = 'preview-stage';
    stage.innerHTML = svgMarkup;

    this.isUpdatingLayout = true;
    try {
      this.host.replaceChildren(stage);
      const svg = stage.querySelector(':scope > svg') || stage.querySelector('svg');
      if (!svg) {
        this.hasSvg = false;
        this.stage = null;
        this.svg = null;
        this.svgMetrics = null;
        this.host.scrollLeft = 0;
        this.host.scrollTop = 0;
        this.expectedScrollLeft = 0;
        this.expectedScrollTop = 0;
        this._applyScrollCueAttributes({
          left: false,
          right: false,
          top: false,
          bottom: false,
          pannable: false,
        });
        this.updateControls();
        return false;
      }

      if (shouldReframe) {
        this.pendingReframe = false;
      }

      const metrics = parseIntrinsicSvgSize(svg);
      const refFontPx = estimateRefFontPx(readSvgFontSizes(svg));

      this.hasSvg = true;
      this.stage = stage;
      this.svg = svg;
      this.svgMetrics = metrics;
      this.refFontPx = refFontPx;

      const avail = this._getAvailableBox();
      this.lastAvailWidth = avail.width;
      this.lastAvailHeight = avail.height;

      if (!metrics) {
        this.scale = 1.0;
        this.stage.style.width = '';
        this.stage.style.height = '';
        if (shouldReframe) {
          this.mode = 'auto';
          this.hasUserPanned = false;
          this._setScroll(0, 0);
        } else {
          this._setScroll(this.savedState.scrollLeft, this.savedState.scrollTop);
        }
        this.hasMountedOnce = true;
        this._captureSavedState();
        this.updateControls();
        this.updateScrollCues();
        return true;
      }

      if (shouldReframe) {
        this.mode = 'auto';
        this.hasUserPanned = false;
        this.scale = computeAutoScale({
          svgWidth: metrics.width,
          svgHeight: metrics.height,
          availWidth: avail.width,
          availHeight: avail.height,
          refFontPx,
        });
        this._applyStageSize();
        const boxes = collectPrimaryContentBoxes(svg, metrics, refFontPx);
        const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
        const { scrollLeft, scrollTop } = computeTopContentFocalScroll({
          boxes,
          viewBox: metrics,
          scale: this.scale,
          availWidth: avail.width,
          maxScrollLeft,
        });
        this._setScroll(scrollLeft, scrollTop);
      } else {
        const prev = this.savedState;
        this.mode = prev.mode || 'auto';
        if (this.mode === 'fit') {
          this.scale = computeFitScale({
            svgWidth: metrics.width,
            svgHeight: metrics.height,
            availWidth: avail.width,
            availHeight: avail.height,
          });
        } else if (this.mode === 'actual') {
          this.scale = 1.0;
        } else if (this.mode === 'auto') {
          this.scale = computeAutoScale({
            svgWidth: metrics.width,
            svgHeight: metrics.height,
            availWidth: avail.width,
            availHeight: avail.height,
            refFontPx,
          });
        } else {
          const fit = computeFitScale({
            svgWidth: metrics.width,
            svgHeight: metrics.height,
            availWidth: avail.width,
            availHeight: avail.height,
          });
          this.scale = clampZoomScale(prev.scale, Math.min(ZOOM_STEPS[0], fit), MAX_ZOOM_SCALE);
        }
        this._applyStageSize();
        this._setScroll(prev.scrollLeft, prev.scrollTop);
      }

      this.hasMountedOnce = true;
      this._captureSavedState();
      this.updateControls();
      this.updateScrollCues();
      return true;
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  /**
   * Show a status/error placeholder inside `#preview-host` while preserving
   * `savedState` (`mode`, `scale`, `scrollLeft`, `scrollTop`) for recovery.
   */
  showPlaceholder(html) {
    this._cancelGestures();
    this.isUpdatingLayout = true;
    try {
      this.hasSvg = false;
      this.stage = null;
      this.svg = null;
      this.svgMetrics = null;
      this.host.innerHTML = html;
      this.host.scrollLeft = 0;
      this.host.scrollTop = 0;
      this.expectedScrollLeft = 0;
      this.expectedScrollTop = 0;
      this._applyScrollCueAttributes({
        left: false,
        right: false,
        top: false,
        bottom: false,
        pannable: false,
      });
      this.updateControls();
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  zoomIn() {
    if (!this.hasSvg || !this.svgMetrics) return;
    if (this.scale >= ZOOM_STEPS[ZOOM_STEPS.length - 1] - STEP_EPSILON) return;
    const next = stepZoom(this.scale, +1);
    this._zoomAroundPoint(next, 'custom');
  }

  zoomOut() {
    if (!this.hasSvg || !this.svgMetrics) return;
    if (this.scale <= ZOOM_STEPS[0] + STEP_EPSILON) return;
    const next = stepZoom(this.scale, -1);
    this._zoomAroundPoint(next, 'custom');
  }

  setFit() {
    if (!this.hasSvg || !this.svgMetrics) return;
    const avail = this._getAvailableBox();
    const fitScale = computeFitScale({
      svgWidth: this.svgMetrics.width,
      svgHeight: this.svgMetrics.height,
      availWidth: avail.width,
      availHeight: avail.height,
    });
    this.isUpdatingLayout = true;
    try {
      this.mode = 'fit';
      this.scale = fitScale;
      this.hasUserPanned = false;
      this._applyStageSize();
      this._setScroll(0, 0);
      this._captureSavedState();
      this.updateControls();
      this.updateScrollCues();
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  setActualSize() {
    if (!this.hasSvg || !this.svgMetrics) return;
    this._zoomAroundPoint(1.0, 'actual');
  }

  resetView() {
    if (!this.hasSvg || !this.svgMetrics || !this.svg) return;
    const avail = this._getAvailableBox();
    this.isUpdatingLayout = true;
    try {
      this.mode = 'auto';
      this.hasUserPanned = false;
      this.scale = computeAutoScale({
        svgWidth: this.svgMetrics.width,
        svgHeight: this.svgMetrics.height,
        availWidth: avail.width,
        availHeight: avail.height,
        refFontPx: this.refFontPx,
      });
      this._applyStageSize();
      const boxes = collectPrimaryContentBoxes(this.svg, this.svgMetrics, this.refFontPx);
      const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
      const { scrollLeft, scrollTop } = computeTopContentFocalScroll({
        boxes,
        viewBox: this.svgMetrics,
        scale: this.scale,
        availWidth: avail.width,
        maxScrollLeft,
      });
      this._setScroll(scrollLeft, scrollTop);
      this._captureSavedState();
      this.updateControls();
      this.updateScrollCues();
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  setExpanded(next, { restoreFocus = !Boolean(next) } = {}) {
    const target = Boolean(next);
    if (target === this.expanded) return;

    const anchor = this.hasSvg ? this._captureViewportCenterAnchor() : null;
    this.expanded = target;

    if (this.expanded) {
      this.pane.classList.toggle('is-expanded', true);
      document.body.classList.toggle('has-expanded-preview', true);
      this._applyExpandedModalState();
      this.updateControls();

      if (this.hasSvg) {
        this._handleResize(anchor);
      }
      this._ensureFocusInExpandedPane();
    } else {
      this._restoreExpandedModalState();
      this.pane.classList.toggle('is-expanded', false);
      document.body.classList.toggle('has-expanded-preview', false);
      this.updateControls();

      if (this.hasSvg) {
        this._handleResize(anchor);
      }
      if (restoreFocus && this.expandBtn) {
        this.expandBtn.focus();
      }
    }
  }

  toggleExpanded() {
    this.setExpanded(!this.expanded, { restoreFocus: this.expanded });
  }

  updateControls() {
    const active = this.hasSvg && Boolean(this.svgMetrics);
    if (this.zoomOutBtn) {
      this.zoomOutBtn.disabled = !active || this.scale <= ZOOM_STEPS[0] + STEP_EPSILON;
    }
    if (this.zoomInBtn) {
      this.zoomInBtn.disabled = !active || this.scale >= ZOOM_STEPS[ZOOM_STEPS.length - 1] - STEP_EPSILON;
    }
    if (this.fitBtn) {
      this.fitBtn.disabled = !active;
      this.fitBtn.setAttribute('aria-pressed', active && this.mode === 'fit' ? 'true' : 'false');
    }
    if (this.actualBtn) {
      this.actualBtn.disabled = !active;
      this.actualBtn.setAttribute('aria-pressed', active && this.mode === 'actual' ? 'true' : 'false');
    }
    if (this.resetBtn) {
      this.resetBtn.disabled = !active;
    }
    if (this.expandBtn) {
      this.expandBtn.setAttribute('aria-pressed', this.expanded ? 'true' : 'false');
      this.expandBtn.textContent = this.expanded ? 'Exit full view' : 'Expand';
      this.expandBtn.setAttribute('aria-label', this.expanded ? 'Exit full view' : 'Expand preview');
      this.expandBtn.title = this.expanded ? 'Exit full view (Esc)' : 'Expand preview to full viewport';
      if (this.expanded) {
        this.expandBtn.setAttribute('aria-keyshortcuts', 'Escape');
      } else {
        this.expandBtn.removeAttribute('aria-keyshortcuts');
      }
    }
    if (this.readout) {
      const label = active ? formatZoomPercent(this.scale) : '—';
      if (this.readout.textContent !== label) {
        this.readout.textContent = label;
      }
    }
  }

  updateScrollCues() {
    if (!this.hasSvg) {
      this._applyScrollCueAttributes({
        left: false,
        right: false,
        top: false,
        bottom: false,
        pannable: false,
      });
      return;
    }
    const cues = computeScrollEdgeCues({
      scrollLeft: this.host.scrollLeft,
      scrollTop: this.host.scrollTop,
      clientWidth: this.host.clientWidth,
      clientHeight: this.host.clientHeight,
      scrollWidth: this.host.scrollWidth,
      scrollHeight: this.host.scrollHeight,
    });
    this._applyScrollCueAttributes(cues);
  }

  destroy() {
    const wasExpanded = this.expanded;
    this._cancelGestures();
    if (this.scrollRaf) {
      cancelAnimationFrame(this.scrollRaf);
      this.scrollRaf = 0;
    }
    if (this._resizeObserver) {
      this._resizeObserver.disconnect();
      this._resizeObserver = null;
    }
    if (this._onPaneKeyDown) {
      this.pane.removeEventListener('keydown', this._onPaneKeyDown);
      this._onPaneKeyDown = null;
    }
    if (this._onDocumentKeyDown) {
      document.removeEventListener('keydown', this._onDocumentKeyDown);
      this._onDocumentKeyDown = null;
    }
    if (this._onDocumentFocusIn) {
      document.removeEventListener('focusin', this._onDocumentFocusIn);
      this._onDocumentFocusIn = null;
    }
    this.expanded = false;
    this._restoreExpandedModalState();
    this.pane.classList.remove('is-expanded');
    document.body?.classList?.remove('has-expanded-preview');
    if (wasExpanded) {
      this.updateControls();
      this.expandBtn?.focus();
    }
  }

  // -------------------------------------------------------------------------
  // Internal helpers
  // -------------------------------------------------------------------------

  _applyExpandedModalState() {
    if (this._expandedModalState) return;
    const prevRole = typeof this.pane.getAttribute === 'function'
      ? this.pane.getAttribute('role')
      : null;
    const prevAriaModal = typeof this.pane.getAttribute === 'function'
      ? this.pane.getAttribute('aria-modal')
      : null;

    const outsideSiblings = [];
    const bodyEl = typeof document !== 'undefined' ? document.body : null;
    const docEl = typeof document !== 'undefined' ? document.documentElement : null;
    let current = this.pane;
    while (current && current !== bodyEl && current !== docEl) {
      const parent = current.parentElement ?? (
        current.parentNode && current.parentNode !== document && current.parentNode !== current
          ? current.parentNode
          : null
      );
      if (!parent) break;
      const children = parent.children ? Array.from(parent.children) : [];
      for (const sibling of children) {
        if (!sibling || sibling === current) continue;
        const tag = typeof sibling.tagName === 'string' ? sibling.tagName.toUpperCase() : '';
        if (INERT_SKIP_TAGS.has(tag)) continue;
        const prevInert = Boolean(sibling.inert);
        const prevInertAttr = typeof sibling.getAttribute === 'function'
          ? sibling.getAttribute('inert')
          : null;
        const hadInertAttr = typeof sibling.hasAttribute === 'function'
          ? sibling.hasAttribute('inert')
          : prevInertAttr !== null;
        const prevAriaHidden = typeof sibling.getAttribute === 'function'
          ? sibling.getAttribute('aria-hidden')
          : null;
        outsideSiblings.push({
          el: sibling,
          prevInert,
          hadInertAttr,
          prevInertAttr,
          prevAriaHidden,
        });
        sibling.inert = true;
        if (typeof sibling.setAttribute === 'function') {
          sibling.setAttribute('aria-hidden', 'true');
        }
      }
      current = parent;
    }

    this._expandedModalState = {
      prevRole,
      prevAriaModal,
      outsideSiblings,
    };

    if (typeof this.pane.setAttribute === 'function') {
      this.pane.setAttribute('role', 'dialog');
      this.pane.setAttribute('aria-modal', 'true');
    }
  }

  _restoreExpandedModalState() {
    const saved = this._expandedModalState;
    if (!saved) return;
    this._expandedModalState = null;

    if (saved.prevRole === null) {
      this.pane.removeAttribute?.('role');
    } else {
      this.pane.setAttribute?.('role', saved.prevRole);
    }
    if (saved.prevAriaModal === null) {
      this.pane.removeAttribute?.('aria-modal');
    } else {
      this.pane.setAttribute?.('aria-modal', saved.prevAriaModal);
    }

    for (const record of saved.outsideSiblings) {
      const { el, prevInert, hadInertAttr, prevInertAttr, prevAriaHidden } = record;
      el.inert = prevInert;
      if (hadInertAttr) {
        if (prevInertAttr !== null) {
          el.setAttribute?.('inert', prevInertAttr);
        }
      } else if (!prevInert) {
        el.removeAttribute?.('inert');
      }
      if (prevAriaHidden === null) {
        el.removeAttribute?.('aria-hidden');
      } else {
        el.setAttribute?.('aria-hidden', prevAriaHidden);
      }
    }
  }

  _getFocusableElementsInPane() {
    return getFocusableElements(this.pane, [
      this.zoomOutBtn,
      this.zoomInBtn,
      this.fitBtn,
      this.actualBtn,
      this.resetBtn,
      this.expandBtn,
      this.host,
    ]);
  }

  _ensureFocusInExpandedPane() {
    const focusables = this._getFocusableElementsInPane();
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    if (active && focusables.includes(active)) {
      return;
    }
    if (this.expandBtn && focusables.includes(this.expandBtn)) {
      this.expandBtn.focus({ preventScroll: true });
      return;
    }
    if (focusables.length > 0) {
      focusables[0].focus({ preventScroll: true });
      return;
    }
    if (this.expandBtn && typeof this.expandBtn.focus === 'function') {
      this.expandBtn.focus({ preventScroll: true });
      return;
    }
    this.pane.focus?.({ preventScroll: true });
  }

  _handleExpandedTab(e) {
    if (!this.expanded || e.key !== 'Tab' || e.defaultPrevented) return false;
    if (e.ctrlKey || e.metaKey) return false;

    const focusables = this._getFocusableElementsInPane();
    e.preventDefault();
    if (focusables.length === 0) {
      this.pane.focus?.({ preventScroll: true });
      return true;
    }

    const active = typeof document !== 'undefined' ? document.activeElement : null;
    const current = (active && this.pane.contains(active))
      ? active
      : (e.target && this.pane.contains(e.target) ? e.target : null);
    const idx = current ? focusables.indexOf(current) : -1;

    let nextTarget;
    if (idx === -1) {
      nextTarget = e.shiftKey ? focusables[focusables.length - 1] : focusables[0];
    } else if (e.shiftKey) {
      nextTarget = focusables[(idx - 1 + focusables.length) % focusables.length];
    } else {
      nextTarget = focusables[(idx + 1) % focusables.length];
    }
    nextTarget.focus();
    return true;
  }

  _getAvailableBox() {
    const style = getComputedStyle(this.host);
    const padX = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
    const padY = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0);
    return {
      width: Math.max(1, this.host.clientWidth - padX),
      height: Math.max(1, this.host.clientHeight - padY),
    };
  }

  _applyStageSize() {
    if (!this.stage || !this.svgMetrics) return;
    const { width, height } = computeStageDimensions({
      svgWidth: this.svgMetrics.width,
      svgHeight: this.svgMetrics.height,
      scale: this.scale,
      mode: this.mode,
    });
    this.stage.style.width = `${width}px`;
    this.stage.style.height = `${height}px`;
  }

  _setScroll(left, top) {
    const maxLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
    const maxTop = Math.max(0, this.host.scrollHeight - this.host.clientHeight);
    this.host.scrollLeft = Math.max(0, Math.min(maxLeft, Math.round(left)));
    this.host.scrollTop = Math.max(0, Math.min(maxTop, Math.round(top)));
    this.expectedScrollLeft = this.host.scrollLeft;
    this.expectedScrollTop = this.host.scrollTop;
  }

  _captureSavedState() {
    if (!this.hasSvg) return;
    this.savedState = {
      mode: this.mode,
      scale: this.scale,
      scrollLeft: this.host.scrollLeft,
      scrollTop: this.host.scrollTop,
    };
  }

  _captureViewportCenterAnchor() {
    if (!this.hasSvg || !this.stage || !this.scale) return null;
    const hostRect = this.host.getBoundingClientRect();
    const stageRect = this.stage.getBoundingClientRect();
    const vx = hostRect.width / 2;
    const vy = hostRect.height / 2;
    return {
      svgRelX: (hostRect.left + vx - stageRect.left) / this.scale,
      svgRelY: (hostRect.top + vy - stageRect.top) / this.scale,
    };
  }

  _applyScrollCueAttributes(cues) {
    const targets = this.viewport ? [this.host, this.viewport] : [this.host];
    for (const el of targets) {
      el.setAttribute('data-scroll-left', cues.left ? 'true' : 'false');
      el.setAttribute('data-scroll-right', cues.right ? 'true' : 'false');
      el.setAttribute('data-scroll-top', cues.top ? 'true' : 'false');
      el.setAttribute('data-scroll-bottom', cues.bottom ? 'true' : 'false');
    }
    this.host.setAttribute('data-pannable', cues.pannable ? 'true' : 'false');
  }

  _zoomAroundPoint(nextScale, nextMode, clientX, clientY) {
    if (!this.hasSvg || !this.stage || !this.svgMetrics) return;
    const hostRect = this.host.getBoundingClientRect();
    const stageRect = this.stage.getBoundingClientRect();
    const vx = Number.isFinite(clientX) ? clientX - hostRect.left : hostRect.width / 2;
    const vy = Number.isFinite(clientY) ? clientY - hostRect.top : hostRect.height / 2;
    const oldScale = this.scale || 1;
    const svgRelX = (hostRect.left + vx - stageRect.left) / oldScale;
    const svgRelY = (hostRect.top + vy - stageRect.top) / oldScale;

    this.isUpdatingLayout = true;
    try {
      this.mode = nextMode;
      this.scale = nextScale;
      this._applyStageSize();

      const nextStageRect = this.stage.getBoundingClientRect();
      const stageOffsetLeft = nextStageRect.left - hostRect.left + this.host.scrollLeft;
      const stageOffsetTop = nextStageRect.top - hostRect.top + this.host.scrollTop;
      const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
      const maxScrollTop = Math.max(0, this.host.scrollHeight - this.host.clientHeight);

      const { scrollLeft, scrollTop } = computeZoomAnchorScroll({
        svgRelX,
        svgRelY,
        newScale: this.scale,
        viewportX: vx,
        viewportY: vy,
        stageOffsetLeft,
        stageOffsetTop,
        maxScrollLeft,
        maxScrollTop,
      });
      this._setScroll(scrollLeft, scrollTop);
      this._captureSavedState();
      this.updateControls();
      this.updateScrollCues();
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  _handleResize(preCapturedAnchor = null) {
    if (!this.hasSvg || !this.svgMetrics || !this.stage) {
      this.updateScrollCues();
      return;
    }
    const avail = this._getAvailableBox();
    if (avail.width <= 1 || avail.height <= 1) return;
    if (avail.width === this.lastAvailWidth && avail.height === this.lastAvailHeight) {
      this.updateScrollCues();
      return;
    }
    const anchor = preCapturedAnchor || this._captureViewportCenterAnchor();
    this.lastAvailWidth = avail.width;
    this.lastAvailHeight = avail.height;

    this.isUpdatingLayout = true;
    try {
      if (this.mode === 'fit') {
        this.scale = computeFitScale({
          svgWidth: this.svgMetrics.width,
          svgHeight: this.svgMetrics.height,
          availWidth: avail.width,
          availHeight: avail.height,
        });
        this._applyStageSize();
        this._setScroll(0, 0);
      } else if (this.mode === 'auto') {
        this.scale = computeAutoScale({
          svgWidth: this.svgMetrics.width,
          svgHeight: this.svgMetrics.height,
          availWidth: avail.width,
          availHeight: avail.height,
          refFontPx: this.refFontPx,
        });
        this._applyStageSize();
        if (!this.hasUserPanned && this.svg) {
          const boxes = collectPrimaryContentBoxes(this.svg, this.svgMetrics, this.refFontPx);
          const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
          const { scrollLeft, scrollTop } = computeTopContentFocalScroll({
            boxes,
            viewBox: this.svgMetrics,
            scale: this.scale,
            availWidth: avail.width,
            maxScrollLeft,
          });
          this._setScroll(scrollLeft, scrollTop);
        } else if (anchor) {
          this._restoreCenterAnchor(anchor);
        }
      } else if (anchor) {
        this._restoreCenterAnchor(anchor);
      }
      this._captureSavedState();
      this.updateControls();
      this.updateScrollCues();
    } finally {
      this.isUpdatingLayout = false;
    }
  }

  _restoreCenterAnchor(anchor) {
    if (!this.stage) return;
    const hostRect = this.host.getBoundingClientRect();
    const stageRect = this.stage.getBoundingClientRect();
    const stageOffsetLeft = stageRect.left - hostRect.left + this.host.scrollLeft;
    const stageOffsetTop = stageRect.top - hostRect.top + this.host.scrollTop;
    const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
    const maxScrollTop = Math.max(0, this.host.scrollHeight - this.host.clientHeight);
    const { scrollLeft, scrollTop } = computeZoomAnchorScroll({
      svgRelX: anchor.svgRelX,
      svgRelY: anchor.svgRelY,
      newScale: this.scale,
      viewportX: hostRect.width / 2,
      viewportY: hostRect.height / 2,
      stageOffsetLeft,
      stageOffsetTop,
      maxScrollLeft,
      maxScrollTop,
    });
    this._setScroll(scrollLeft, scrollTop);
  }

  _cancelGestures() {
    if (this.dragState) {
      if (this.host.hasPointerCapture?.(this.dragState.pointerId)) {
        try {
          this.host.releasePointerCapture(this.dragState.pointerId);
        } catch {
          // Ignore if pointer already released.
        }
      }
      this.dragState = null;
      this.host.removeAttribute('data-dragging');
    }
    this.pinchState = null;
  }

  _bindEvents() {
    this.zoomInBtn?.addEventListener('click', () => this.zoomIn());
    this.zoomOutBtn?.addEventListener('click', () => this.zoomOut());
    this.fitBtn?.addEventListener('click', () => this.setFit());
    this.actualBtn?.addEventListener('click', () => this.setActualSize());
    this.resetBtn?.addEventListener('click', () => this.resetView());
    this.expandBtn?.addEventListener('click', () => this.toggleExpanded());

    // Scroll tracking + edge cues
    this.host.addEventListener('scroll', () => {
      if (!this.hasSvg || this.isUpdatingLayout) return;
      if (
        Math.abs(this.host.scrollLeft - this.expectedScrollLeft) > 2 ||
        Math.abs(this.host.scrollTop - this.expectedScrollTop) > 2
      ) {
        this.hasUserPanned = true;
      }
      this.expectedScrollLeft = this.host.scrollLeft;
      this.expectedScrollTop = this.host.scrollTop;
      if (!this.pendingReframe) {
        this._captureSavedState();
      }
      if (!this.scrollRaf) {
        this.scrollRaf = requestAnimationFrame(() => {
          this.scrollRaf = 0;
          this.updateScrollCues();
        });
      }
    }, { passive: true });

    // ResizeObserver for responsive updates & edge cues
    if (typeof ResizeObserver === 'function') {
      this._resizeObserver = new ResizeObserver(() => this._handleResize());
      this._resizeObserver.observe(this.host);
    }

    // Desktop mouse drag-to-pan (never intercepts touch or pen)
    this.host.addEventListener('pointerdown', (e) => {
      if (e.pointerType !== 'mouse' || e.button !== 0 || !this.hasSvg) return;
      if (e.target && typeof e.target.closest === 'function' && e.target.closest('a, button')) {
        return;
      }
      const canScroll =
        this.host.scrollWidth > this.host.clientWidth + SCROLL_EDGE_EPSILON ||
        this.host.scrollHeight > this.host.clientHeight + SCROLL_EDGE_EPSILON;
      if (!canScroll) return;

      e.preventDefault();
      if (document.activeElement !== this.host) {
        this.host.focus({ preventScroll: true });
      }
      this.dragState = {
        pointerId: e.pointerId,
        startX: e.clientX,
        startY: e.clientY,
        startScrollLeft: this.host.scrollLeft,
        startScrollTop: this.host.scrollTop,
      };
      this.host.setAttribute('data-dragging', 'true');
      try {
        this.host.setPointerCapture?.(e.pointerId);
      } catch {
        // Synthetic events without an active pointer ID may throw.
      }
    });

    this.host.addEventListener('pointermove', (e) => {
      if (!this.dragState || e.pointerId !== this.dragState.pointerId) return;
      const dx = e.clientX - this.dragState.startX;
      const dy = e.clientY - this.dragState.startY;
      this.hasUserPanned = true;
      this.host.scrollLeft = this.dragState.startScrollLeft - dx;
      this.host.scrollTop = this.dragState.startScrollTop - dy;
      this.expectedScrollLeft = this.host.scrollLeft;
      this.expectedScrollTop = this.host.scrollTop;
      this._captureSavedState();
      this.updateScrollCues();
    });

    const endDrag = (e) => {
      if (!this.dragState || e.pointerId !== this.dragState.pointerId) return;
      this._cancelGestures();
    };
    this.host.addEventListener('pointerup', endDrag);
    this.host.addEventListener('pointercancel', endDrag);
    this.host.addEventListener('lostpointercapture', endDrag);

    // Ctrl/Meta + wheel cursor zoom (normal wheel scrolls natively)
    this.host.addEventListener('wheel', (e) => {
      if (!(e.ctrlKey || e.metaKey) || !this.hasSvg || !this.svgMetrics) return;
      e.preventDefault();
      let delta = e.deltaY;
      if (e.deltaMode === 1) delta *= 16;
      else if (e.deltaMode === 2) delta *= 240;
      const clamped = Math.max(-120, Math.min(120, delta));
      const factor = Math.exp(-clamped * 0.0025);
      const avail = this._getAvailableBox();
      const fit = computeFitScale({
        svgWidth: this.svgMetrics.width,
        svgHeight: this.svgMetrics.height,
        availWidth: avail.width,
        availHeight: avail.height,
      });
      const next = clampZoomScale(
        this.scale * factor,
        Math.min(ZOOM_STEPS[0], fit),
        MAX_ZOOM_SCALE,
      );
      this._zoomAroundPoint(next, 'custom', e.clientX, e.clientY);
    }, { passive: false });

    // Two-finger pinch zoom around midpoint; 1-finger touch stays native compositor scroll
    this.host.addEventListener('touchstart', (e) => {
      if (e.touches.length !== 2 || !this.hasSvg || !this.stage || !this.svgMetrics) {
        this.pinchState = null;
        return;
      }
      const [t0, t1] = e.touches;
      const dist = Math.hypot(t1.clientX - t0.clientX, t1.clientY - t0.clientY);
      if (dist < 4) return;
      const midX = (t0.clientX + t1.clientX) / 2;
      const midY = (t0.clientY + t1.clientY) / 2;
      const stageRect = this.stage.getBoundingClientRect();
      this.pinchState = {
        startDist: dist,
        startScale: this.scale,
        svgRelX: (midX - stageRect.left) / (this.scale || 1),
        svgRelY: (midY - stageRect.top) / (this.scale || 1),
      };
    }, { passive: true });

    this.host.addEventListener('touchmove', (e) => {
      if (e.touches.length !== 2 || !this.pinchState || !this.hasSvg || !this.stage || !this.svgMetrics) {
        return;
      }
      e.preventDefault();
      const [t0, t1] = e.touches;
      const dist = Math.hypot(t1.clientX - t0.clientX, t1.clientY - t0.clientY);
      if (dist < 4) return;
      const midX = (t0.clientX + t1.clientX) / 2;
      const midY = (t0.clientY + t1.clientY) / 2;

      const avail = this._getAvailableBox();
      const fit = computeFitScale({
        svgWidth: this.svgMetrics.width,
        svgHeight: this.svgMetrics.height,
        availWidth: avail.width,
        availHeight: avail.height,
      });
      const nextScale = clampZoomScale(
        this.pinchState.startScale * (dist / this.pinchState.startDist),
        Math.min(ZOOM_STEPS[0], fit),
        MAX_ZOOM_SCALE,
      );

      const hostRect = this.host.getBoundingClientRect();
      this.isUpdatingLayout = true;
      try {
        this.mode = 'custom';
        this.scale = nextScale;
        this.hasUserPanned = true;
        this._applyStageSize();
        const nextStageRect = this.stage.getBoundingClientRect();
        const stageOffsetLeft = nextStageRect.left - hostRect.left + this.host.scrollLeft;
        const stageOffsetTop = nextStageRect.top - hostRect.top + this.host.scrollTop;
        const maxScrollLeft = Math.max(0, this.host.scrollWidth - this.host.clientWidth);
        const maxScrollTop = Math.max(0, this.host.scrollHeight - this.host.clientHeight);
        const { scrollLeft, scrollTop } = computeZoomAnchorScroll({
          svgRelX: this.pinchState.svgRelX,
          svgRelY: this.pinchState.svgRelY,
          newScale: this.scale,
          viewportX: midX - hostRect.left,
          viewportY: midY - hostRect.top,
          stageOffsetLeft,
          stageOffsetTop,
          maxScrollLeft,
          maxScrollTop,
        });
        this._setScroll(scrollLeft, scrollTop);
        this._captureSavedState();
        this.updateControls();
        this.updateScrollCues();
      } finally {
        this.isUpdatingLayout = false;
      }
    }, { passive: false });

    const endPinch = (e) => {
      if (e.touches.length < 2) {
        this.pinchState = null;
      }
    };
    this.host.addEventListener('touchend', endPinch, { passive: true });
    this.host.addEventListener('touchcancel', endPinch, { passive: true });

    // Keyboard shortcuts scoped strictly to #preview-pane
    this._onPaneKeyDown = (e) => {
      if (e.isComposing) return;
      if (this._handleExpandedTab(e)) return;
      if (e.defaultPrevented) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key === 'Escape' && this.expanded && (
        !shouldIgnoreKeyboardTarget(e.target) || allowsExpandedEscapeTarget(e.target)
      )) {
        e.preventDefault();
        this.setExpanded(false, { restoreFocus: true });
        return;
      }
      if (shouldIgnoreKeyboardTarget(e.target)) return;

      if (!this.hasSvg) return;

      const onViewport = e.target === this.host || this.host.contains(e.target) || e.target === this.pane;
      if (onViewport) {
        const step = e.shiftKey ? KEYBOARD_PAN_STEP_LARGE : KEYBOARD_PAN_STEP;
        if (e.key === 'ArrowLeft') {
          e.preventDefault();
          this.hasUserPanned = true;
          this._setScroll(this.host.scrollLeft - step, this.host.scrollTop);
          this._captureSavedState();
          this.updateScrollCues();
          return;
        }
        if (e.key === 'ArrowRight') {
          e.preventDefault();
          this.hasUserPanned = true;
          this._setScroll(this.host.scrollLeft + step, this.host.scrollTop);
          this._captureSavedState();
          this.updateScrollCues();
          return;
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          this.hasUserPanned = true;
          this._setScroll(this.host.scrollLeft, this.host.scrollTop - step);
          this._captureSavedState();
          this.updateScrollCues();
          return;
        }
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          this.hasUserPanned = true;
          this._setScroll(this.host.scrollLeft, this.host.scrollTop + step);
          this._captureSavedState();
          this.updateScrollCues();
          return;
        }
      }

      if (e.key === '+' || e.key === '=') {
        e.preventDefault();
        this.zoomIn();
      } else if (e.key === '-' || e.key === '_') {
        e.preventDefault();
        this.zoomOut();
      } else if (e.key === 'f' || e.key === 'F') {
        e.preventDefault();
        this.setFit();
      } else if (e.key === '1') {
        e.preventDefault();
        this.setActualSize();
      } else if (e.key === '0' || e.key === 'Home') {
        e.preventDefault();
        this.resetView();
      }
    };
    this.pane.addEventListener('keydown', this._onPaneKeyDown);

    // Document-level modal Escape and Tab containment while expanded
    this._onDocumentKeyDown = (e) => {
      if (!this.expanded || e.isComposing || e.defaultPrevented) return;
      if (this._handleExpandedTab(e)) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key !== 'Escape') return;
      if (shouldIgnoreKeyboardTarget(e.target) && !allowsExpandedEscapeTarget(e.target)) return;
      e.preventDefault();
      this.setExpanded(false, { restoreFocus: true });
    };
    document.addEventListener('keydown', this._onDocumentKeyDown);

    // Defensive focus containment if focus somehow moves outside #preview-pane while expanded
    this._onDocumentFocusIn = (e) => {
      if (!this.expanded) return;
      const target = e.target;
      if (!target || target === document || target === this.pane || this.pane.contains(target)) {
        return;
      }
      this._ensureFocusInExpandedPane();
    };
    document.addEventListener('focusin', this._onDocumentFocusIn);
  }
}
