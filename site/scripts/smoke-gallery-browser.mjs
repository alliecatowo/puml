#!/usr/bin/env node
// Real-browser regression suite for the PUML Gallery (issue #1669).
// Verifies responsive layout (320/390/768/1440, dark & light), search + Back
// history persistence, ?open= spotlight focus & reduced-motion, compound filter
// dead-end recovery, featured homepage cards, keyboard access, and contrast.
//
// Usage:
//   node site/scripts/smoke-gallery-browser.mjs [baseUrl] [--screenshots-dir <dir>]
//   PUML_BROWSER=webkit node site/scripts/smoke-gallery-browser.mjs

import assert from 'node:assert/strict';
import http from 'node:http';
import { createReadStream, existsSync, mkdirSync, statSync } from 'node:fs';
import { extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = resolve(fileURLToPath(import.meta.url), '..');
const repoRoot = resolve(__dirname, '../..');
const publicDir = resolve(repoRoot, 'site/public');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.wasm': 'application/wasm',
  '.txt': 'text/plain; charset=utf-8',
};

function parseArgs(argv) {
  let baseUrl = null;
  let screenshotsDir = null;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--screenshots-dir' && argv[i + 1]) {
      screenshotsDir = resolve(argv[++i]);
    } else if (!argv[i].startsWith('--') && !baseUrl) {
      baseUrl = argv[i];
    }
  }
  return { baseUrl, screenshotsDir };
}

async function loadPlaywright() {
  const candidates = [
    process.env.PLAYWRIGHT_MODULE,
    'playwright',
    'playwright-core',
  ].filter(Boolean);
  for (const spec of candidates) {
    try {
      const mod = await import(spec);
      return mod.default || mod;
    } catch {
      // Try next resolver candidate.
    }
  }
  throw new Error(
    'Unable to load Playwright. Install playwright or pass PLAYWRIGHT_MODULE=/path/to/playwright-core/index.mjs.',
  );
}

function startStaticServer(rootDir) {
  assert.ok(existsSync(join(rootDir, 'gallery/index.html')), `Built site missing at ${rootDir}`);
  const server = http.createServer((req, res) => {
    const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
    let relPath = decodeURIComponent(reqUrl.pathname).replace(/^\/+/, '');
    if (!relPath || relPath.endsWith('/')) relPath += 'index.html';
    const fullPath = normalize(join(rootDir, relPath));
    if (!fullPath.startsWith(rootDir)) {
      res.writeHead(403);
      res.end('Forbidden');
      return;
    }
    let filePath = fullPath;
    if (existsSync(filePath) && statSync(filePath).isDirectory()) {
      filePath = join(filePath, 'index.html');
    }
    if (!existsSync(filePath)) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    res.writeHead(200, {
      'Content-Type': MIME[extname(filePath).toLowerCase()] || 'application/octet-stream',
      'Cache-Control': 'no-store',
    });
    createReadStream(filePath).pipe(res);
  });

  return new Promise((resolvePromise, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolvePromise({ server, url: `http://127.0.0.1:${addr.port}/` });
    });
  });
}

