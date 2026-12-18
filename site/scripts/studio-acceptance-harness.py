#!/usr/bin/env python3
"""
Deterministic, zero-mock Product Integration QA Acceptance Harness for PUML Studio.

Runs strictly ONE headless browser engine per invocation (--engine chromium | webkit)
against a served PUML site (typically under the GitHub Pages subpath, e.g.
http://127.0.0.1:PORT/puml/), verifies every P1/P2 product acceptance invariant,
saves a structured JSON receipt + labeled screenshots into --out-dir, and exits
non-zero on ANY regression.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any
from urllib.parse import urljoin, urlparse

from playwright.sync_api import Browser, Page, sync_playwright


# ---------------------------------------------------------------------------
# Color parsing & WCAG 2.1 contrast helper injected into page.evaluate calls
# ---------------------------------------------------------------------------

EVAL_CONTRAST_JS = r"""(specs) => {
  function parseColor(str) {
    if (!str || str === 'transparent' || str === 'none') return null;
    let m = str.match(/rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+%?))?\s*\)/i);
    if (m) {
      let a = 1;
      if (m[4] !== undefined) {
        a = m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
      }
      return { r: Number(m[1]), g: Number(m[2]), b: Number(m[3]), a };
    }
    m = str.match(/color\(\s*srgb\s+([\d.eE+-]+)\s+([\d.eE+-]+)\s+([\d.eE+-]+)(?:\s*\/\s*([\d.eE+-]+%?))?\s*\)/i);
    if (m) {
      let a = 1;
      if (m[4] !== undefined) {
        a = m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
      }
      return {
        r: Math.max(0, Math.min(255, Number(m[1]) * 255)),
        g: Math.max(0, Math.min(255, Number(m[2]) * 255)),
        b: Math.max(0, Math.min(255, Number(m[3]) * 255)),
        a,
      };
    }
    try {
      const c = document.createElement('canvas');
      c.width = 1;
      c.height = 1;
      const ctx = c.getContext('2d', { willReadFrequently: true });
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = str;
      ctx.fillRect(0, 0, 1, 1);
      const d = ctx.getImageData(0, 0, 1, 1).data;
      if (d[3] === 0) return { r: 0, g: 0, b: 0, a: 0 };
      return { r: d[0], g: d[1], b: d[2], a: d[3] / 255 };
    } catch {
      return null;
    }
  }

  function composite(fg, bg) {
    const a = Math.max(0, Math.min(1, fg.a));
    return {
      r: fg.r * a + bg.r * (1 - a),
      g: fg.g * a + bg.g * (1 - a),
      b: fg.b * a + bg.b * (1 - a),
      a: 1,
    };
  }

  function effectiveBg(el) {
    const layers = [];
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const cs = getComputedStyle(cur);
      const bg = parseColor(cs.backgroundColor);
      if (bg && bg.a > 0) layers.push(bg);
      if (bg && bg.a >= 0.999) break;
      cur = cur.parentElement;
    }
    let out = { r: 255, g: 255, b: 255, a: 1 };
    const htmlBg = parseColor(getComputedStyle(document.documentElement).backgroundColor);
    const bodyBg = parseColor(getComputedStyle(document.body).backgroundColor);
    if (htmlBg && htmlBg.a >= 0.999) out = htmlBg;
    if (bodyBg && bodyBg.a >= 0.999) out = bodyBg;
    for (let i = layers.length - 1; i >= 0; i--) {
      out = composite(layers[i], out);
    }
    return out;
  }

  function relLum(c) {
    const lin = (v) => {
      const s = Math.max(0, Math.min(255, v)) / 255;
      return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    };
    return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
  }

  function ratio(fg, bg) {
    const l1 = relLum(fg);
    const l2 = relLum(bg);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  }

  function toHex(c) {
    return '#' + [c.r, c.g, c.b]
      .map((v) => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, '0'))
      .join('');
  }

  function findFirstVisible(sel) {
    for (const el of document.querySelectorAll(sel)) {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden') {
        return el;
      }
    }
    return null;
  }

  const results = [];
  for (const spec of specs) {
    const bgEl = findFirstVisible(spec.bgSelector || spec.selector);
    const fgEl = findFirstVisible(spec.fgSelector || spec.selector);
    if (!bgEl || !fgEl) {
      results.push({
        label: spec.label || spec.selector,
        selector: spec.selector,
        found: false,
        bgFound: Boolean(bgEl),
        fgFound: Boolean(fgEl),
      });
      continue;
    }
    const bg = effectiveBg(bgEl);
    const fgCs = getComputedStyle(fgEl);
    let fg = parseColor(fgCs.color);
    if (!fg) {
      results.push({
        label: spec.label || spec.selector,
        selector: spec.selector,
        found: false,
        error: `unparseable color: ${fgCs.color}`,
      });
      continue;
    }
    const opacity = parseFloat(fgCs.opacity || '1');
    if (opacity < 1) fg = { ...fg, a: fg.a * opacity };
    const effFg = composite(fg, bg);
    const cr = ratio(effFg, bg);
    const bgLum = relLum(bg);
    const fontSize = parseFloat(fgCs.fontSize || '14');
    const fontWeight = parseInt(fgCs.fontWeight || '400', 10) || 400;
    const minRatio = spec.minRatio ?? 4.5;
    results.push({
      label: spec.label || spec.selector,
      selector: spec.selector,
      found: true,
      text: (fgEl.innerText || fgEl.value || '').trim().slice(0, 48),
      fg: toHex(effFg),
      bg: toHex(bg),
      rawBg: getComputedStyle(bgEl).backgroundColor,
      bgLuminance: Number(bgLum.toFixed(4)),
      opacity,
      fontSize,
      fontWeight,
      contrast: Number(cr.toFixed(2)),
      minRatio,
      passed: cr >= minRatio,
    });
  }
  return results;
}"""


# ---------------------------------------------------------------------------
# Check recorder & structured receipt builder
# ---------------------------------------------------------------------------

class CheckRecorder:
    def __init__(self, engine: str):
        self.engine = engine
        self.checks: list[dict[str, Any]] = []
        self.screenshots: dict[str, str] = {}

    def record(
        self,
        check_id: str,
        category: str,
        passed: bool,
        details: Any = None,
        error: str | None = None,
    ) -> bool:
        entry = {
            "id": check_id,
            "category": category,
            "passed": bool(passed),
            "details": details,
            "error": None if passed else (error or "assertion failed"),
        }
        self.checks.append(entry)
        tag = "PASS" if passed else "FAIL"
        suffix = f" :: {entry['error']}" if not passed else ""
        print(f"[{self.engine}] [{tag}] {category}/{check_id}{suffix}", flush=True)
        return bool(passed)

    def screenshot(self, page: Page, ss_dir: Path, key: str, full_page: bool = False) -> str:
        path = ss_dir / f"{self.engine}_{key}.png"
        page.screenshot(path=str(path), full_page=full_page)
        self.screenshots[key] = str(path)
        return str(path)

    @property
    def failures(self) -> list[dict[str, Any]]:
        return [c for c in self.checks if not c["passed"]]

    @property
    def overall_passed(self) -> bool:
        return len(self.checks) > 0 and len(self.failures) == 0


# ---------------------------------------------------------------------------
# Browser discovery & launch
# ---------------------------------------------------------------------------

def _discover_cached_executable(engine: str) -> str | None:
    cache_roots = []
    if os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        cache_roots.append(Path(os.environ["PLAYWRIGHT_BROWSERS_PATH"]))
    cache_roots.extend([
        Path.home() / "Library" / "Caches" / "ms-playwright",
        Path.home() / ".cache" / "ms-playwright",
    ])

    candidates: list[tuple[int, Path]] = []
    for root in cache_roots:
        if not root.is_dir():
            continue
        if engine == "chromium":
            patterns = [
                ("chromium_headless_shell-*", "chrome-headless-shell-*/chrome-headless-shell"),
                ("chromium_headless_shell-*", "chrome-linux/headless_shell"),
                ("chromium-*", "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"),
                ("chromium-*", "chrome-linux/chrome"),
            ]
        else:
            patterns = [
                ("webkit-*", "pw_run.sh"),
            ]
        for dir_glob, rel_glob in patterns:
            for d in root.glob(dir_glob):
                m = re.search(r"-(\d+)$", d.name)
                rev = int(m.group(1)) if m else 0
                for exe in d.glob(rel_glob):
                    if exe.is_file() and os.access(exe, os.X_OK):
                        candidates.append((rev, exe))
    if not candidates:
        return None
    candidates.sort(key=lambda item: item[0], reverse=True)
    return str(candidates[0][1])


def launch_browser(p: Any, engine: str, executable_path: str | None) -> tuple[Browser, str]:
    browser_type = p.chromium if engine == "chromium" else p.webkit
    env_key = "PUML_CHROMIUM_EXECUTABLE" if engine == "chromium" else "PUML_WEBKIT_EXECUTABLE"
    explicit = executable_path or os.environ.get(env_key)
    if explicit:
        browser = browser_type.launch(headless=True, executable_path=explicit)
        return browser, explicit

    default_exe = browser_type.executable_path
    if default_exe and Path(default_exe).exists():
        browser = browser_type.launch(headless=True)
        return browser, default_exe

    discovered = _discover_cached_executable(engine)
    if discovered:
        browser = browser_type.launch(headless=True, executable_path=discovered)
        return browser, discovered

    browser = browser_type.launch(headless=True)
    return browser, default_exe or "playwright-default"


# ---------------------------------------------------------------------------
# Common DOM & SVG helpers
# ---------------------------------------------------------------------------

def tab_keys(engine: str) -> tuple[str, str]:
    if engine == "webkit":
        return ("Alt+Tab", "Alt+Shift+Tab")
    return ("Tab", "Shift+Tab")


def wait_two_frames(page: Page) -> None:
    page.evaluate("() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")


def wait_for_preview_settled(page: Page, timeout_ms: int = 20000) -> None:
    page.wait_for_function(
        """() => {
          const host = document.getElementById('preview-host');
          const status = document.getElementById('preview-status-text');
          if (!host || !status) return false;
          if (host.getAttribute('aria-busy') === 'true') return false;
          const txt = status.textContent || '';
          if (/starting|loading|Updating|Resolving/i.test(txt)) return false;
          return Boolean(host.querySelector('#preview-stage > svg') || host.querySelector('.preview-placeholder'));
        }""",
        timeout=timeout_ms,
    )
    wait_two_frames(page)


def set_editor_source(page: Page, text: str, click_render: bool = True) -> None:
    tb = page.get_by_role("textbox", name="Diagram source")
    tb.click()
    tb.fill(text)
    if click_render:
        page.locator("#render-btn").click()


def select_all_in_editor(page: Page) -> None:
    tb = page.get_by_role("textbox", name="Diagram source")
    tb.click()
    page.keyboard.press("Meta+a" if sys.platform == "darwin" else "Control+a")
    wait_two_frames(page)
    if page.locator(".cm-selectionBackground").count() == 0:
        page.keyboard.press("ControlOrMeta+a")
        wait_two_frames(page)


def extract_svg_text_nodes(svg_bytes: bytes) -> list[str]:
    try:
        root = ET.fromstring(svg_bytes.decode("utf-8", errors="replace"))
    except ET.ParseError:
        return []
    out: list[str] = []
    for elem in root.iter():
        if elem.tag.endswith("}text") or elem.tag == "text":
            txt = "".join(elem.itertext()).strip()
            if txt:
                out.append(txt)
    return out


def svg_texts_match(texts: list[str], token: str) -> bool:
    if any(t == token for t in texts):
        return True
    joined = re.sub(r"\s+", " ", " ".join(texts)).strip()
    if len(token) == 1:
        return bool(re.search(rf"(?<!\w){re.escape(token)}(?!\w)", joined))
    return token in joined


def check_heading_hierarchy(headings: list[dict[str, Any]]) -> tuple[bool, str | None]:
    if not headings:
        return False, "no headings found"
    levels = [int(h["tag"][1]) for h in headings if re.fullmatch(r"h[1-6]", h["tag"])]
    if not levels:
        return False, "no valid heading tags"
    if levels[0] != 1:
        return False, f"first heading is h{levels[0]}, expected h1"
    h1_count = sum(1 for lv in levels if lv == 1)
    if h1_count != 1:
        return False, f"expected exactly 1 h1, got {h1_count}"
    for prev, curr in zip(levels, levels[1:]):
        if curr > prev + 1:
            return False, f"skipped heading level: h{prev} -> h{curr}"
    return True, None


def verify_skip_link_and_landmarks(
    page: Page,
    engine: str,
    recorder: CheckRecorder,
    ss_dir: Path,
    prefix: str,
    category: str,
) -> dict[str, Any]:
    tab_key, _ = tab_keys(engine)
    structure = page.evaluate("""() => {
      const mains = [...document.querySelectorAll('main')];
      const headings = [...document.querySelectorAll('h1,h2,h3,h4,h5,h6')].map((h) => ({
        tag: h.tagName.toLowerCase(),
        text: h.textContent.trim().slice(0, 60),
      }));
      const skip = document.querySelector('a.skip-link[href="#main-content"]');
      return {
        mainCount: mains.length,
        mainId: mains[0]?.id || null,
        mainTabIndex: mains[0]?.getAttribute('tabindex'),
        hasSkipLink: Boolean(skip),
        headings,
      };
    }""")

    recorder.record(
        f"{prefix}_main_landmark",
        category,
        structure["mainCount"] == 1 and structure["mainId"] == "main-content",
        {"mainCount": structure["mainCount"], "mainId": structure["mainId"]},
        f"expected 1 <main id='main-content'>, got count={structure['mainCount']} id={structure['mainId']!r}",
    )

    h_ok, h_err = check_heading_hierarchy(structure["headings"])
    recorder.record(
        f"{prefix}_heading_hierarchy",
        category,
        h_ok,
        {"headingCount": len(structure["headings"]), "headings": structure["headings"][:10]},
        h_err,
    )

    recorder.record(
        f"{prefix}_skip_link_present",
        category,
        structure["hasSkipLink"],
        {"hasSkipLink": structure["hasSkipLink"]},
        "missing a.skip-link[href='#main-content']",
    )

    skip_focus: dict[str, Any] = {}
    if structure["hasSkipLink"]:
        page.keyboard.press(tab_key)
        wait_two_frames(page)
        skip_focus = page.evaluate("""() => {
          const el = document.activeElement;
          const skip = document.querySelector('a.skip-link[href="#main-content"]');
          if (!el || !skip) return { isSkipFocused: false };
          const r = el.getBoundingClientRect();
          const cs = getComputedStyle(el);
          return {
            isSkipFocused: el === skip,
            activeTag: el.tagName,
            activeCls: el.className || '',
            activeHref: el.getAttribute('href'),
            rect: {
              x: Number(r.x.toFixed(1)),
              y: Number(r.y.toFixed(1)),
              w: Number(r.width.toFixed(1)),
              h: Number(r.height.toFixed(1)),
              right: Number(r.right.toFixed(1)),
              bottom: Number(r.bottom.toFixed(1)),
            },
            viewport: { w: window.innerWidth, h: window.innerHeight },
            outlineStyle: cs.outlineStyle,
            outlineWidth: parseFloat(cs.outlineWidth || '0'),
            opacity: parseFloat(cs.opacity || '1'),
            visibility: cs.visibility,
            clip: cs.clip,
          };
        }""")
        recorder.screenshot(page, ss_dir, f"{prefix}_skip_link_focus")

        r = skip_focus.get("rect") or {}
        vp = skip_focus.get("viewport") or {}
        revealed = (
            skip_focus.get("isSkipFocused") is True
            and r.get("w", 0) >= 40
            and r.get("h", 0) >= 20
            and r.get("x", -1) >= -0.5
            and r.get("y", -1) >= -0.5
            and r.get("right", 99999) <= vp.get("w", 0) + 0.5
            and r.get("bottom", 99999) <= vp.get("h", 0) + 0.5
            and skip_focus.get("opacity", 0) >= 0.9
            and skip_focus.get("visibility") != "hidden"
            and skip_focus.get("clip") != "rect(0px, 0px, 0px, 0px)"
        )
        outline_ok = (
            skip_focus.get("outlineStyle") not in (None, "none")
            and skip_focus.get("outlineWidth", 0) >= 2.0
        )
        recorder.record(
            f"{prefix}_skip_link_first_tab_reveal",
            category,
            revealed and outline_ok,
            skip_focus,
            (
                "skip-link was not the first focusable element, did not reveal cleanly, "
                f"or lacked >=2px outline: {skip_focus}"
            ),
        )

        page.keyboard.press("Enter")
        wait_two_frames(page)
        after_enter = page.evaluate("""() => {
          const el = document.activeElement;
          const main = document.getElementById('main-content');
          return {
            movedToMain: Boolean(main && el === main),
            activeTag: el?.tagName || null,
            activeId: el?.id || null,
          };
        }""")
        skip_focus["afterEnter"] = after_enter
        recorder.record(
            f"{prefix}_skip_link_moves_focus_to_main",
            category,
            after_enter["movedToMain"],
            after_enter,
            f"activating skip-link did not move focus to #main-content (got {after_enter})",
        )

    return {"structure": structure, "skipFocus": skip_focus}


def measure_preview_svg(page: Page) -> dict[str, Any]:
    return page.evaluate("""() => {
      const host = document.getElementById('preview-host');
      const bar = document.getElementById('preview-viewport-bar');
      const readout = document.getElementById('zoom-readout');
      const svg = host?.querySelector('#preview-stage > svg');
      const stageCount = document.querySelectorAll('#preview-stage').length;
      const docOverflow = document.documentElement.scrollWidth - window.innerWidth;
      const barOverflow = bar ? bar.scrollWidth - bar.clientWidth : null;
      if (!svg) {
        return {
          hasSvg: false,
          stageCount,
          readout: readout?.textContent?.trim() || null,
          status: document.getElementById('preview-status-text')?.textContent?.trim() || null,
          docOverflow,
          barOverflow,
          placeholder: host?.querySelector('.preview-placeholder')?.innerText?.trim() || null,
          pagePickerHidden: document.getElementById('page-picker')?.hidden,
        };
      }
      const vbStr = svg.getAttribute('viewBox') || '';
      const vb = vbStr.trim().split(/[\\s,]+/).map(Number);
      const svgRect = svg.getBoundingClientRect();
      const hostRect = host.getBoundingClientRect();
      const scale = vb[2] > 0 ? svgRect.width / vb[2] : 1;
      const texts = [...svg.querySelectorAll('text')]
        .filter((t) => t.textContent && t.textContent.trim());
      const fontSizes = [];
      const allTextValues = [];
      const labelBoxes = {};
      for (const t of texts) {
        const txt = t.textContent.trim();
        allTextValues.push(txt);
        const fsAttr = parseFloat(t.getAttribute('font-size') || '0');
        const fsComp = parseFloat(getComputedStyle(t).fontSize || '0');
        const fs = fsAttr || fsComp;
        if (fs > 0) fontSizes.push(fs);
        const r = t.getBoundingClientRect();
        if (!(txt in labelBoxes)) {
          labelBoxes[txt] = {
            left: Number(r.left.toFixed(1)),
            right: Number(r.right.toFixed(1)),
            top: Number(r.top.toFixed(1)),
            bottom: Number(r.bottom.toFixed(1)),
            w: Number(r.width.toFixed(1)),
            h: Number(r.height.toFixed(1)),
            visibleX: r.left >= hostRect.left - 1.5 && r.right <= hostRect.right + 1.5,
            intersectsX: r.right > hostRect.left + 1 && r.left < hostRect.right - 1,
            intersectsY: r.bottom > hostRect.top + 1 && r.top < hostRect.bottom - 1,
          };
        }
      }
      const minAttrFont = fontSizes.length ? Math.min(...fontSizes) : null;
      const minLabelPx = minAttrFont ? Number((minAttrFont * scale).toFixed(2)) : null;
      const node13Px = Number((13 * scale).toFixed(2));
      return {
        hasSvg: true,
        stageCount,
        stageSvgCount: host.querySelectorAll('#preview-stage > svg').length,
        viewBox: vbStr,
        svgIntrinsicW: vb[2] || null,
        svgIntrinsicH: vb[3] || null,
        svgRenderedW: Number(svgRect.width.toFixed(1)),
        svgRenderedH: Number(svgRect.height.toFixed(1)),
        hostClientW: host.clientWidth,
        hostClientH: host.clientHeight,
        hostScrollW: host.scrollWidth,
        hostScrollH: host.scrollHeight,
        hostRect: {
          left: Number(hostRect.left.toFixed(1)),
          right: Number(hostRect.right.toFixed(1)),
          top: Number(hostRect.top.toFixed(1)),
          bottom: Number(hostRect.bottom.toFixed(1)),
        },
        scale: Number(scale.toFixed(4)),
        readout: readout?.textContent?.trim() || null,
        fitPressed: document.getElementById('zoom-fit-btn')?.getAttribute('aria-pressed'),
        actualPressed: document.getElementById('zoom-actual-btn')?.getAttribute('aria-pressed'),
        expandPressed: document.getElementById('preview-expand-btn')?.getAttribute('aria-pressed'),
        node13Px,
        minAttrFont,
        minLabelPx,
        scrollLeft: Math.round(host.scrollLeft),
        scrollTop: Math.round(host.scrollTop),
        pannable: host.getAttribute('data-pannable'),
        cues: {
          left: host.getAttribute('data-scroll-left'),
          right: host.getAttribute('data-scroll-right'),
          top: host.getAttribute('data-scroll-top'),
          bottom: host.getAttribute('data-scroll-bottom'),
        },
        docOverflow,
        barOverflow,
        status: document.getElementById('preview-status-text')?.textContent?.trim() || null,
        pagePickerHidden: document.getElementById('page-picker')?.hidden,
        pagePickerDisabled: document.getElementById('page-picker')?.disabled,
        pagePickerOptions: [...(document.getElementById('page-picker')?.options || [])].map((o) => o.text),
        downloadDisabled: Boolean(document.getElementById('download-btn')?.disabled),
        diagnosticsHidden: Boolean(document.getElementById('diagnostics-panel')?.hidden),
        texts: allTextValues,
        joinedText: allTextValues.join(' ').replace(/\\s+/g, ' ').trim(),
        labelBoxes,
      };
    }""")


def measure_layout_and_controls(page: Page, expected_w: int, expected_h: int) -> dict[str, Any]:
    return page.evaluate("""({ expectedW, expectedH }) => {
      const vw = window.innerWidth;
      const docOverflow = document.documentElement.scrollWidth - vw;
      const boxOf = (el) => {
        const r = el.getBoundingClientRect();
        return {
          x: Number(r.x.toFixed(1)),
          y: Number(r.y.toFixed(1)),
          w: Number(r.width.toFixed(1)),
          h: Number(r.height.toFixed(1)),
          right: Number(r.right.toFixed(1)),
          clippedViewport: r.left < -0.5 || r.right > vw + 0.5,
        };
      };
      const headers = [...document.querySelectorAll('.editor-shell .pane > header')].map((h) => ({
        paneId: h.parentElement?.id || null,
        clientW: h.clientWidth,
        scrollW: h.scrollWidth,
        overflowX: h.scrollWidth - h.clientWidth,
        box: boxOf(h),
      }));
      const bar = document.getElementById('preview-viewport-bar');
      const barInfo = bar ? {
        clientW: bar.clientWidth,
        scrollW: bar.scrollWidth,
        overflowX: bar.scrollWidth - bar.clientWidth,
        box: boxOf(bar),
      } : null;

      const selectors = [
        '#example-picker', '#reset-btn', '#copy-btn',
        '#page-picker', '#frontend-picker', '#render-btn', '#download-btn',
        '.preview-jump:not(.source-jump)', '#source-jump-link',
        '#zoom-out-btn', '#zoom-in-btn', '#zoom-fit-btn', '#zoom-actual-btn',
        '#preview-reset-btn', '#preview-expand-btn',
      ];
      const controls = {};
      for (const sel of selectors) {
        const el = document.querySelector(sel);
        if (!el) continue;
        const r = el.getBoundingClientRect();
        const visible = r.width > 0 && r.height > 0 && getComputedStyle(el).display !== 'none' && !el.hidden;
        if (!visible) continue;
        const parent = el.closest('header, .preview-viewport-bar');
        const pRect = parent ? parent.getBoundingClientRect() : null;
        controls[sel] = {
          ...boxOf(el),
          clippedParent: pRect ? (r.left < pRect.left - 0.5 || r.right > pRect.right + 0.5) : false,
        };
      }
      return {
        viewport: { vw, vh: window.innerHeight, expectedW, expectedH },
        docOverflow,
        headers,
        barInfo,
        controls,
      };
    }""", {"expectedW": expected_w, "expectedH": expected_h})


def eval_contrast(page: Page, specs: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return page.evaluate(EVAL_CONTRAST_JS, specs)


def attach_error_collectors(page: Page) -> dict[str, list[Any]]:
    bag: dict[str, list[Any]] = {
        "consoleErrors": [],
        "pageErrors": [],
        "failedReqs": [],
        "responses": [],
    }
    page.on("console", lambda m: bag["consoleErrors"].append(m.text) if m.type == "error" else None)
    page.on("pageerror", lambda e: bag["pageErrors"].append(str(e)))
    page.on("requestfailed", lambda r: bag["failedReqs"].append({"url": r.url, "failure": r.failure}))
    page.on("response", lambda r: bag["responses"].append({"url": r.url, "status": r.status}))
    return bag


# ---------------------------------------------------------------------------
# Section 1: Landing (/) & Studio (/editor/) cold load + skip link + landmarks
# ---------------------------------------------------------------------------

def run_cold_load_and_skip_links(
    browser: Browser,
    base_url: str,
    editor_url: str,
    engine: str,
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "cold_load"
    telemetry: dict[str, Any] = {"landing": {}, "studio": {}}

    # 1a. Landing page (dark & light)
    for scheme in ("dark", "light"):
        ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme=scheme)
        try:
            page = ctx.new_page()
            page.set_default_timeout(timeout_ms)
            bag = attach_error_collectors(page)

            resp = page.goto(base_url, wait_until="networkidle")
            page.wait_for_function(
                """() => Boolean(document.querySelector('[data-hero-render] svg'))
                  && document.querySelector('[data-stat="examples"]')?.textContent?.trim() !== '·'""",
                timeout=timeout_ms,
            )
            wait_two_frames(page)

            # Trigger lazy featured gallery images, then return to top before skip-link test
            page.evaluate("() => window.scrollTo(0, document.body.scrollHeight)")
            page.wait_for_timeout(400)
            page.evaluate("() => window.scrollTo(0, 0)")
            wait_two_frames(page)

            bad_http = [r for r in bag["responses"] if r["status"] >= 400]
            http_status = resp.status if resp else None
            recorder.record(
                f"landing_{scheme}_http_and_clean_runtime",
                cat,
                http_status == 200
                and not bag["consoleErrors"]
                and not bag["pageErrors"]
                and not bag["failedReqs"]
                and not bad_http,
                {
                    "httpStatus": http_status,
                    "consoleErrors": bag["consoleErrors"],
                    "pageErrors": bag["pageErrors"],
                    "failedReqs": bag["failedReqs"],
                    "badHttp": bad_http,
                },
                f"landing ({scheme}) had HTTP/runtime errors",
            )

            home_info = page.evaluate("""() => {
              const rawBackticks = /`\\.puml`/.test(document.body.innerText);
              const pumlCodeCount = [...document.querySelectorAll('main code')]
                .filter((c) => c.textContent.trim() === '.puml').length;
              const featuredImgs = [...document.querySelectorAll('[data-featured-gallery] img')].map((img) => ({
                complete: img.complete,
                naturalWidth: img.naturalWidth,
                src: img.src,
              }));
              return {
                docOverflow: document.documentElement.scrollWidth - window.innerWidth,
                heroSvg: Boolean(document.querySelector('[data-hero-render] svg')),
                rawBackticks,
                pumlCodeCount,
                featuredCount: featuredImgs.length,
                featuredLoaded: featuredImgs.filter((i) => i.complete && i.naturalWidth > 0).length,
              };
            }""")
            recorder.record(
                f"landing_{scheme}_content_and_layout",
                cat,
                home_info["docOverflow"] == 0
                and home_info["heroSvg"]
                and not home_info["rawBackticks"]
                and home_info["pumlCodeCount"] >= 2
                and home_info["featuredCount"] > 0
                and home_info["featuredLoaded"] == home_info["featuredCount"],
                home_info,
                f"landing ({scheme}) content/overflow regression: {home_info}",
            )

            recorder.screenshot(page, ss_dir, f"home_1440x900_{scheme}", full_page=(scheme == "light"))

            # Homepage WCAG contrast checks (both dark & light)
            home_contrast = eval_contrast(page, [
                {"label": "tag_good", "selector": ".tag.good", "minRatio": 4.5},
                {"label": "tag_default", "selector": ".tag:not(.good):not(.warn)", "minRatio": 4.5},
                {"label": "tag_warn", "selector": ".tag.warn", "minRatio": 4.5},
                {"label": "stat_k_text_mute", "selector": ".stat .k", "minRatio": 4.5},
                {"label": "site_footer_text_mute", "selector": ".site-footer", "minRatio": 4.5},
                {"label": "site_footer_link", "selector": ".site-footer a", "minRatio": 4.5},
                {"label": "hero_lede", "selector": ".hero p.lede", "minRatio": 4.5},
                {"label": "nav_link", "selector": ".nav-links a", "minRatio": 4.5},
                {"label": "feature_body", "selector": ".feature p", "minRatio": 4.5},
            ])
            for sample in home_contrast:
                recorder.record(
                    f"contrast_home_{scheme}_{sample['label']}",
                    "contrast",
                    bool(sample.get("found") and sample.get("passed")),
                    sample,
                    f"home {scheme} {sample['label']} failed contrast >= {sample.get('minRatio', 4.5)}: {sample}",
                )

            skip_res = None
            if scheme == "dark":
                skip_res = verify_skip_link_and_landmarks(page, engine, recorder, ss_dir, "home", cat)

            telemetry["landing"][scheme] = {
                "httpStatus": http_status,
                "info": home_info,
                "contrast": home_contrast,
                "skipAndLandmarks": skip_res,
            }
        finally:
            ctx.close()

    # 1b. Studio (/editor/) cold load under subpath
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="dark")
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        bag = attach_error_collectors(page)

        resp = page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        bad_http = [r for r in bag["responses"] if r["status"] >= 400]
        http_status = resp.status if resp else None
        recorder.record(
            "studio_cold_load_http_and_clean_runtime",
            cat,
            http_status == 200
            and not bag["consoleErrors"]
            and not bag["pageErrors"]
            and not bag["failedReqs"]
            and not bad_http,
            {
                "httpStatus": http_status,
                "finalUrl": page.url,
                "consoleErrors": bag["consoleErrors"],
                "pageErrors": bag["pageErrors"],
                "failedReqs": bag["failedReqs"],
                "badHttp": bad_http,
            },
            "Studio /editor/ cold load had HTTP/console/page/network errors",
        )

        # Verify required subpath assets resolved under base_url with HTTP 200
        resp_by_path: dict[str, list[int]] = {}
        for r in bag["responses"]:
            p = urlparse(r["url"]).path
            resp_by_path.setdefault(p, []).append(r["status"])

        asset_checks = {}
        for rel_asset in manifest["requiredColdLoadAssets"]:
            expected_url = urljoin(base_url, rel_asset)
            expected_path = urlparse(expected_url).path
            statuses = resp_by_path.get(expected_path, [])
            ok = 200 in statuses and all(s < 400 for s in statuses)
            asset_checks[rel_asset] = {"expectedUrl": expected_url, "statuses": statuses, "ok": ok}
            recorder.record(
                f"studio_subpath_asset_{re.sub(r'[^a-zA-Z0-9]+', '_', rel_asset)}",
                cat,
                ok,
                asset_checks[rel_asset],
                f"expected HTTP 200 for {expected_url}, observed statuses={statuses}",
            )

        recorder.screenshot(page, ss_dir, "studio_default_1440x900_dark")
        default_metrics = measure_preview_svg(page)
        default_spec = manifest["defaultDiagram"]
        default_texts_ok = all(
            svg_texts_match(default_metrics.get("texts", []), tok)
            for tok in default_spec["expectedTexts"]
        )
        default_label_ok = (default_metrics.get("minLabelPx") or 0) >= default_spec["minLabelPx"]
        recorder.record(
            "studio_default_diagram_readable",
            "examples",
            bool(
                default_metrics.get("hasSvg")
                and default_texts_ok
                and default_label_ok
                and not default_metrics.get("downloadDisabled")
                and default_metrics.get("diagnosticsHidden")
            ),
            {
                "texts": default_metrics.get("texts"),
                "minLabelPx": default_metrics.get("minLabelPx"),
                "scale": default_metrics.get("scale"),
                "readout": default_metrics.get("readout"),
                "downloadDisabled": default_metrics.get("downloadDisabled"),
            },
            f"default diagram failed readability or content checks: minLabelPx={default_metrics.get('minLabelPx')}, texts={default_metrics.get('texts')}",
        )

        skip_res = verify_skip_link_and_landmarks(page, engine, recorder, ss_dir, "studio", cat)

        telemetry["studio"] = {
            "httpStatus": http_status,
            "assets": asset_checks,
            "skipAndLandmarks": skip_res,
            "defaultDiagram": default_metrics,
        }
    finally:
        ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 2: Real examples, multi-block, newpage, @startpicouml, subpath !include
# ---------------------------------------------------------------------------

def run_examples_multiblock_picouml_include(
    browser: Browser,
    base_url: str,
    editor_url: str,
    engine: str,
    fixtures: dict[str, str],
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "examples_multiblock_picouml_include"
    telemetry: dict[str, Any] = {}
    tab_key, shift_tab_key = tab_keys(engine)

    ctx = browser.new_context(
        viewport={"width": 1440, "height": 900},
        color_scheme="dark",
        accept_downloads=True,
    )
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        bag = attach_error_collectors(page)

        page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        # 2a. Wide deployment (dep05): auto readable, Fit, 100%, +/-, Reset view, canonical SVG invariance
        dep05_spec = manifest["repoFixtures"]["dep05"]
        page.locator("#example-picker").select_option(dep05_spec["exampleId"])
        page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)

        dep05_auto = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "dep05_auto_1440x900_dark")
        cdn_box = dep05_auto.get("labelBoxes", {}).get("CDN", {})
        recorder.record(
            "dep05_auto_opens_readable",
            cat,
            bool(
                dep05_auto.get("hasSvg")
                and (dep05_auto.get("node13Px") or 0) >= dep05_spec["minNode13Px"]
                and (dep05_auto.get("minLabelPx") or 0) >= dep05_spec["minLabelPx"]
                and dep05_auto.get("scrollTop") == 0
                and cdn_box.get("visibleX") is True
                and dep05_auto.get("pannable") == "true"
            ),
            {
                "scale": dep05_auto.get("scale"),
                "readout": dep05_auto.get("readout"),
                "node13Px": dep05_auto.get("node13Px"),
                "minLabelPx": dep05_auto.get("minLabelPx"),
                "scrollLeft": dep05_auto.get("scrollLeft"),
                "scrollTop": dep05_auto.get("scrollTop"),
                "cdnBox": cdn_box,
            },
            f"dep05 did not auto-open readable/centered on CDN: node13Px={dep05_auto.get('node13Px')}, cdnBox={cdn_box}",
        )

        # Fit mode + download
        page.locator("#zoom-fit-btn").click()
        wait_two_frames(page)
        dep05_fit = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "dep05_fit_1440x900_dark")
        fit_pct = int(re.sub(r"[^\d]", "", dep05_fit.get("readout") or "0") or "0")
        cues = dep05_fit.get("cues") or {}
        recorder.record(
            "dep05_fit_mode",
            cat,
            bool(
                dep05_fit.get("fitPressed") == "true"
                and dep05_fit.get("actualPressed") == "false"
                and dep05_fit.get("hostScrollW", 9999) <= dep05_fit.get("hostClientW", 0) + 1
                and dep05_fit.get("hostScrollH", 9999) <= dep05_fit.get("hostClientH", 0) + 1
                and dep05_fit.get("scrollLeft") == 0
                and dep05_fit.get("scrollTop") == 0
                and all(cues.get(k) == "false" for k in ("left", "right", "top", "bottom"))
                and 0 < fit_pct < 100
            ),
            {"readout": dep05_fit.get("readout"), "cues": cues, "scroll": (dep05_fit.get("scrollLeft"), dep05_fit.get("scrollTop"))},
            f"dep05 Fit mode failed: {dep05_fit.get('readout')} cues={cues}",
        )

        with page.expect_download() as dl_fit_info:
            page.locator("#download-btn").click()
        svg_fit_bytes = Path(dl_fit_info.value.path()).read_bytes()

        # 100% actual size
        page.locator("#zoom-actual-btn").click()
        wait_two_frames(page)
        dep05_100 = measure_preview_svg(page)
        recorder.record(
            "dep05_actual_100_mode",
            cat,
            bool(
                dep05_100.get("actualPressed") == "true"
                and dep05_100.get("fitPressed") == "false"
                and dep05_100.get("readout") == "100%"
                and abs((dep05_100.get("svgRenderedW") or 0) - (dep05_100.get("svgIntrinsicW") or 0)) <= 2
            ),
            {
                "readout": dep05_100.get("readout"),
                "svgRenderedW": dep05_100.get("svgRenderedW"),
                "svgIntrinsicW": dep05_100.get("svgIntrinsicW"),
            },
            f"dep05 100% mode failed: {dep05_100.get('readout')}",
        )

        # Zoom + to 125%, download, verify canonical byte-identical SVG vs Fit, then Zoom - back to 100%
        page.locator("#zoom-in-btn").click()
        wait_two_frames(page)
        dep05_125 = measure_preview_svg(page)
        with page.expect_download() as dl_125_info:
            page.locator("#download-btn").click()
        svg_125_bytes = Path(dl_125_info.value.path()).read_bytes()

        page.locator("#zoom-out-btn").click()
        wait_two_frames(page)
        dep05_back_100 = measure_preview_svg(page)

        recorder.record(
            "dep05_zoom_steps_and_canonical_svg_invariance",
            cat,
            bool(
                dep05_125.get("readout") == "125%"
                and dep05_back_100.get("readout") == "100%"
                and svg_fit_bytes == svg_125_bytes
                and b'viewBox="0 0 ' in svg_fit_bytes
                and b"CDN" in svg_fit_bytes
            ),
            {
                "readoutAfterPlus": dep05_125.get("readout"),
                "readoutAfterMinus": dep05_back_100.get("readout"),
                "identicalBytes": svg_fit_bytes == svg_125_bytes,
                "byteLen": len(svg_fit_bytes),
                "sha256": hashlib.sha256(svg_fit_bytes).hexdigest(),
            },
            "zoom +/- or Fit vs 125% canonical Download SVG invariance failed",
        )

        # Reset view (must restore readable top-content focal scroll without mutating source)
        src_before_reset_view = page.get_by_role("textbox", name="Diagram source").inner_text()
        page.locator("#preview-reset-btn").click()
        wait_two_frames(page)
        dep05_reset = measure_preview_svg(page)
        src_after_reset_view = page.get_by_role("textbox", name="Diagram source").inner_text()
        dep05_scroll_left = dep05_reset.get("scrollLeft", 0)
        recorder.record(
            "dep05_reset_view",
            cat,
            bool(
                dep05_reset.get("scrollTop") == 0
                and (dep05_reset.get("node13Px") or 0) >= dep05_spec["minNode13Px"]
                and dep05_reset.get("labelBoxes", {}).get("CDN", {}).get("visibleX") is True
                and src_before_reset_view == src_after_reset_view
            ),
            {"scrollLeft": dep05_scroll_left, "scrollTop": dep05_reset.get("scrollTop"), "readout": dep05_reset.get("readout")},
            "dep05 Reset view did not restore readable focal view cleanly",
        )

        # 2b. Complex class (14_nested_packages.puml) pasted directly after dep05
        class14_spec = manifest["repoFixtures"]["class14"]
        set_editor_source(page, fixtures["class14"])
        page.locator("#preview-stage > svg", has_text=class14_spec["waitText"]).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)
        class14_metrics = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "class14_after_dep05_1440x900_dark")

        c14_boxes = class14_metrics.get("labelBoxes", {})
        title_box = c14_boxes.get(class14_spec["titleText"], {})
        left_pkg_box = c14_boxes.get(class14_spec["leftPackageText"], {})
        left_cls_box = c14_boxes.get(class14_spec["leftClassText"], {})
        c14_scroll_left = class14_metrics.get("scrollLeft", 9999)
        scroll_reframed = c14_scroll_left <= class14_spec["maxReframedScrollLeft"] and (
            dep05_scroll_left < 250 or c14_scroll_left <= dep05_scroll_left - class14_spec["minScrollDropFromDep05"]
        )
        top_left_visible = (
            title_box.get("intersectsX") is True
            and title_box.get("intersectsY") is True
            and left_pkg_box.get("visibleX") is True
            and left_cls_box.get("visibleX") is True
        )
        recorder.record(
            "class14_pasted_after_dep05_reframes_cleanly",
            cat,
            bool(
                class14_metrics.get("hasSvg")
                and class14_metrics.get("scrollTop") == 0
                and scroll_reframed
                and top_left_visible
                and (class14_metrics.get("node13Px") or 0) >= class14_spec["minNode13Px"]
            ),
            {
                "dep05ScrollLeft": dep05_scroll_left,
                "class14ScrollLeft": c14_scroll_left,
                "class14ScrollTop": class14_metrics.get("scrollTop"),
                "titleBox": title_box,
                "titleFullyVisibleX": title_box.get("visibleX"),
                "leftPackageBox": left_pkg_box,
                "leftClassBox": left_cls_box,
            },
            f"class14 pasted after dep05 stayed stranded (scrollLeft={c14_scroll_left}, dep05={dep05_scroll_left}, titleBox={title_box})",
        )

        # 2c. Multi-block (tests/fixtures/structure/multi_three.puml) -> 3 selectable pages, distinct SVGs & downloads
        page.locator("#frontend-picker").select_option("auto")
        set_editor_source(page, fixtures["multi_three"])
        wait_for_preview_settled(page, timeout_ms)
        m3_spec = manifest["repoFixtures"]["multi_three"]["expectedPages"]
        m3_initial = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "multi_three_page1_1440x900_dark")

        expected_labels = [p["label"] for p in m3_spec]
        m3_picker_ok = (
            m3_initial.get("pagePickerHidden") is False
            and m3_initial.get("pagePickerDisabled") is False
            and m3_initial.get("pagePickerOptions") == expected_labels
        )
        recorder.record(
            "multi_three_page_picker_3_pages",
            cat,
            m3_picker_ok,
            {
                "hidden": m3_initial.get("pagePickerHidden"),
                "options": m3_initial.get("pagePickerOptions"),
                "expected": expected_labels,
            },
            f"multi_three expected 3 selectable pages {expected_labels}, got hidden={m3_initial.get('pagePickerHidden')} options={m3_initial.get('pagePickerOptions')}",
        )

        m3_page_results = []
        m3_hashes = set()
        if m3_picker_ok:
            for idx, page_spec in enumerate(m3_spec):
                page.locator("#page-picker").select_option(index=idx)
                wait_two_frames(page)
                pm = measure_preview_svg(page)
                if idx == 1:
                    recorder.screenshot(page, ss_dir, "multi_three_page2_1440x900_dark")
                with page.expect_download() as dl_info:
                    page.locator("#download-btn").click()
                dl_bytes = Path(dl_info.value.path()).read_bytes()
                dl_texts = extract_svg_text_nodes(dl_bytes)
                h = hashlib.sha256(dl_bytes).hexdigest()
                m3_hashes.add(h)

                dom_ok = (
                    pm.get("stageSvgCount") == 1
                    and all(svg_texts_match(pm.get("texts", []), tok) for tok in page_spec["mustContain"])
                    and all(not svg_texts_match(pm.get("texts", []), tok) for tok in page_spec["mustExclude"])
                )
                dl_ok = (
                    dl_info.value.suggested_filename == page_spec["filename"]
                    and all(svg_texts_match(dl_texts, tok) for tok in page_spec["mustContain"])
                    and all(not svg_texts_match(dl_texts, tok) for tok in page_spec["mustExclude"])
                )
                m3_page_results.append({
                    "page": idx + 1,
                    "filename": dl_info.value.suggested_filename,
                    "domTexts": pm.get("texts"),
                    "dlTexts": dl_texts,
                    "sha256": h,
                    "domOk": dom_ok,
                    "dlOk": dl_ok,
                })
        recorder.record(
            "multi_three_distinct_pages_and_downloads",
            cat,
            m3_picker_ok
            and len(m3_page_results) == 3
            and all(r["domOk"] and r["dlOk"] for r in m3_page_results)
            and len(m3_hashes) == 3,
            {"pages": m3_page_results, "distinctCount": len(m3_hashes)},
            f"multi_three per-page SVG or download mismatch: {m3_page_results}",
        )

        # 2d. newpage 2-page fixture -> 2 selectable pages & distinct downloads
        np_spec = manifest["inlineFixtures"]["newpage_two"]["expectedPages"]
        set_editor_source(page, fixtures["newpage_two"])
        wait_for_preview_settled(page, timeout_ms)
        np_initial = measure_preview_svg(page)
        np_expected_labels = [p["label"] for p in np_spec]
        np_picker_ok = (
            np_initial.get("pagePickerHidden") is False
            and np_initial.get("pagePickerOptions") == np_expected_labels
        )
        np_results = []
        np_hashes = set()
        if np_picker_ok:
            for idx, page_spec in enumerate(np_spec):
                page.locator("#page-picker").select_option(index=idx)
                wait_two_frames(page)
                pm = measure_preview_svg(page)
                with page.expect_download() as dl_info:
                    page.locator("#download-btn").click()
                dl_bytes = Path(dl_info.value.path()).read_bytes()
                dl_texts = extract_svg_text_nodes(dl_bytes)
                h = hashlib.sha256(dl_bytes).hexdigest()
                np_hashes.add(h)
                dom_ok = (
                    pm.get("stageSvgCount") == 1
                    and all(svg_texts_match(pm.get("texts", []), tok) for tok in page_spec["mustContain"])
                    and all(not svg_texts_match(pm.get("texts", []), tok) for tok in page_spec["mustExclude"])
                )
                dl_ok = (
                    dl_info.value.suggested_filename == page_spec["filename"]
                    and all(svg_texts_match(dl_texts, tok) for tok in page_spec["mustContain"])
                    and all(not svg_texts_match(dl_texts, tok) for tok in page_spec["mustExclude"])
                )
                np_results.append({
                    "page": idx + 1,
                    "filename": dl_info.value.suggested_filename,
                    "domOk": dom_ok,
                    "dlOk": dl_ok,
                    "sha256": h,
                })
        recorder.record(
            "newpage_two_distinct_pages_and_downloads",
            cat,
            np_picker_ok
            and len(np_results) == 2
            and all(r["domOk"] and r["dlOk"] for r in np_results)
            and len(np_hashes) == 2,
            {"pickerOptions": np_initial.get("pagePickerOptions"), "pages": np_results},
            f"newpage 2-page fixture failed: options={np_initial.get('pagePickerOptions')} pages={np_results}",
        )

        # 2e. Canonical @startpicouml under default Auto dialect (NO @0/@10 timing fallback!)
        page.locator("#frontend-picker").select_option("auto")
        pico_spec = manifest["inlineFixtures"]["picouml_auto"]
        set_editor_source(page, fixtures["picouml_auto"])
        wait_for_preview_settled(page, timeout_ms)
        pico_metrics = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "picouml_auto_1440x900_dark")
        pico_texts = pico_metrics.get("texts", [])
        pico_ok = (
            pico_metrics.get("hasSvg")
            and all(svg_texts_match(pico_texts, tok) for tok in pico_spec["mustContainNormalized"])
            and all(not svg_texts_match(pico_texts, tok) for tok in pico_spec["mustExclude"])
            and not pico_metrics.get("downloadDisabled")
            and pico_metrics.get("diagnosticsHidden")
        )
        recorder.record(
            "picouml_auto_dialect_renders_sequence",
            cat,
            bool(pico_ok),
            {
                "viewBox": pico_metrics.get("viewBox"),
                "texts": pico_texts,
                "joinedText": pico_metrics.get("joinedText"),
                "status": pico_metrics.get("status"),
            },
            f"@startpicouml under Auto dialect failed (possible @0/@10 timing fallback): texts={pico_texts}",
        )

        # 2f. Relative !include sequence/01_basic.puml under /puml/ subpath + native <button> .include-pill
        rel_spec = manifest["inlineFixtures"]["rel_include"]
        expected_include_url = urljoin(base_url, rel_spec["expectedRelativeUrlPath"])
        expected_include_path = urlparse(expected_include_url).path
        inc_responses: list[dict[str, Any]] = []
        page.on(
            "response",
            lambda r: inc_responses.append({"url": r.url, "status": r.status})
            if "01_basic.puml" in r.url
            else None,
        )
        set_editor_source(page, fixtures["rel_include"])
        wait_for_preview_settled(page, timeout_ms)
        rel_metrics = measure_preview_svg(page)

        subpath_200 = any(
            urlparse(r["url"]).path == expected_include_path and r["status"] == 200
            for r in inc_responses
        )
        zero_404 = all(r["status"] < 400 for r in inc_responses)
        rel_svg_ok = (
            rel_metrics.get("hasSvg")
            and all(svg_texts_match(rel_metrics.get("texts", []), tok) for tok in rel_spec["mustContainNormalized"])
            and not rel_metrics.get("downloadDisabled")
            and rel_metrics.get("diagnosticsHidden")
        )
        recorder.record(
            "rel_include_subpath_200_and_svg",
            cat,
            bool(subpath_200 and zero_404 and rel_svg_ok),
            {
                "expectedUrl": expected_include_url,
                "observedResponses": inc_responses,
                "texts": rel_metrics.get("texts"),
                "diagnosticsHidden": rel_metrics.get("diagnosticsHidden"),
            },
            f"relative !include under subpath failed: expected={expected_include_url} responses={inc_responses}",
        )

        # .include-pill must be a native <button> with aria-expanded toggling false <-> true
        pill = page.locator("#preview-status .include-pill").first
        pill_count = page.locator("#preview-status .include-pill").count()
        pill_telemetry: dict[str, Any] = {"count": pill_count}
        if pill_count > 0:
            pill.focus()
            page.keyboard.press(shift_tab_key)
            page.keyboard.press(tab_key)
            wait_two_frames(page)
            before_toggle = pill.evaluate("""(el) => {
              const cs = getComputedStyle(el);
              return {
                tagName: el.tagName,
                ariaExpanded: el.getAttribute('aria-expanded'),
                active: document.activeElement === el,
                outlineStyle: cs.outlineStyle,
                outlineWidth: parseFloat(cs.outlineWidth || '0'),
              };
            }""")
            page.keyboard.press("Enter")
            wait_two_frames(page)
            detail_loc = page.locator("#preview-status .include-pill-detail").first
            detail_open_visible = detail_loc.is_visible() if detail_loc.count() > 0 else False
            expanded_after_open = pill.get_attribute("aria-expanded")
            detail_fits_pane = False
            if detail_open_visible:
                d_box = detail_loc.bounding_box()
                p_box = page.locator("#preview-pane").bounding_box()
                if d_box and p_box:
                    detail_fits_pane = (
                        d_box["x"] >= p_box["x"] - 1
                        and d_box["x"] + d_box["width"] <= p_box["x"] + p_box["width"] + 1
                    )
            recorder.screenshot(page, ss_dir, "rel_include_pill_open_1440x900_dark")

            page.keyboard.press("Enter")
            wait_two_frames(page)
            expanded_after_close = pill.get_attribute("aria-expanded")
            detail_closed = (
                page.locator("#preview-status .include-pill-detail").count() == 0
                or not page.locator("#preview-status .include-pill-detail").first.is_visible()
            )
            pill_telemetry.update({
                "beforeToggle": before_toggle,
                "expandedAfterOpen": expanded_after_open,
                "detailOpenVisible": detail_open_visible,
                "detailFitsPane": detail_fits_pane,
                "expandedAfterClose": expanded_after_close,
                "detailClosed": detail_closed,
            })
            recorder.record(
                "include_pill_native_button_and_aria_expanded",
                cat,
                bool(
                    before_toggle["tagName"] == "BUTTON"
                    and before_toggle["ariaExpanded"] == "false"
                    and before_toggle["outlineStyle"] != "none"
                    and before_toggle["outlineWidth"] >= 2.0
                    and expanded_after_open == "true"
                    and detail_open_visible
                    and detail_fits_pane
                    and expanded_after_close == "false"
                    and detail_closed
                ),
                pill_telemetry,
                f".include-pill native <button> / aria-expanded toggle failed: {pill_telemetry}",
            )
        else:
            recorder.record(
                "include_pill_native_button_and_aria_expanded",
                cat,
                False,
                pill_telemetry,
                "expected .include-pill in #preview-status after relative !include",
            )

        recorder.record(
            "examples_tour_zero_runtime_errors",
            cat,
            not bag["consoleErrors"] and not bag["pageErrors"],
            {"consoleErrors": bag["consoleErrors"], "pageErrors": bag["pageErrors"]},
            f"unexpected runtime errors during examples tour: console={bag['consoleErrors']} page={bag['pageErrors']}",
        )

        telemetry.update({
            "dep05": {"auto": dep05_auto, "fit": dep05_fit, "actual100": dep05_100, "zoom125": dep05_125},
            "class14": class14_metrics,
            "multiThree": m3_page_results,
            "newpageTwo": np_results,
            "picoumlAuto": pico_metrics,
            "relInclude": {"responses": inc_responses, "pill": pill_telemetry},
        })
    finally:
        ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 3: XSS/Syntax Error Recovery (#restore-last-good-btn) & Draft Retention
# ---------------------------------------------------------------------------

def run_error_xss_recovery_and_draft_retention(
    browser: Browser,
    editor_url: str,
    fixtures: dict[str, str],
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "error_recovery_and_draft"
    telemetry: dict[str, Any] = {}

    # 3a. XSS + Syntax Error & #restore-last-good-btn recovery preserving zoom/scroll
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="dark")
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        dep05_spec = manifest["repoFixtures"]["dep05"]
        page.locator("#example-picker").select_option(dep05_spec["exampleId"])
        page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)

        page.locator("#zoom-in-btn").click()
        wait_two_frames(page)
        page.evaluate("""() => {
          const h = document.getElementById('preview-host');
          h.scrollLeft = 180;
          h.scrollTop = 90;
        }""")
        wait_two_frames(page)
        pre_err = measure_preview_svg(page)

        set_editor_source(page, fixtures["broken_xss"])
        page.locator("#preview-host .preview-placeholder").wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)
        recorder.screenshot(page, ss_dir, "error_xss_restore_1440x900_dark")

        err_state = page.evaluate("""() => {
          const btn = document.getElementById('restore-last-good-btn');
          const r = btn ? btn.getBoundingClientRect() : null;
          return {
            xssExecuted: Boolean(window.__xss),
            injectedImgCount: document.querySelectorAll('#preview-host img, #diagnostics-panel img').length,
            downloadDisabled: Boolean(document.getElementById('download-btn')?.disabled),
            stageCount: document.querySelectorAll('#preview-stage').length,
            diagnosticsVisible: !document.getElementById('diagnostics-panel')?.hidden,
            restoreBtnPresent: Boolean(btn),
            restoreBtnVisible: Boolean(btn && r && r.width > 0 && r.height > 0 && !btn.hidden),
            restoreBtnDisabled: Boolean(btn?.disabled),
            zoomDisabled: Boolean(
              document.getElementById('zoom-fit-btn')?.disabled
              && document.getElementById('zoom-actual-btn')?.disabled
              && document.getElementById('preview-reset-btn')?.disabled
            ),
            expandEnabled: !document.getElementById('preview-expand-btn')?.disabled,
          };
        }""")
        recorder.record(
            "xss_and_syntax_error_isolation",
            cat,
            bool(
                err_state["xssExecuted"] is False
                and err_state["injectedImgCount"] == 0
                and err_state["downloadDisabled"] is True
                and err_state["stageCount"] == 0
                and err_state["diagnosticsVisible"] is True
                and err_state["zoomDisabled"] is True
                and err_state["expandEnabled"] is True
            ),
            err_state,
            f"XSS/syntax error isolation failed: {err_state}",
        )
        recorder.record(
            "restore_last_good_btn_present",
            cat,
            bool(err_state["restoreBtnPresent"] and err_state["restoreBtnVisible"] and not err_state["restoreBtnDisabled"]),
            err_state,
            f"#restore-last-good-btn missing or not visible/enabled on render error: {err_state}",
        )

        post_restore: dict[str, Any] = {}
        if err_state["restoreBtnVisible"]:
            page.locator("#restore-last-good-btn").click()
            page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
            wait_for_preview_settled(page, timeout_ms)
            post_restore = measure_preview_svg(page)
            restored_source = page.get_by_role("textbox", name="Diagram source").inner_text()
            zoom_match = post_restore.get("readout") == pre_err.get("readout")
            scroll_match = (
                abs((post_restore.get("scrollLeft") or 0) - (pre_err.get("scrollLeft") or 0)) <= 2
                and abs((post_restore.get("scrollTop") or 0) - (pre_err.get("scrollTop") or 0)) <= 2
            )
            recorder.record(
                "restore_last_good_recovers_diagram_and_viewport",
                cat,
                bool(
                    post_restore.get("hasSvg")
                    and svg_texts_match(post_restore.get("texts", []), "CDN")
                    and not post_restore.get("downloadDisabled")
                    and post_restore.get("diagnosticsHidden")
                    and zoom_match
                    and scroll_match
                    and "window.__xss" not in restored_source
                ),
                {
                    "preErr": {"readout": pre_err.get("readout"), "scrollLeft": pre_err.get("scrollLeft"), "scrollTop": pre_err.get("scrollTop")},
                    "postRestore": {"readout": post_restore.get("readout"), "scrollLeft": post_restore.get("scrollLeft"), "scrollTop": post_restore.get("scrollTop")},
                    "downloadDisabled": post_restore.get("downloadDisabled"),
                    "diagnosticsHidden": post_restore.get("diagnosticsHidden"),
                },
                f"#restore-last-good-btn did not cleanly restore diagram + zoom/scroll: pre={pre_err.get('readout')}/{pre_err.get('scrollLeft')},{pre_err.get('scrollTop')} post={post_restore.get('readout')}/{post_restore.get('scrollLeft')},{post_restore.get('scrollTop')}",
            )
        else:
            recorder.record(
                "restore_last_good_recovers_diagram_and_viewport",
                cat,
                False,
                {"skippedBecauseButtonMissing": True},
                "cannot click #restore-last-good-btn because it was not visible",
            )

        telemetry["xssAndRestore"] = {"preErr": pre_err, "errState": err_state, "postRestore": post_restore}
    finally:
        ctx.close()

    # 3b. Draft retention across reload + #reset-btn clear to default
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="dark")
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        draft_spec = manifest["inlineFixtures"]["custom_draft"]
        marker = draft_spec["markerText"]
        set_editor_source(page, fixtures["custom_draft"])
        page.locator("#preview-stage > svg", has_text=marker).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)

        page.reload(wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)
        after_reload_src = page.get_by_role("textbox", name="Diagram source").inner_text()
        after_reload_svg = measure_preview_svg(page)
        recorder.record(
            "draft_persists_across_reload",
            cat,
            bool(
                marker in after_reload_src
                and after_reload_svg.get("hasSvg")
                and svg_texts_match(after_reload_svg.get("texts", []), marker)
            ),
            {"sourceHasMarker": marker in after_reload_src, "svgTexts": after_reload_svg.get("texts")},
            f"custom draft did not persist across reload (marker={marker!r})",
        )

        # Click #reset-btn -> draft clears & returns to default
        page.locator("#reset-btn").click()
        page.locator("#preview-stage > svg", has_text="Welcome to puml").wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)
        after_reset_src = page.get_by_role("textbox", name="Diagram source").inner_text()
        after_reset_ls = page.evaluate("() => localStorage.getItem('puml-editor.source')")
        after_reset_svg = measure_preview_svg(page)

        # Reload once more to verify draft stays cleared
        page.reload(wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)
        after_second_reload_src = page.get_by_role("textbox", name="Diagram source").inner_text()

        recorder.record(
            "reset_btn_clears_draft_to_default",
            cat,
            bool(
                "Welcome to puml" in after_reset_src
                and marker not in after_reset_src
                and (after_reset_ls is None or marker not in after_reset_ls)
                and svg_texts_match(after_reset_svg.get("texts", []), "Welcome to puml")
                and "Welcome to puml" in after_second_reload_src
                and marker not in after_second_reload_src
            ),
            {
                "afterResetHasDefault": "Welcome to puml" in after_reset_src,
                "afterResetHasMarker": marker in after_reset_src,
                "localStorageClearedOrDefault": after_reset_ls is None or marker not in after_reset_ls,
                "afterSecondReloadHasDefault": "Welcome to puml" in after_second_reload_src,
            },
            "clicking #reset-btn did not clear custom draft and return to default",
        )
        telemetry["draftRetention"] = {
            "persisted": marker in after_reload_src,
            "resetLocalStorage": after_reset_ls,
        }
    finally:
        ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 4: Responsive Viewports & Dynamic Resize (1440x900 -> 390x844)
# ---------------------------------------------------------------------------

def run_responsive_and_dynamic_resize(
    browser: Browser,
    editor_url: str,
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "responsive_and_resize"
    telemetry: dict[str, Any] = {"viewports": {}, "dynamicResize": {}}

    for vp in manifest["responsiveViewports"]:
        name = vp["name"]
        w, h, mobile, scheme = vp["width"], vp["height"], vp["mobile"], vp["colorScheme"]
        ctx = browser.new_context(
            viewport={"width": w, "height": h},
            is_mobile=mobile,
            has_touch=mobile,
            color_scheme=scheme,
        )
        try:
            page = ctx.new_page()
            page.set_default_timeout(timeout_ms)
            bag = attach_error_collectors(page)
            page.goto(editor_url, wait_until="networkidle")
            wait_for_preview_settled(page, timeout_ms)

            layout = measure_layout_and_controls(page, w, h)
            recorder.screenshot(page, ss_dir, f"studio_{name}")

            header_overflows = [hdr for hdr in layout["headers"] if hdr["overflowX"] > 0]
            bar_overflow = (layout["barInfo"] or {}).get("overflowX", 0)
            clipped_controls = {
                sel: info
                for sel, info in layout["controls"].items()
                if info["clippedViewport"] or info["clippedParent"]
            }
            bad_http = [r for r in bag["responses"] if r["status"] >= 400]
            recorder.record(
                f"responsive_{name}_no_overflow_or_clipping",
                cat,
                bool(
                    layout["docOverflow"] == 0
                    and not header_overflows
                    and bar_overflow <= 0
                    and not clipped_controls
                    and not bag["consoleErrors"]
                    and not bag["pageErrors"]
                    and not bad_http
                ),
                {
                    "docOverflow": layout["docOverflow"],
                    "headerOverflows": header_overflows,
                    "barOverflow": bar_overflow,
                    "clippedControls": clipped_controls,
                },
                f"viewport {name} overflow/clipping: docOverflow={layout['docOverflow']} headers={header_overflows} barOverflow={bar_overflow} clipped={list(clipped_controls.keys())}",
            )

            dep05_mobile = None
            if mobile:
                dep05_spec = manifest["repoFixtures"]["dep05"]
                page.locator("#example-picker").select_option(dep05_spec["exampleId"])
                page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
                wait_for_preview_settled(page, timeout_ms)
                dep05_mobile = measure_preview_svg(page)
                recorder.record(
                    f"responsive_{name}_dep05_readable",
                    cat,
                    bool(
                        dep05_mobile.get("hasSvg")
                        and dep05_mobile.get("docOverflow") == 0
                        and (dep05_mobile.get("node13Px") or 0) >= dep05_spec["minNode13Px"]
                        and (dep05_mobile.get("minLabelPx") or 0) >= dep05_spec["minLabelPx"]
                        and dep05_mobile.get("labelBoxes", {}).get("CDN", {}).get("visibleX") is True
                    ),
                    {
                        "docOverflow": dep05_mobile.get("docOverflow"),
                        "node13Px": dep05_mobile.get("node13Px"),
                        "minLabelPx": dep05_mobile.get("minLabelPx"),
                        "readout": dep05_mobile.get("readout"),
                    },
                    f"mobile {name} dep05 readability/overflow regression",
                )

            telemetry["viewports"][name] = {"layout": layout, "dep05Mobile": dep05_mobile}
        finally:
            ctx.close()

    # Dynamic resize: 1440x900 -> 390x844 (both Auto and Fit modes)
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="dark")
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        dep05_spec = manifest["repoFixtures"]["dep05"]
        page.locator("#example-picker").select_option(dep05_spec["exampleId"])
        page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)

        page.set_viewport_size({"width": 390, "height": 844})
        wait_two_frames(page)
        page.wait_for_timeout(150)
        wait_two_frames(page)
        dyn_layout = measure_layout_and_controls(page, 390, 844)
        dyn_preview = measure_preview_svg(page)
        recorder.screenshot(page, ss_dir, "dynamic_resize_1440_to_390")

        clipped = {
            sel: info
            for sel, info in dyn_layout["controls"].items()
            if info["clippedViewport"] or info["clippedParent"]
        }
        header_overflows = [hdr for hdr in dyn_layout["headers"] if hdr["overflowX"] > 0]
        bar_overflow = (dyn_layout["barInfo"] or {}).get("overflowX", 0)
        recorder.record(
            "dynamic_resize_1440_to_390_auto",
            cat,
            bool(
                dyn_layout["docOverflow"] == 0
                and not header_overflows
                and bar_overflow <= 0
                and not clipped
                and dyn_preview.get("hasSvg")
                and (dyn_preview.get("node13Px") or 0) >= dep05_spec["minNode13Px"]
            ),
            {
                "docOverflow": dyn_layout["docOverflow"],
                "headerOverflows": header_overflows,
                "barOverflow": bar_overflow,
                "clipped": clipped,
                "node13Px": dyn_preview.get("node13Px"),
            },
            f"dynamic resize 1440->390 failed: docOverflow={dyn_layout['docOverflow']} clipped={list(clipped.keys())}",
        )

        # Fit mode dynamic resize 1440 -> 390 stays fitted
        page.set_viewport_size({"width": 1440, "height": 900})
        wait_two_frames(page)
        page.locator("#zoom-fit-btn").click()
        wait_two_frames(page)
        page.set_viewport_size({"width": 390, "height": 844})
        wait_two_frames(page)
        page.wait_for_timeout(150)
        wait_two_frames(page)
        dyn_fit = measure_preview_svg(page)
        recorder.record(
            "dynamic_resize_1440_to_390_fit",
            cat,
            bool(
                dyn_fit.get("docOverflow") == 0
                and dyn_fit.get("fitPressed") == "true"
                and dyn_fit.get("hostScrollW", 9999) <= dyn_fit.get("hostClientW", 0) + 1
                and dyn_fit.get("hostScrollH", 9999) <= dyn_fit.get("hostClientH", 0) + 1
            ),
            {
                "docOverflow": dyn_fit.get("docOverflow"),
                "readout": dyn_fit.get("readout"),
                "hostClient": (dyn_fit.get("hostClientW"), dyn_fit.get("hostClientH")),
                "hostScroll": (dyn_fit.get("hostScrollW"), dyn_fit.get("hostScrollH")),
            },
            f"dynamic resize 1440->390 in Fit mode overflowed preview host: {dyn_fit}",
        )
        telemetry["dynamicResize"] = {"autoLayout": dyn_layout, "autoPreview": dyn_preview, "fit": dyn_fit}
    finally:
        ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 5: Studio WCAG Contrast Audit (Both Light & Dark Themes)
# ---------------------------------------------------------------------------

def run_theme_contrast_audit(
    browser: Browser,
    editor_url: str,
    fixtures: dict[str, str],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "contrast"
    telemetry: dict[str, Any] = {}

    for scheme in ("dark", "light"):
        ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme=scheme)
        try:
            page = ctx.new_page()
            page.set_default_timeout(timeout_ms)
            page.goto(editor_url, wait_until="networkidle")
            wait_for_preview_settled(page, timeout_ms)

            if scheme == "light":
                recorder.screenshot(page, ss_dir, "studio_default_1440x900_light")

            # Place cursor explicitly on line 1 (@startuml) so .cm-activeLine wraps .tok-directive
            page.locator(".cm-line").first.click()
            wait_two_frames(page)

            base_specs = [
                {"label": "cm_gutters_text_mute", "selector": ".cm-gutters", "minRatio": 4.5},
                {"label": "site_footer_text_mute", "selector": ".site-footer", "minRatio": 4.5},
                {"label": "site_footer_link", "selector": ".site-footer a", "minRatio": 4.5},
                {"label": "tok_directive_on_active_line", "selector": ".cm-activeLine .tok-directive", "minRatio": 4.5},
                {"label": "tok_keyword", "selector": ".tok-keyword", "minRatio": 4.5},
                {"label": "tok_arrow", "selector": ".tok-arrow", "minRatio": 4.5},
            ]
            base_samples = eval_contrast(page, base_specs)
            for s in base_samples:
                recorder.record(
                    f"contrast_studio_{scheme}_{s['label']}",
                    cat,
                    bool(s.get("found") and s.get("passed")),
                    s,
                    f"studio {scheme} {s['label']} contrast failed: {s}",
                )

            # Valid relative include -> check .include-pill-ok contrast
            set_editor_source(page, fixtures["rel_include"])
            wait_for_preview_settled(page, timeout_ms)
            inc_ok_samples = eval_contrast(page, [
                {"label": "include_pill_ok", "selector": "#preview-status .include-pill", "minRatio": 4.5},
            ])
            for s in inc_ok_samples:
                recorder.record(
                    f"contrast_studio_{scheme}_{s['label']}",
                    cat,
                    bool(s.get("found") and s.get("passed")),
                    s,
                    f"studio {scheme} {s['label']} contrast failed: {s}",
                )

            # Zero-mock broken include + syntax error + CM6 selection -> .diag-loc, .include-pill-warn, .cm-selectionBackground
            set_editor_source(page, fixtures["broken_include_and_syntax"])
            page.locator("#preview-host .preview-placeholder").wait_for(timeout=timeout_ms)
            page.locator(".diag-loc").first.wait_for(timeout=timeout_ms)
            wait_for_preview_settled(page, timeout_ms)

            select_all_in_editor(page)
            if scheme == "light":
                recorder.screenshot(page, ss_dir, "error_selection_contrast_1440x900_light")

            err_sel_specs = [
                {
                    "label": "cm_selection_text",
                    "selector": ".cm-selectionBackground",
                    "bgSelector": ".cm-selectionBackground",
                    "fgSelector": ".cm-content",
                    "minRatio": 4.5,
                },
                {"label": "diag_loc", "selector": ".diag-loc", "minRatio": 4.5},
                {"label": "diag_msg", "selector": ".diag-msg", "minRatio": 4.5},
                {"label": "include_pill_warn", "selector": "#preview-status .include-pill", "minRatio": 4.5},
                {"label": "tok_string", "selector": ".tok-string", "minRatio": 4.5},
            ]
            if scheme == "light":
                err_sel_specs.append({"label": "tok_comment", "selector": ".tok-comment", "minRatio": 4.5})
            err_sel_samples = eval_contrast(page, err_sel_specs)
            advisory_samples = (
                eval_contrast(page, [{"label": "tok_comment", "selector": ".tok-comment", "minRatio": 4.5}])
                if scheme == "dark"
                else []
            )
            for s in err_sel_samples:
                extra_ok = True
                extra_err = None
                if scheme == "light" and s["label"] == "cm_selection_text":
                    # Light mode selection MUST NOT be a dark box (e.g. CM6 dark:true #223333 lum ~0.03)
                    if (s.get("bgLuminance") or 0) <= 0.45:
                        extra_ok = False
                        extra_err = f"light CM6 selection background is dark (bg={s.get('bg')}, lum={s.get('bgLuminance')})"
                recorder.record(
                    f"contrast_studio_{scheme}_{s['label']}",
                    cat,
                    bool(s.get("found") and s.get("passed") and extra_ok),
                    s,
                    extra_err or f"studio {scheme} {s['label']} contrast failed: {s}",
                )

            telemetry[scheme] = {
                "base": base_samples,
                "includeOk": inc_ok_samples,
                "errorAndSelection": err_sel_samples,
                "advisory": advisory_samples,
            }
        finally:
            ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 6: Mobile Touch Targets (>= 44px) on 390x844 and 375x667
# ---------------------------------------------------------------------------

def run_mobile_touch_targets(
    browser: Browser,
    editor_url: str,
    fixtures: dict[str, str],
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "mobile_touch_targets"
    telemetry: dict[str, Any] = {}
    min_px = 43.95  # Strict 44px touch target allowing <0.05px subpixel float rounding

    for vp_name, w, h, scheme in [("390x844", 390, 844, "dark"), ("375x667", 375, 667, "light")]:
        ctx = browser.new_context(
            viewport={"width": w, "height": h},
            is_mobile=True,
            has_touch=True,
            color_scheme=scheme,
        )
        try:
            page = ctx.new_page()
            page.set_default_timeout(timeout_ms)
            page.goto(editor_url, wait_until="networkidle")
            wait_for_preview_settled(page, timeout_ms)

            # Trigger both .diag-loc and .include-pill on mobile without mocks
            set_editor_source(page, fixtures["broken_include_and_syntax"])
            page.locator("#preview-host .preview-placeholder").wait_for(timeout=timeout_ms)
            page.locator(".diag-loc").first.wait_for(timeout=timeout_ms)
            wait_for_preview_settled(page, timeout_ms)

            if vp_name == "390x844":
                recorder.screenshot(page, ss_dir, "error_touch_390x844_dark")

            measured = page.evaluate("""(selectors) => {
              const out = {};
              for (const sel of selectors) {
                const els = [...document.querySelectorAll(sel)];
                out[sel] = els.map((el) => {
                  const r = el.getBoundingClientRect();
                  return {
                    tag: el.tagName.toLowerCase(),
                    text: (el.innerText || el.getAttribute('aria-label') || '').trim().slice(0, 32),
                    w: Number(r.width.toFixed(2)),
                    h: Number(r.height.toFixed(2)),
                  };
                });
              }
              return {
                docOverflow: document.documentElement.scrollWidth - window.innerWidth,
                targets: out,
              };
            }""", manifest["mobileTouchTargetSelectors"])

            for sel, items in measured["targets"].items():
                slug = re.sub(r"[^a-zA-Z0-9]+", "_", sel).strip("_")
                failing = [it for it in items if it["w"] < min_px or it["h"] < min_px]
                recorder.record(
                    f"mobile_{vp_name}_touch_{slug}",
                    cat,
                    len(items) > 0 and len(failing) == 0,
                    {"selector": sel, "count": len(items), "items": items},
                    f"mobile {vp_name} {sel} had targets < 44px (or missing): failing={failing} count={len(items)}",
                )

            recorder.record(
                f"mobile_{vp_name}_error_state_no_overflow",
                cat,
                measured["docOverflow"] == 0,
                {"docOverflow": measured["docOverflow"]},
                f"mobile {vp_name} horizontal overflow in error/include state: {measured['docOverflow']}px",
            )
            telemetry[vp_name] = measured
        finally:
            ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Section 7: Fullscreen Expanded Keyboard Containment & Shortcut Isolation
# ---------------------------------------------------------------------------

def run_expanded_containment_and_shortcuts(
    browser: Browser,
    editor_url: str,
    engine: str,
    manifest: dict[str, Any],
    recorder: CheckRecorder,
    ss_dir: Path,
    timeout_ms: int,
) -> dict[str, Any]:
    cat = "expanded_and_shortcuts"
    tab_key, _ = tab_keys(engine)
    telemetry: dict[str, Any] = {}

    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="dark")
    try:
        page = ctx.new_page()
        page.set_default_timeout(timeout_ms)
        page.goto(editor_url, wait_until="networkidle")
        wait_for_preview_settled(page, timeout_ms)

        dep05_spec = manifest["repoFixtures"]["dep05"]
        page.locator("#example-picker").select_option(dep05_spec["exampleId"])
        page.locator("#preview-stage > svg", has_text=dep05_spec["waitText"]).wait_for(timeout=timeout_ms)
        wait_for_preview_settled(page, timeout_ms)

        # Activate #preview-expand-btn
        page.locator("#preview-expand-btn").click()
        wait_two_frames(page)
        recorder.screenshot(page, ss_dir, "dep05_expanded_1440x900_dark")

        expanded_state = page.evaluate("""() => {
          const pane = document.getElementById('preview-pane');
          const btn = document.getElementById('preview-expand-btn');
          const r = pane ? pane.getBoundingClientRect() : null;
          const isInert = (sel) => {
            const el = document.querySelector(sel);
            return Boolean(el && (el.inert || el.closest('[inert]')));
          };
          return {
            hasExpandedClass: Boolean(pane?.classList.contains('is-expanded')),
            ariaPressed: btn?.getAttribute('aria-pressed'),
            rect: r ? { w: Math.round(r.width), h: Math.round(r.height) } : null,
            inertCount: document.querySelectorAll('[inert]').length,
            sourcePaneInert: isInert('#source-pane'),
            navInert: isInert('.site-nav'),
            footerInert: isInert('.site-footer'),
            previewPaneInert: isInert('#preview-pane'),
          };
        }""")
        recorder.record(
            "expanded_overlay_geometry_and_inert_background",
            cat,
            bool(
                expanded_state["hasExpandedClass"]
                and expanded_state["ariaPressed"] == "true"
                and expanded_state["rect"]
                and abs(expanded_state["rect"]["w"] - 1440) <= 2
                and abs(expanded_state["rect"]["h"] - 900) <= 2
                and expanded_state["inertCount"] > 0
                and expanded_state["sourcePaneInert"]
                and expanded_state["navInert"]
                and expanded_state["footerInert"]
                and not expanded_state["previewPaneInert"]
            ),
            expanded_state,
            f"expanded overlay geometry or background inert state failed: {expanded_state}",
        )

        # Press Tab 15 times -> 100% of focused elements MUST remain inside #preview-pane
        tab_trace = []
        escaped = []
        visited_ids = set()
        for step in range(15):
            page.keyboard.press(tab_key)
            active = page.evaluate("""() => {
              const el = document.activeElement;
              const pane = document.getElementById('preview-pane');
              return {
                tag: el?.tagName || null,
                id: el?.id || null,
                cls: typeof el?.className === 'string' ? el.className : '',
                insidePreviewPane: Boolean(pane && el && pane.contains(el)),
              };
            }""")
            tab_trace.append(active)
            visited_ids.add(f"{active['tag']}#{active['id']}")
            if not active["insidePreviewPane"]:
                escaped.append({"step": step + 1, **active})

        recorder.record(
            "expanded_tab_15x_stays_inside_preview_pane",
            cat,
            len(escaped) == 0 and len(visited_ids) >= 2,
            {"escapedCount": len(escaped), "escaped": escaped[:5], "visitedCount": len(visited_ids), "trace": tab_trace},
            f"Tab escaped #preview-pane while expanded ({len(escaped)}/15 escaped): {escaped[:3]}",
        )

        # Escape collapses, restores focus to #preview-expand-btn, and clears inert
        page.keyboard.press("Escape")
        wait_two_frames(page)
        after_esc = page.evaluate("""() => {
          const pane = document.getElementById('preview-pane');
          const btn = document.getElementById('preview-expand-btn');
          return {
            hasExpandedClass: Boolean(pane?.classList.contains('is-expanded')),
            ariaPressed: btn?.getAttribute('aria-pressed'),
            focusRestoredToExpandBtn: document.activeElement === btn,
            activeId: document.activeElement?.id || null,
            inertCount: document.querySelectorAll('[inert]').length,
          };
        }""")
        recorder.record(
            "expanded_escape_restores_focus_and_clears_inert",
            cat,
            bool(
                not after_esc["hasExpandedClass"]
                and after_esc["ariaPressed"] == "false"
                and after_esc["focusRestoredToExpandBtn"]
                and after_esc["inertCount"] == 0
            ),
            after_esc,
            f"Escape did not collapse cleanly, restore focus, or clear inert: {after_esc}",
        )

        # Typing +-f10 inside CodeMirror inserts every character and NEVER triggers preview shortcuts
        page.locator("#preview-reset-btn").click()
        wait_two_frames(page)
        pre_type = page.evaluate("""() => ({
          readout: document.getElementById('zoom-readout')?.textContent?.trim(),
          fitPressed: document.getElementById('zoom-fit-btn')?.getAttribute('aria-pressed'),
          actualPressed: document.getElementById('zoom-actual-btn')?.getAttribute('aria-pressed'),
        })""")

        page.locator(".cm-line").first.click()
        page.keyboard.press("Enter")
        page.keyboard.press("ArrowUp")
        page.keyboard.type("' ")
        shortcut_violations = []
        for ch in "+-f10":
            page.keyboard.type(ch)
            wait_two_frames(page)
            cur = page.evaluate("""() => ({
              readout: document.getElementById('zoom-readout')?.textContent?.trim(),
              fitPressed: document.getElementById('zoom-fit-btn')?.getAttribute('aria-pressed'),
              actualPressed: document.getElementById('zoom-actual-btn')?.getAttribute('aria-pressed'),
            })""")
            if cur != pre_type:
                shortcut_violations.append({"char": ch, "expected": pre_type, "got": cur})

        cm_text = page.get_by_role("textbox", name="Diagram source").inner_text()
        recorder.record(
            "codemirror_typing_plus_minus_f10_isolated",
            cat,
            "+-f10" in cm_text and len(shortcut_violations) == 0,
            {
                "insertedLiteral": "+-f10" in cm_text,
                "preState": pre_type,
                "violations": shortcut_violations,
            },
            f"typing '+-f10' in CodeMirror failed isolation: inserted={'+-f10' in cm_text} violations={shortcut_violations}",
        )

        # Also verify <select id="frontend-picker"> never triggers preview Fit on 'f'
        page.locator("#frontend-picker").focus()
        page.keyboard.press("f")
        wait_two_frames(page)
        fit_after_select_f = page.locator("#zoom-fit-btn").get_attribute("aria-pressed")
        recorder.record(
            "select_f_key_does_not_trigger_fit",
            cat,
            fit_after_select_f == "false",
            {"fitPressedAfterSelectF": fit_after_select_f},
            f"pressing 'f' in #frontend-picker triggered preview Fit (aria-pressed={fit_after_select_f})",
        )

        telemetry = {
            "expandedState": expanded_state,
            "tabTrace": tab_trace,
            "afterEscape": after_esc,
            "shortcutViolations": shortcut_violations,
        }
    finally:
        ctx.close()

    return telemetry


# ---------------------------------------------------------------------------
# Fixture loading & CLI entry point
# ---------------------------------------------------------------------------

def load_fixtures(repo_root: Path, manifest: dict[str, Any]) -> dict[str, str]:
    loaded: dict[str, str] = {}
    for key, spec in manifest["repoFixtures"].items():
        path = repo_root / spec["path"]
        if not path.is_file():
            raise FileNotFoundError(f"Missing required repo fixture '{key}': {path}")
        loaded[key] = path.read_text(encoding="utf-8")
    for key, spec in manifest["inlineFixtures"].items():
        loaded[key] = spec["source"]
    return loaded


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    default_repo = Path(__file__).resolve().parents[2]
    default_manifest = Path(__file__).with_name("studio-acceptance-fixtures.json")

    ap = argparse.ArgumentParser(
        description="Zero-mock product integration acceptance harness for PUML Studio.",
    )
    ap.add_argument(
        "--base-url",
        required=True,
        help="Served site base URL including subpath (e.g. http://127.0.0.1:4173/puml/).",
    )
    ap.add_argument(
        "--engine",
        choices=["chromium", "webkit"],
        required=True,
        help="Single Playwright browser engine to run.",
    )
    ap.add_argument(
        "--out-dir",
        required=True,
        type=Path,
        help="Output directory for structured JSON receipt and labeled PNG screenshots.",
    )
    ap.add_argument(
        "--repo-root",
        default=default_repo,
        type=Path,
        help="Repository root containing docs/examples and tests/fixtures.",
    )
    ap.add_argument(
        "--fixtures-manifest",
        default=default_manifest,
        type=Path,
        help="Path to studio-acceptance-fixtures.json.",
    )
    ap.add_argument(
        "--executable-path",
        default=None,
        help="Optional explicit browser executable path override.",
    )
    ap.add_argument(
        "--timeout-ms",
        default=20000,
        type=int,
        help="Playwright default action/wait timeout in milliseconds.",
    )
    return ap.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    base_url = args.base_url if args.base_url.endswith("/") else f"{args.base_url}/"
    editor_url = urljoin(base_url, "editor/")

    manifest = json.loads(args.fixtures_manifest.read_text(encoding="utf-8"))
    fixtures = load_fixtures(args.repo_root.resolve(), manifest)

    out_dir: Path = args.out_dir.resolve()
    ss_dir = out_dir / "screenshots"
    ss_dir.mkdir(parents=True, exist_ok=True)

    recorder = CheckRecorder(args.engine)
    t0 = time.time()
    sections: dict[str, Any] = {}
    browser_version = "unknown"
    resolved_exe = ""

    def run_section(name: str, fn: Any) -> None:
        try:
            sections[name] = fn()
        except Exception as exc:  # noqa: BLE001
            recorder.record(f"{name}_unhandled_exception", name, False, {"exceptionType": type(exc).__name__}, str(exc))
            sections[name] = {"error": str(exc)}

    with sync_playwright() as p:
        browser, resolved_exe = launch_browser(p, args.engine, args.executable_path)
        browser_version = browser.version
        print(f"[{args.engine}] launched {browser_version} ({resolved_exe}) -> {base_url}", flush=True)
        try:
            run_section(
                "coldLoad",
                lambda: run_cold_load_and_skip_links(
                    browser, base_url, editor_url, args.engine, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "examplesAndMultiBlock",
                lambda: run_examples_multiblock_picouml_include(
                    browser, base_url, editor_url, args.engine, fixtures, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "errorRecoveryAndDraft",
                lambda: run_error_xss_recovery_and_draft_retention(
                    browser, editor_url, fixtures, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "responsiveAndResize",
                lambda: run_responsive_and_dynamic_resize(
                    browser, editor_url, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "contrast",
                lambda: run_theme_contrast_audit(
                    browser, editor_url, fixtures, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "mobileTouchTargets",
                lambda: run_mobile_touch_targets(
                    browser, editor_url, fixtures, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
            run_section(
                "expandedContainmentAndShortcuts",
                lambda: run_expanded_containment_and_shortcuts(
                    browser, editor_url, args.engine, manifest, recorder, ss_dir, args.timeout_ms
                ),
            )
        finally:
            browser.close()

    elapsed = round(time.time() - t0, 2)
    receipt = {
        "engine": args.engine,
        "browserVersion": browser_version,
        "executablePath": resolved_exe,
        "baseUrl": base_url,
        "editorUrl": editor_url,
        "repoRoot": str(args.repo_root.resolve()),
        "timestampUtc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsedSec": elapsed,
        "overallPassed": recorder.overall_passed,
        "summary": {
            "totalChecks": len(recorder.checks),
            "passedChecks": len(recorder.checks) - len(recorder.failures),
            "failedChecks": len(recorder.failures),
        },
        "failures": recorder.failures,
        "checks": recorder.checks,
        "screenshots": recorder.screenshots,
        "sections": sections,
    }

    receipt_path = out_dir / f"acceptance_{args.engine}.json"
    receipt_path.write_text(json.dumps(receipt, indent=2), encoding="utf-8")

    s = receipt["summary"]
    status_word = "PASSED" if receipt["overallPassed"] else "FAILED"
    print(
        f"[{args.engine}] {status_word}: {s['passedChecks']}/{s['totalChecks']} checks passed "
        f"({s['failedChecks']} failed) in {elapsed}s -> {receipt_path}",
        flush=True,
    )
    if recorder.failures:
        print(f"[{args.engine}] Failures:", file=sys.stderr)
        for fail in recorder.failures:
            print(f"  - {fail['category']}/{fail['id']}: {fail['error']}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