function relativeLuminance(rgb) {
  const [r, g, b] = rgb.map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(fg, bg) {
  const l1 = relativeLuminance(fg);
  const l2 = relativeLuminance(bg);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

function parseColor(cssColor) {
  const m = String(cssColor || '').match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/);
  if (!m) return null;
  return { r: Number(m[1]), g: Number(m[2]), b: Number(m[3]), a: m[4] === undefined ? 1 : Number(m[4]) };
}

function compositeOver(fg, bg) {
  const a = fg.a;
  return [
    Math.round(fg.r * a + bg[0] * (1 - a)),
    Math.round(fg.g * a + bg[1] * (1 - a)),
    Math.round(fg.b * a + bg[2] * (1 - a)),
  ];
}

async function waitForGalleryReady(page) {
  await page.waitForSelector('#gallery-grid a.card, #gallery-grid .gallery-empty', { timeout: 10000 });
}

async function run() {
  const { baseUrl: cliUrl, screenshotsDir } = parseArgs(process.argv.slice(2));
  if (screenshotsDir) mkdirSync(screenshotsDir, { recursive: true });

  const pw = await loadPlaywright();
  const browserName = (process.env.PUML_BROWSER || 'chromium').toLowerCase();
  const browserType = browserName === 'webkit' ? pw.webkit : pw.chromium;
  assert.ok(browserType, `Unsupported browser "${browserName}"`);

  let serverInfo = null;
  let baseUrl = cliUrl;
  if (!baseUrl) {
    serverInfo = await startStaticServer(publicDir);
    baseUrl = serverInfo.url;
  }
  if (!baseUrl.endsWith('/')) baseUrl += '/';

  const browser = await browserType.launch({ headless: true });
  const results = [];

  async function runCheck(name, fn) {
    await fn();
    results.push(name);
    console.log(`  PASS: ${name}`);
  }

  try {
    console.log(`[gallery-browser] engine=${browserName} base=${baseUrl}`);

    // 1. Responsive layout, uncropped thumbs, unique titles, touch targets, semantics & contrast
    const viewports = [
      { label: '320', width: 320, height: 740, colorScheme: 'dark', isPhone: true },
      { label: '390', width: 390, height: 844, colorScheme: 'dark', isPhone: true },
      { label: '768', width: 768, height: 1024, colorScheme: 'dark', isPhone: false },
      { label: '1440', width: 1440, height: 900, colorScheme: 'dark', isPhone: false },
      { label: 'light-1440', width: 1440, height: 900, colorScheme: 'light', isPhone: false },
      { label: 'light-390', width: 390, height: 844, colorScheme: 'light', isPhone: true },
    ];

    for (const vp of viewports) {
      await runCheck(`layout, semantics & contrast at ${vp.label} (${vp.width}x${vp.height} ${vp.colorScheme})`, async () => {
        const context = await browser.newContext({
          viewport: { width: vp.width, height: vp.height },
          colorScheme: vp.colorScheme,
        });
        const page = await context.newPage();
        const pageErrors = [];
        page.on('pageerror', (err) => pageErrors.push(err.message));

        try {
          await page.goto(`${baseUrl}gallery/`, { waitUntil: 'networkidle' });
          await waitForGalleryReady(page);

          // Wait for visible in-viewport images to decode (offscreen loading="lazy"
          // images may not start loading in WebKit until scrolled).
          await page.evaluate(async () => {
            const imgs = [...document.querySelectorAll('#gallery-grid a.card img')].filter(
              (img) => img.getBoundingClientRect().top < window.innerHeight + 100,
            );
            await Promise.all(
              imgs.map((img) =>
                img.complete
                  ? Promise.resolve()
                  : new Promise((res) => {
                      const timer = setTimeout(res, 3000);
                      const done = () => {
                        clearTimeout(timer);
                        res();
                      };
                      img.addEventListener('load', done, { once: true });
                      img.addEventListener('error', done, { once: true });
                    }),
              ),
            );
          });

          if (screenshotsDir) {
            await page.screenshot({ path: join(screenshotsDir, `after-gallery-${vp.label}.png`) });
          }

          const metrics = await page.evaluate(() => {
            const overflow = document.documentElement.scrollWidth - window.innerWidth;
            const h1Count = document.querySelectorAll('h1').length;
            const mainCount = document.querySelectorAll('main').length;
            const search = document.getElementById('gallery-search');
            const select = document.getElementById('gallery-family-select');
            const count = document.getElementById('gallery-count');
            const firstCard = document.querySelector('#gallery-grid a.card');
            const firstThumb = firstCard?.querySelector('.thumb');
            const firstImg = firstCard?.querySelector('.thumb img');
            const firstTag = firstCard?.querySelector('.tag');
            const firstSub = firstCard?.querySelector('.meta .sub');
            const cards = [...document.querySelectorAll('#gallery-grid a.card')];
            const titles = cards.map((c) => c.querySelector('.title')?.textContent?.trim() || '');
            const bareBasicCount = titles.filter((t) => t === 'Basic').length;
            const uniqueTitles = new Set(titles).size;

            const navLinks = [...document.querySelectorAll('.site-nav a')].map((a) => {
              const r = a.getBoundingClientRect();
              return { top: r.top, bottom: r.bottom };
            });
            const navRect = document.querySelector('.site-nav')?.getBoundingClientRect();
            const chips = [...document.querySelectorAll('#gallery-chips .chip')];
            const minChipHeight = Math.min(...chips.map((c) => c.getBoundingClientRect().height));
            const allChipsHaveAriaPressed = chips.every((c) => c.hasAttribute('aria-pressed'));

            const thumbRect = firstThumb?.getBoundingClientRect();
            const imgRect = firstImg?.getBoundingClientRect();
            const imgObjectFit = firstImg ? getComputedStyle(firstImg).objectFit : '';
            const subMarginBottom = firstSub ? parseFloat(getComputedStyle(firstSub).marginBottom) : -1;

            return {
              overflow,
              h1Count,
              mainCount,
              searchHasLabel: Boolean(document.querySelector('label[for="gallery-search"]')),
              countAriaLive: count?.getAttribute('aria-live'),
              cardCount: cards.length,
              uniqueTitles,
              bareBasicCount,
              firstCardTop: firstCard?.getBoundingClientRect().top ?? 9999,
              searchHeight: search?.getBoundingClientRect().height ?? 0,
              selectHeight: select?.getBoundingClientRect().height ?? 0,
              minChipHeight,
              allChipsHaveAriaPressed,
              navClippedTop: navLinks.some((r) => r.top < 0),
              navClippedBottom: navRect ? navLinks.some((r) => r.bottom > navRect.bottom + 1) : false,
              imgObjectFit,
              imgFitsThumb:
                Boolean(thumbRect && imgRect) &&
                imgRect.top >= thumbRect.top - 1 &&
                imgRect.bottom <= thumbRect.bottom + 1 &&
                imgRect.left >= thumbRect.left - 1 &&
                imgRect.right <= thumbRect.right + 1,
              subMarginBottom,
              colors: {
                bodyBg: getComputedStyle(document.body).backgroundColor,
                cardBg: firstCard ? getComputedStyle(firstCard).backgroundColor : '',
                tagColor: firstTag ? getComputedStyle(firstTag).color : '',
                tagBg: firstTag ? getComputedStyle(firstTag).backgroundColor : '',
                countColor: count ? getComputedStyle(count).color : '',
                subColor: firstSub ? getComputedStyle(firstSub).color : '',
              },
            };
          });

          assert.deepEqual(pageErrors, [], `Runtime page errors: ${pageErrors.join('; ')}`);
          assert.ok(metrics.overflow <= 0, `Horizontal overflow at ${vp.label}: ${metrics.overflow}px`);
          assert.equal(metrics.h1Count, 1, 'Expected exactly one <h1> on gallery page');
          assert.equal(metrics.mainCount, 1, 'Expected semantic <main> landmark');
          assert.equal(metrics.searchHasLabel, true, 'Search input must have an associated <label>');
          assert.equal(metrics.countAriaLive, 'polite', '#gallery-count must be aria-live="polite"');
          assert.equal(metrics.allChipsHaveAriaPressed, true, 'All chips must expose aria-pressed');
          assert.ok(metrics.cardCount >= 280, `Expected full gallery corpus, got ${metrics.cardCount}`);
          assert.equal(metrics.bareBasicCount, 0, 'No card may have bare "Basic" title');
          assert.equal(metrics.uniqueTitles, metrics.cardCount, 'All cards in All view must have unique titles');
          assert.ok(
            metrics.firstCardTop < vp.height - 60,
            `First card must be visible above the fold at ${vp.label} (top=${metrics.firstCardTop}, vh=${vp.height})`,
          );
          assert.equal(metrics.navClippedTop, false, `Nav link clipped above viewport at ${vp.label}`);
          assert.equal(metrics.navClippedBottom, false, `Nav link overflows nav bar at ${vp.label}`);
          assert.equal(metrics.imgObjectFit, 'contain', 'Card thumbnails must use object-fit: contain');
          assert.equal(metrics.imgFitsThumb, true, 'Card thumbnail image must stay inside .thumb bounds');
          assert.equal(metrics.subMarginBottom, 0, 'Card .sub must not inherit 28px .section .sub margin');

          if (vp.isPhone) {
            assert.ok(metrics.searchHeight >= 44, `Phone search height ${metrics.searchHeight} < 44`);
            assert.ok(metrics.selectHeight >= 44, `Phone family select height ${metrics.selectHeight} < 44`);
            assert.ok(metrics.minChipHeight >= 44, `Phone chip height ${metrics.minChipHeight} < 44`);
          }

          // Contrast checks (WCAG AA >= 4.5:1)
          const bodyBg = parseColor(metrics.colors.bodyBg);
          const cardBg = parseColor(metrics.colors.cardBg);
          const tagFg = parseColor(metrics.colors.tagColor);
          const tagBgRaw = parseColor(metrics.colors.tagBg);
          const countFg = parseColor(metrics.colors.countColor);
          const subFg = parseColor(metrics.colors.subColor);

          const bodyRgb = [bodyBg.r, bodyBg.g, bodyBg.b];
          const cardRgb = [cardBg.r, cardBg.g, cardBg.b];
          const tagBgRgb = compositeOver(tagBgRaw, cardRgb);

          const tagContrast = contrastRatio([tagFg.r, tagFg.g, tagFg.b], tagBgRgb);
          const countContrast = contrastRatio([countFg.r, countFg.g, countFg.b], bodyRgb);
          const subContrast = contrastRatio([subFg.r, subFg.g, subFg.b], cardRgb);

          assert.ok(tagContrast >= 4.5, `Tag contrast too low at ${vp.label}: ${tagContrast.toFixed(2)}`);
          assert.ok(countContrast >= 4.5, `Count contrast too low at ${vp.label}: ${countContrast.toFixed(2)}`);
          assert.ok(subContrast >= 4.5, `Card sub contrast too low at ${vp.label}: ${subContrast.toFixed(2)}`);
        } finally {
          await context.close();
        }
      });
    }

    // 2. Homepage featured cards: all 9 present including chart/01_bar, unique titles, Gantt link
    await runCheck('homepage featured cards verify chart/01_bar and unique titles', async () => {
      const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: 'dark' });
      const page = await context.newPage();
      try {
        await page.goto(baseUrl, { waitUntil: 'networkidle' });
        await page.waitForSelector('[data-featured-gallery] a.card', { timeout: 10000 });
        const featured = await page.evaluate(() => {
          const cards = [...document.querySelectorAll('[data-featured-gallery] a.card')];
          return cards.map((c) => ({
            id: c.dataset.cardId,
            title: c.querySelector('.title')?.textContent?.trim(),
            href: c.getAttribute('href'),
            ariaLabel: c.getAttribute('aria-label'),
          }));
        });
        assert.equal(featured.length, 9, `Expected 9 featured cards, got ${featured.length}`);
        assert.ok(featured.some((f) => f.id === 'chart/01_bar'), 'Featured cards must include chart/01_bar');
        assert.ok(!featured.some((f) => f.title === 'Basic'), 'No featured card may be bare "Basic"');
        assert.equal(new Set(featured.map((f) => f.title)).size, 9, 'All 9 featured titles must be unique');

        if (screenshotsDir) {
          await page.locator('[data-featured-gallery]').scrollIntoViewIfNeeded();
          await page.waitForTimeout(150);
          await page.screenshot({ path: join(screenshotsDir, 'after-home-featured-1440.png') });
        }

        // Click featured Gantt card -> deep link lands in gallery spotlight with focus
        await page.locator('[data-featured-gallery] a.card[data-card-id="gantt/01_basic"]').click();
        await page.waitForURL(/\/gallery\/\?open=gantt(%2F|\/)01_basic/);
        await waitForGalleryReady(page);

        const activeId = await page.evaluate(() => document.activeElement?.id || document.activeElement?.tagName);
        assert.equal(activeId, 'gallery-spotlight', 'Featured Gantt deep link must focus #gallery-spotlight');
      } finally {
        await context.close();
      }
    });

    // 3. Deep link (?open=gantt/01_basic) across desktop, mobile & reduced-motion + dismiss + missing ID
    await runCheck('deep-link spotlight focus, reduced-motion, dismiss, and unknown open ID', async () => {
      for (const cfg of [
        { label: '1440', width: 1440, height: 900, reducedMotion: 'no-preference' },
        { label: '390', width: 390, height: 844, reducedMotion: 'reduce' },
      ]) {
        const context = await browser.newContext({
          viewport: { width: cfg.width, height: cfg.height },
          colorScheme: 'dark',
          reducedMotion: cfg.reducedMotion,
        });
        const page = await context.newPage();
        try {
          await page.goto(`${baseUrl}gallery/?open=gantt%2F01_basic`, { waitUntil: 'networkidle' });
          await waitForGalleryReady(page);
          await page.waitForSelector('#gallery-spotlight:not([hidden]) img', { timeout: 5000 });

          if (screenshotsDir) {
            await page.screenshot({ path: join(screenshotsDir, `after-deep-link-gantt-${cfg.label}.png`) });
          }

          const info = await page.evaluate(() => {
            const spotlight = document.getElementById('gallery-spotlight');
            const rect = spotlight.getBoundingClientRect();
            const card = document.querySelector('[data-card-id="gantt/01_basic"]');
            return {
              activeId: document.activeElement?.id || document.activeElement?.tagName,
              scrollY: window.scrollY,
              spotlightHidden: spotlight.hidden,
              spotlightTop: rect.top,
              spotlightBottom: rect.bottom,
              headingText: document.getElementById('spotlight-heading')?.textContent?.trim(),
              cardSelected: card?.classList.contains('is-selected') ?? false,
              cardAriaCurrent: card?.getAttribute('aria-current'),
            };
          });

          assert.equal(info.spotlightHidden, false, 'Spotlight must be visible for ?open=gantt/01_basic');
          assert.equal(info.activeId, 'gallery-spotlight', `Focus must be on spotlight, got ${info.activeId}`);
          assert.equal(info.headingText, 'Gantt: Basic', 'Spotlight must show disambiguated title');
          assert.equal(info.cardSelected, true, 'Matching card in grid must be marked .is-selected');
          assert.equal(info.cardAriaCurrent, 'true', 'Matching card must set aria-current="true"');
          assert.ok(info.scrollY < 200, `Deep link should not make a jarring jump (scrollY=${info.scrollY})`);
          assert.ok(info.spotlightTop >= 0 && info.spotlightTop < cfg.height * 0.5, 'Spotlight must appear above fold');

          // Keyboard navigation from spotlight lands directly on a spotlight action
          // (on macOS WebKit, default Tab skips <a> links unless Alt+Tab is used).
          await page.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab');
          const firstTabAction = await page.evaluate(() => document.activeElement?.dataset?.action);
          assert.equal(firstTabAction, 'open-studio', 'First keyboard Tab from spotlight must focus Open in Studio link');

          // Dismiss clears ?open= and moves focus to #gallery-search
          await page.locator('[data-action="dismiss-spotlight"]').click();
          const afterDismiss = await page.evaluate(() => ({
            search: window.location.search,
            spotlightHidden: document.getElementById('gallery-spotlight').hidden,
            activeId: document.activeElement?.id,
          }));
          assert.equal(afterDismiss.search, '', 'Dismissing spotlight must clear ?open= from URL');
          assert.equal(afterDismiss.spotlightHidden, true, 'Spotlight must hide on dismiss');
          assert.equal(afterDismiss.activeId, 'gallery-search', 'Dismissing spotlight must move focus cleanly');

          // Unknown ?open= renders clean notice without throwing
          await page.goto(`${baseUrl}gallery/?open=missing%2Fdiagram`, { waitUntil: 'networkidle' });
          await waitForGalleryReady(page);
          const missingText = await page.locator('#gallery-spotlight').textContent();
          assert.ok(missingText.includes('missing/diagram'), 'Unknown ?open= must explain missing diagram');
        } finally {
          await context.close();
        }
      }
    });

    // 4. Search + Family + Navigate to Studio + Browser Back preserves BOTH query and family
    await runCheck('search query and family survive navigation to Studio and browser Back', async () => {
      const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, colorScheme: 'dark' });
      const page = await context.newPage();
      try {
        await page.goto(`${baseUrl}gallery/`, { waitUntil: 'networkidle' });
        await waitForGalleryReady(page);

        await page.locator('#gallery-chips .chip[data-family="sequence"]').click();
        await page.fill('#gallery-search', 'loop');
        // Click immediately (even before debounce fires!) to verify synchronous flush.
        await page.waitForSelector('#gallery-grid a.card[data-card-id="sequence/05_alt_opt_loop"]');
        await page.locator('#gallery-grid a.card[data-card-id="sequence/05_alt_opt_loop"]').click();
        await page.waitForURL(/\/editor\/\?open=sequence(%2F|\/)05_alt_opt_loop/);

        await page.goBack({ waitUntil: 'networkidle' });
        await page.waitForURL(/\/gallery\//);
        await waitForGalleryReady(page);

        const restored = await page.evaluate(() => ({
          search: window.location.search,
          inputValue: document.getElementById('gallery-search')?.value,
          selectValue: document.getElementById('gallery-family-select')?.value,
          activeChip: document.querySelector('#gallery-chips .chip.active')?.dataset?.family,
          cardCount: document.querySelectorAll('#gallery-grid a.card').length,
          firstCardId: document.querySelector('#gallery-grid a.card')?.dataset?.cardId,
        }));

        assert.equal(restored.search, '?family=sequence&q=loop', `URL lost query on Back: ${restored.search}`);
        assert.equal(restored.inputValue, 'loop', `Search input lost query on Back: ${restored.inputValue}`);
        assert.equal(restored.selectValue, 'sequence', 'Family select must stay sequence on Back');
        assert.equal(restored.activeChip, 'sequence', 'Family chip must stay sequence on Back');
        assert.equal(restored.cardCount, 1, 'Filtered card count must stay 1 on Back');
        assert.equal(restored.firstCardId, 'sequence/05_alt_opt_loop');

        // Also test in-page popstate Back from Reset filters
        await page.locator('#gallery-reset').click();
        assert.equal(await page.evaluate(() => window.location.search), '');
        await page.goBack();
        assert.equal(await page.evaluate(() => document.getElementById('gallery-search')?.value), 'loop');
        assert.equal(await page.evaluate(() => document.getElementById('gallery-family-select')?.value), 'sequence');
      } finally {
        await context.close();
      }
    });

    // 5. Dead-end compound filter (Gantt + sequence) visible above fold on phone + keyboard recovery
    await runCheck('compound filter dead-end is visible above fold on 390px and keyboard-recoverable', async () => {
      const context = await browser.newContext({ viewport: { width: 390, height: 844 }, colorScheme: 'dark' });
      const page = await context.newPage();
      try {
        await page.goto(`${baseUrl}gallery/`, { waitUntil: 'networkidle' });
        await waitForGalleryReady(page);

        await page.selectOption('#gallery-family-select', 'gantt');
        await page.fill('#gallery-search', 'sequence');
        await page.waitForSelector('.gallery-empty');

        if (screenshotsDir) {
          await page.screenshot({ path: join(screenshotsDir, 'after-dead-end-390.png') });
        }

        const emptyMetrics = await page.evaluate(() => {
          const box = document.querySelector('.gallery-empty');
          const rect = box.getBoundingClientRect();
          const allFamBtn = box.querySelector('[data-empty-action="all-families"]');
          const resetBtn = box.querySelector('[data-empty-action="reset-all"]');
          const toolbarReset = document.getElementById('gallery-reset');
          return {
            top: rect.top,
            bottom: rect.bottom,
            hasAllFamBtn: Boolean(allFamBtn),
            allFamText: allFamBtn?.textContent?.trim(),
            hasResetBtn: Boolean(resetBtn),
            toolbarResetVisible: !toolbarReset.hidden,
          };
        });

        assert.ok(emptyMetrics.top < 520, `Empty state must be visible above fold on 390px (top=${emptyMetrics.top})`);
        assert.equal(emptyMetrics.hasAllFamBtn, true, 'Empty state should offer "Search all families"');
        assert.equal(emptyMetrics.hasResetBtn, true, 'Empty state must offer "Reset all filters"');
        assert.equal(emptyMetrics.toolbarResetVisible, true, 'Toolbar reset button must be visible');

        // Activate "Search all families" via keyboard
        await page.locator('[data-empty-action="all-families"]').focus();
        await page.keyboard.press('Enter');
        await page.waitForSelector('#gallery-grid a.card');
        const widened = await page.evaluate(() => ({
          family: document.getElementById('gallery-family-select')?.value,
          query: document.getElementById('gallery-search')?.value,
          cards: document.querySelectorAll('#gallery-grid a.card').length,
          activeIsCard: document.activeElement?.classList?.contains('card') ?? false,
        }));
        assert.equal(widened.family, 'all');
        assert.equal(widened.query, 'sequence');
        assert.ok(widened.cards >= 20, `Expected sequence matches across all families, got ${widened.cards}`);
        assert.equal(widened.activeIsCard, true, 'Focus should land on first matching card after widening');

        // Re-trigger dead-end and verify Reset all filters returns to full corpus + focuses search
        await page.selectOption('#gallery-family-select', 'gantt');
        await page.waitForSelector('[data-empty-action="reset-all"]');
        await page.locator('[data-empty-action="reset-all"]').focus();
        await page.keyboard.press('Enter');
        const resetState = await page.evaluate(() => ({
          family: document.getElementById('gallery-family-select')?.value,
          query: document.getElementById('gallery-search')?.value,
          cards: document.querySelectorAll('#gallery-grid a.card').length,
          activeId: document.activeElement?.id,
        }));
        assert.equal(resetState.family, 'all');
        assert.equal(resetState.query, '');
        assert.ok(resetState.cards >= 280);
        assert.equal(resetState.activeId, 'gallery-search');
      } finally {
        await context.close();
      }
    });

    // 6. All-families drawer, Escape key, keyboard focus rings, and unknown ?family= fallback
    await runCheck('all-families drawer, Escape handling, focus rings, and unknown ?family= notice', async () => {
      const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, colorScheme: 'dark' });
      const page = await context.newPage();
      try {
        await page.goto(`${baseUrl}gallery/?family=bogus-family`, { waitUntil: 'networkidle' });
        await waitForGalleryReady(page);
        const noticeText = await page.locator('#gallery-notice').textContent();
        assert.ok(noticeText.includes('bogus-family'), 'Unknown ?family= must surface a helpful notice');
        assert.equal(await page.evaluate(() => window.location.search), '', 'Invalid ?family= should be cleaned from URL');

        // Quick-rail chip keyboard activation preserves focus on the activated chip (never drops to body)
        await page.locator('#gallery-chips .chip[data-family="sequence"]').focus();
        await page.keyboard.press('Enter');
        const activeAfterRailEnter = await page.evaluate(() => ({
          tag: document.activeElement?.tagName,
          family: document.activeElement?.dataset?.family,
          pressed: document.activeElement?.getAttribute('aria-pressed'),
        }));
        assert.equal(activeAfterRailEnter.tag, 'BUTTON');
        assert.equal(activeAfterRailEnter.family, 'sequence', 'Quick-rail chip Enter must keep focus on active chip');
        assert.equal(activeAfterRailEnter.pressed, 'true');

        // Open all-families drawer and select a non-quick family (Chen ER)
        await page.locator('#gallery-families-toggle').click();
        await page.waitForSelector('#gallery-all-families:not([hidden]) .chip[data-family="chen"]');
        const drawerHeadingTags = await page.evaluate(() =>
          [...document.querySelectorAll('.gallery-family-group-title')].map((el) => el.tagName),
        );
        assert.ok(
          drawerHeadingTags.length > 0 && drawerHeadingTags.every((t) => t === 'H2'),
          `All-families group headings must be H2 (no heading-level skip), got ${drawerHeadingTags.join(',')}`,
        );
        await page.locator('#gallery-all-families .chip[data-family="chen"]').click();

        const afterChen = await page.evaluate(() => ({
          drawerHidden: document.getElementById('gallery-all-families').hidden,
          selectValue: document.getElementById('gallery-family-select').value,
          pinnedChip: document.querySelector('#gallery-chips .chip[data-family="chen"]')?.textContent?.trim(),
          activeTag: document.activeElement?.dataset?.family,
          cardCount: document.querySelectorAll('#gallery-grid a.card').length,
        }));
        assert.equal(afterChen.drawerHidden, true, 'Drawer should close after selecting a family');
        assert.equal(afterChen.selectValue, 'chen');
        assert.ok(afterChen.pinnedChip?.startsWith('Chen ER'), 'Selected family should be pinned in quick rail');
        assert.equal(afterChen.activeTag, 'chen', 'Focus should move to active chip in rail after drawer closes');
        assert.equal(afterChen.cardCount, 4);

        // Escape in search clears query cleanly
        await page.fill('#gallery-search', 'weak');
        await page.keyboard.press('Escape');
        assert.equal(await page.evaluate(() => document.getElementById('gallery-search').value), '');

        // Genuine keyboard Tab focus onto #gallery-search shows a visible focus ring
        await page.locator('#gallery-family-select').focus();
        await page.keyboard.press('Shift+Tab');
        const keyboardFocusCheck = await page.evaluate(() => {
          const active = document.activeElement;
          return {
            id: active?.id,
            outlineStyle: active ? getComputedStyle(active).outlineStyle : 'none',
            matchesFocusVisible: active ? active.matches(':focus-visible') : false,
          };
        });
        assert.equal(keyboardFocusCheck.id, 'gallery-search', 'Shift+Tab from family select should focus search');
        assert.equal(keyboardFocusCheck.matchesFocusVisible, true, 'Keyboard focus should match :focus-visible');
        assert.notEqual(keyboardFocusCheck.outlineStyle, 'none', 'Keyboard-focused search input must show visible outline');
      } finally {
        await context.close();
      }
    });

    console.log(`[gallery-browser] OK: ${results.length}/${results.length} browser checks passed (${browserName})`);
  } finally {
    await browser.close();
    if (serverInfo) {
      await new Promise((res) => serverInfo.server.close(res));
    }
  }
}

run().catch((err) => {
  console.error('[gallery-browser] FAILED:', err);
  process.exit(1);
});
