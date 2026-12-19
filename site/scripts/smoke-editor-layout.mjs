import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { chromium, webkit } from 'playwright';

const base = new URL(process.argv[2] || 'http://127.0.0.1:1111/');
if (!base.pathname.endsWith('/')) base.pathname += '/';

const useWebKit = process.env.PUML_BROWSER === 'webkit';
const browser = useWebKit
  ? await webkit.launch()
  : await chromium.launch({ executablePath: process.env.PUML_CHROMIUM_EXECUTABLE });
const viewports = [
  { width: 320, height: 740, mobile: true, colorScheme: 'dark' },
  { width: 375, height: 667, mobile: true, colorScheme: 'light' },
  { width: 390, height: 844, mobile: true, colorScheme: 'dark' },
  { width: 900, height: 800, mobile: false, colorScheme: 'dark' },
  { width: 1024, height: 900, mobile: false, colorScheme: 'light' },
  { width: 1440, height: 900, mobile: false, colorScheme: 'dark' },
  { width: 1920, height: 1080, mobile: false, colorScheme: 'light' },
];

try {
  for (const { width, height, mobile, colorScheme } of viewports) {
    const context = await browser.newContext({
      viewport: { width, height },
      isMobile: mobile,
      hasTouch: mobile,
      colorScheme,
    });
    try {
      const page = await context.newPage();
      // Exercise Copy without changing the host clipboard.
      await page.addInitScript(() => {
        let clipboard = '';
        Object.defineProperty(navigator, 'clipboard', { value: {
          async writeText(text) { clipboard = text; },
          async readText() { return clipboard; },
        } });
      });
      page.setDefaultTimeout(15_000);
      await page.goto(base.toString());
      await assertNoOverflow(page, width);
      const main = page.getByRole('main');
      assert.equal(await main.count(), 1, 'homepage has one main landmark');
      assert((await main.locator('code').allTextContents()).filter((text) => text === '.puml').length >= 2,
        'homepage prose renders .puml references as inline code');
      assert.doesNotMatch(await main.innerText(), /`\.puml`/, 'homepage has no raw .puml backticks');
      const nav = page.getByRole('navigation', { name: 'Primary' });
      const navBox = await nav.boundingBox();
      assert(navBox, 'primary navigation must have a box');
      for (const link of await nav.getByRole('link').all()) {
        const box = await link.boundingBox();
        assert(box && box.y >= navBox.y && box.y + box.height <= navBox.y + navBox.height,
          `at ${width}px, all links fit inside the navigation`);
      }
      const cli = page.getByLabel('CLI installation commands');
      if (mobile) {
        assert(await cli.evaluate((node) => node.scrollWidth > node.clientWidth),
          `at ${width}px, the CLI example should scroll inside its code block`);
      }

      await page.goto(new URL('editor/', base).toString());
      const source = page.getByRole('textbox', { name: 'Diagram source' });
      const example = page.getByRole('combobox', { name: 'Example' });
      const dialect = page.getByRole('combobox', { name: 'Diagram dialect' });
      const reset = page.getByRole('button', { name: 'Reset', exact: true });
      const copy = page.getByRole('button', { name: 'Copy', exact: true });
      const render = page.getByRole('button', { name: 'Render', exact: true });
      const download = page.getByRole('button', { name: 'Download SVG' });
      const preview = page.locator('#preview-stage > svg').first();
      const diagnostics = page.locator('#diagnostics-panel');
      await source.waitFor();
      await preview.waitFor();
      await assertNoOverflow(page, width);
      assert.equal(await diagnostics.boundingBox(), null, 'empty diagnostics must take up no space');
      await assertPaneHeadersFit(page);
      await assertDialectWidth(dialect);
      if (width === 1920) {
        const workspace = await page.locator('.studio > .container').boundingBox();
        assert(workspace && workspace.width >= width * 0.85, 'Studio uses at least 85% of the wide viewport');
      }

      for (const control of [example, dialect, reset, copy, render, download]) {
        const box = await control.boundingBox();
        assert(box && box.x >= 0 && box.x + box.width <= width,
          `at ${width}px, the whole control fits in the viewport`);
        if (mobile) assert(box.height >= 44, 'phone controls need a 44px touch target');
      }
      await assertViewportBarFits(page, { width, mobile });
      if (mobile) {
        await assertTouchTarget(page.locator('.site-nav .brand'), `at ${width}px, .site-nav .brand`);
        for (const footerLink of await page.locator('.site-footer a').all()) {
          await assertTouchTarget(footerLink, `at ${width}px, footer link`);
        }
      }

      const sourcePane = await page.getByRole('region', { name: 'source.puml' }).boundingBox();
      const previewPane = page.getByRole('region', { name: 'preview.svg' });
      const previewBox = await previewPane.boundingBox();
      assert(sourcePane && previewBox, 'both studio panes must have a box');
      if (mobile) {
        assert(sourcePane.y + sourcePane.height <= previewBox.y, 'phone panes stack in source order');
        await page.getByRole('link', { name: 'Jump to preview' }).click();
        assert(await previewPane.evaluate((node) => node === document.activeElement),
          'the preview jump must move keyboard focus to its destination');
        const sourceJump = page.getByRole('link', { name: 'Jump to source' });
        const sourceJumpBox = await sourceJump.boundingBox();
        assert(sourceJumpBox && sourceJumpBox.x >= 0 && sourceJumpBox.x + sourceJumpBox.width <= width,
          `at ${width}px, Source jump link fits in the viewport`);
        assert(sourceJumpBox.height >= 44, 'Source jump link needs a 44px touch target');
        await sourceJump.click();
        assert(await source.evaluate((node) => node === document.activeElement),
          'the source jump must return keyboard focus to the source editor');
      } else {
        assert(sourcePane.x + sourcePane.width <= previewBox.x && sourcePane.y === previewBox.y,
          'desktop keeps the source and preview side by side');
      }

      await source.focus();
      await page.keyboard.press('Tab');
      assert(await dialect.evaluate((node) => node === document.activeElement),
        'Tab must reach the dialect selector from the source editor');

      if (colorScheme === 'light' && width === 1024) {
        await assertLightSelectionContrast(page, source);
      }

      if (width === 320 || width === 900 || width === 1024) {
        await checkPageDownloads(page, { source, dialect, preview, render, download, reset, mobile });
      }

      if (width === 375 || width === 900 || width === 1440) {
        await checkWidePreviewViewport(page, {
          source, example, dialect, copy, preview, render, download, diagnostics, width, height, mobile,
        });
      }

      if (width === 390) {
        const defaultText = await source.innerText();
        await copy.click();
        const clipboard = await page.evaluate(() => navigator.clipboard.readText());
        assert.equal(clipboard.trim(), defaultText.trim());

        const missingInclude = new URL('examples/phone-test-missing.puml', base);
        await page.route(missingInclude.toString(), (route) => route.fulfill({ status: 404 }));
        await source.fill(defaultText.replace('@startuml', `@startuml\n!include ${missingInclude}`));
        await render.click();
        await diagnostics.getByText(/include failed:/).waitFor();
        assert(await download.isDisabled(), 'an incomplete preview cannot be exported');
        const pill = page.locator('#preview-status .include-pill');
        assert.equal(await pill.evaluate((node) => node.tagName), 'BUTTON',
          'include pill must be a native <button>');
        assert.equal(await pill.getAttribute('aria-expanded'), 'false',
          'include pill must initialize aria-expanded="false"');
        await assertTouchTarget(pill, `at ${width}px, .include-pill`);
        await focusWithKeyboard(page, pill);
        await page.keyboard.press('Space');
        assert.equal(await pill.getAttribute('aria-expanded'), 'true',
          'activating include pill must set aria-expanded="true"');
        const detail = page.locator('#preview-status .include-pill-detail');
        await detail.waitFor();
        const [detailBox, paneBounds] = await Promise.all([detail.boundingBox(), previewPane.boundingBox()]);
        assert(
          detailBox && paneBounds
            && detailBox.x >= paneBounds.x
            && detailBox.x + detailBox.width <= paneBounds.x + paneBounds.width + 1,
          'include pill detail must not clip past the right edge on narrow viewports',
        );
        await assertNoOverflow(page, width);
        await page.keyboard.press('Enter');
        await detail.waitFor({ state: 'hidden' });
        assert.equal(await pill.getAttribute('aria-expanded'), 'false',
          'collapsing include pill must restore aria-expanded="false"');
        await reset.click();
        await preview.waitFor();
        assert.equal((await source.innerText()).trim(), defaultText.trim());
        assert.equal(await diagnostics.boundingBox(), null);

        await checkPreviewRecovery(page, { source, preview, render, download, diagnostics, example });
        const delayedExample = new URL('examples/sequence/02_participants.puml', base).href;
        let finishExample;
        const hold = new Promise((resolve) => { finishExample = resolve; });
        await page.route(delayedExample, async (route) => {
          await hold;
          await route.fulfill({ body: '@startuml\nAlice -> Bob: superseded\n@enduml' });
        });
        const loading = page.waitForRequest(delayedExample);
        const finished = page.waitForEvent('requestfinished', (request) => request.url() === delayedExample);
        await example.selectOption('sequence/02_participants');
        await loading;
        await example.selectOption('sequence/01_basic');
        await page.getByRole('status').filter({ hasText: /^Loaded / }).waitFor();
        await preview.filter({ hasText: 'Hi there' }).waitFor();
        finishExample();
        await finished;
        await source.fill('@startuml\nAlice -> Bob: changed\n@enduml');
        await reset.click();
        assert.equal(await example.inputValue(), 'sequence/01_basic');
        assert.match(await source.innerText(), /Hi there/);
        const [svg] = await Promise.all([page.waitForEvent('download'), download.click()]);
        assert.equal(svg.suggestedFilename(), 'diagram.svg');
        assert.equal(await svg.failure(), null);
        assert.match(await readFile(await svg.path(), 'utf8'), /Hi there/);

        await checkWidePreviewViewport(page, {
          source, example, dialect, copy, preview, render, download, diagnostics, width, height, mobile,
        });

        await page.goto(new URL('guide/sequence/', base).toString());
        const fence = page.locator('.puml-fence-toggle').first();
        await focusWithKeyboard(page, fence);
        await page.keyboard.press('Enter');
        assert.equal(await fence.getAttribute('aria-expanded'), 'true');
      }
      console.log(`Studio layout and keyboard smoke passed at ${width} × ${height}`);
    } finally {
      await context.close();
    }
  }
} finally {
  await browser.close();
}

async function assertNoOverflow(page, width) {
  const pageWidth = await page.evaluate(() => document.documentElement.scrollWidth);
  assert.equal(pageWidth, width, `document width must fit the ${width}px viewport`);
}

async function assertPaneHeadersFit(page) {
  for (const header of await page.locator('.editor-shell .pane > header').all()) {
    assert(await header.evaluate((node) => node.scrollWidth <= node.clientWidth),
      'toolbar content fits inside its own pane');
  }
  const sourceHeader = await page.locator('.pane > header').first().boundingBox();
  for (const button of ['#reset-btn', '#copy-btn']) {
    const box = await page.locator(button).boundingBox();
    assert(sourceHeader && box && box.x >= sourceHeader.x
      && box.x + box.width <= sourceHeader.x + sourceHeader.width,
      `${button} fits horizontally inside the source header`);
  }
}

async function assertDialectWidth(dialect) {
  const box = await dialect.boundingBox();
  assert(box && box.width >= 125, 'dialect selector has room for its label');
}

async function focusWithKeyboard(page, control) {
  await control.focus();
  // Headless WebKit follows platform settings for tabbing to all controls.
  await page.keyboard.press(useWebKit ? 'Alt+Shift+Tab' : 'Shift+Tab');
  await page.keyboard.press(useWebKit ? 'Alt+Tab' : 'Tab');
  assert(await control.evaluate((node) => {
    const style = getComputedStyle(node);
    return node === document.activeElement && node.matches(':focus-visible')
      && style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) >= 2;
  }), 'keyboard traversal shows a visible outline on the control');
}

async function checkPreviewRecovery(page, { source, preview, render, download, diagnostics, example }) {
  const slow = new URL('examples/delayed.puml', base).href;
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  await page.route(slow, async (route) => {
    await gate;
    await route.fulfill({ body: 'Alice -> Bob: obsolete' });
  });
  const started = page.waitForRequest(slow);
  const finished = page.waitForEvent('requestfinished', (request) => request.url() === slow);
  await source.fill(`@startuml\n!include ${slow}\n@enduml`);
  await render.click();
  await started;
  assert(await download.isDisabled(), 'pending includes must block stale exports');
  const downloads = [];
  page.on('download', (file) => downloads.push(file));
  await source.focus();
  await page.keyboard.press('ControlOrMeta+s');
  await source.fill('@startuml\nAlice -> Bob: latest\n@enduml');
  await render.click();
  await preview.filter({ hasText: 'latest' }).waitFor();
  release();
  await finished;
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  assert.match(await preview.textContent(), /latest/);
  assert.equal(downloads.length, 0, 'keyboard save must also reject stale content');
  await source.focus();
  const [saved] = await Promise.all([page.waitForEvent('download'), page.keyboard.press('ControlOrMeta+s')]);
  const svg = await readFile(await saved.path(), 'utf8');
  assert.match(svg, /latest/);
  assert.doesNotMatch(svg, /obsolete/);

  await source.fill('@startuml\n!!!invalid syntax!!!\n@enduml');
  await render.click();
  await diagnostics.waitFor();
  assert(await download.isDisabled(), 'render errors must block downloads');
  const diagLoc = diagnostics.locator('.diag-loc').first();
  await assertTouchTarget(diagLoc, 'mobile .diag-loc');
  await focusWithKeyboard(page, diagLoc);
  await page.keyboard.press('Enter');
  assert(await source.evaluate((node) => node === document.activeElement),
    'activating a diagnostic location returns focus to the source');
  await source.fill('@startuml\nAlice -> Bob: recovered\n@enduml');
  await preview.filter({ hasText: 'recovered' }).waitFor();
  assert(await download.isEnabled());
  assert(await diagnostics.isHidden());

  const failed = new URL('examples/sequence/01_basic.puml', base).href;
  let finishExample;
  const holdExample = new Promise((resolve) => { finishExample = resolve; });
  await page.route(failed, async (route) => {
    await holdExample;
    await route.fulfill({ status: 404 });
  });
  try {
    const requested = page.waitForRequest(failed);
    await example.selectOption('sequence/01_basic');
    await requested;
    const title = await example.locator('option:checked').innerText();
    await page.locator('#editor-status-text').filter({ hasText: title }).waitFor();
    assert.match(await page.locator('#editor-status-text').innerText(), /^Loading /);
    assert.match(await source.innerText(), /recovered/);
    assert(await download.isDisabled(), 'loading an example blocks the previous download');

    await render.click();
    await page.locator('#preview-host[aria-busy="false"]').waitFor();
    assert(await download.isDisabled(), 'rendering while an example is pending must not re-enable download');
    const downloadCount = downloads.length;
    await source.focus();
    await page.keyboard.press('ControlOrMeta+s');
    finishExample();
    await page.getByRole('status').filter({ hasText: /Failed to load/ }).waitFor();
    assert.equal(downloads.length, downloadCount, 'keyboard export must stay blocked until the load settles');
    assert.equal(await example.inputValue(), '');
    assert.match(await source.innerText(), /recovered/);
    assert(await download.isEnabled(), 'failed example restores the current download');
  } finally {
    finishExample();
  }
  await page.unroute(failed);

  await page.addInitScript(() => {
    Object.defineProperty(window, 'localStorage', {
      get() { throw new DOMException('Denied', 'SecurityError'); },
    });
  });
  await page.reload();
  await source.waitFor();
  await preview.waitFor();
  await source.fill('@startuml\nAlice -> Bob: volatile\n@enduml');
  await preview.filter({ hasText: 'volatile' }).waitFor();
}

async function checkPageDownloads(page, { source, dialect, preview, render, download, reset, mobile }) {
  const picker = page.getByRole('combobox', { name: 'Preview page' });
  await dialect.selectOption('plantuml');
  await assertDialectWidth(dialect);
  await source.fill('@startuml\nAlice -> Bob: page-one\nnewpage\nAlice -> Bob: page-two\n@enduml');
  await render.click();
  await picker.waitFor();
  await assertPaneHeadersFit(page);
  await assertDialectWidth(dialect);
  assert.equal(await picker.inputValue(), '1');
  if (mobile) assert((await picker.boundingBox()).height >= 44);
  if (!mobile) {
    await source.focus();
    await page.keyboard.press('Tab');
    assert(await picker.evaluate((node) => node === document.activeElement),
      'Tab must reach the page selector when multiple pages are available');
  }
  // Headless browsers do not consistently expose the native option popup.
  await picker.selectOption({ label: 'Page 2 of 2' });
  await preview.filter({ hasText: 'page-two' }).waitFor();
  assert.equal(await page.locator('#preview-stage > svg').count(), 1);
  assert.equal(await page.locator('#preview-host svg').count(), 1);
  const [second] = await Promise.all([page.waitForEvent('download'), mobile ? download.tap() : download.click()]);
  assert.equal(second.suggestedFilename(), 'diagram-2.svg');
  const svg = await readFile(await second.path(), 'utf8');
  assert.match(svg, /page-two/);
  assert.doesNotMatch(svg, /page-one/);
  await picker.selectOption('1');
  await source.focus();
  const [first] = await Promise.all([page.waitForEvent('download'), page.keyboard.press('ControlOrMeta+s')]);
  assert.equal(first.suggestedFilename(), 'diagram-1.svg');
  assert.match(await readFile(await first.path(), 'utf8'), /page-one/);
  await reset.click();
  await picker.waitFor({ state: 'hidden' });
  await preview.filter({ hasText: 'Hello' }).waitFor();
  assert(await download.isEnabled());
}

async function assertViewportBarFits(page, { width, mobile }) {
  const bar = page.locator('#preview-viewport-bar');
  assert(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth),
    `at ${width}px, preview viewport toolbar fits inside the preview pane`);
  for (const btn of await bar.getByRole('button').all()) {
    const box = await btn.boundingBox();
    assert(box && box.x >= 0 && box.x + box.width <= width,
      `at ${width}px, viewport toolbar button fits in the viewport`);
    if (mobile) {
      assert(box.width >= 43.95 && box.height >= 43.95,
        `at ${width}px, viewport toolbar button needs a 44px touch target (got ${box.width.toFixed(1)}×${box.height.toFixed(1)})`);
    }
  }
}

async function waitTwoFrames(page) {
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
}

async function checkWidePreviewViewport(page, {
  source, example, dialect, copy, preview, render, download, diagnostics, width, height, mobile,
}) {
  const previewPane = page.locator('#preview-pane');
  const previewHost = page.locator('#preview-host');
  const zoomIn = page.getByRole('button', { name: 'Zoom in' });
  const zoomOut = page.getByRole('button', { name: 'Zoom out' });
  const fitBtn = page.getByRole('button', { name: 'Fit', exact: true });
  const actualBtn = page.getByRole('button', { name: 'Actual size (100%)' });
  const resetViewBtn = page.getByRole('button', { name: 'Reset view', exact: true });
  const expandBtn = page.locator('#preview-expand-btn');
  const readout = page.locator('#zoom-readout');

  // 1. Wide diagram with narrow centered top band (deployment/05)
  await example.selectOption('deployment/05_three_tier_cloud_onprem');
  await preview.filter({ hasText: 'CDN' }).waitFor();
  await waitTwoFrames(page);
  await assertNoOverflow(page, width);
  await assertPaneHeadersFit(page);
  await assertViewportBarFits(page, { width, mobile });

  const d05Metrics = await previewHost.evaluate((host) => {
    const svg = host.querySelector('#preview-stage > svg');
    const vb = (svg?.getAttribute('viewBox') || '').trim().split(/[\s,]+/).map(Number);
    const svgRect = svg.getBoundingClientRect();
    const hostRect = host.getBoundingClientRect();
    const cdnText = [...svg.querySelectorAll('text')].find((el) => el.textContent.trim() === 'CDN');
    const cdnRect = cdnText?.getBoundingClientRect();
    const scale = vb[2] > 0 ? svgRect.width / vb[2] : 1;
    return {
      viewBoxWidth: vb[2],
      scale,
      renderedNodeFontPx: scale * 13,
      renderedSmallFontPx: scale * 10,
      cdnHeight: cdnRect?.height || 0,
      cdnVisibleX: Boolean(cdnRect && cdnRect.left >= hostRect.left - 1 && cdnRect.right <= hostRect.right + 1),
      scrollTop: host.scrollTop,
      hostHeight: hostRect.height,
      pannable: host.getAttribute('data-pannable'),
      scrollBottom: host.getAttribute('data-scroll-bottom'),
    };
  });
  assert(d05Metrics.renderedNodeFontPx >= 11,
    `at ${width}px, deployment/05 13px node labels must render >= 11px (got ${d05Metrics.renderedNodeFontPx.toFixed(2)})`);
  assert(d05Metrics.renderedSmallFontPx >= 9,
    `at ${width}px, deployment/05 10px labels must render >= 9px (got ${d05Metrics.renderedSmallFontPx.toFixed(2)})`);
  assert(d05Metrics.cdnHeight >= 10, `at ${width}px, CDN label must have measurable height`);
  assert.equal(d05Metrics.scrollTop, 0, 'initial top-content focal point starts at top');
  assert(d05Metrics.cdnVisibleX, `at ${width}px, deployment/05 opens framed on the top Internet/CDN column`);
  assert.equal(d05Metrics.pannable, 'true');
  assert.equal(d05Metrics.scrollBottom, 'true');
  if (mobile) {
    assert(d05Metrics.hostHeight <= 525, `at ${width}px, stacked preview viewport stays bounded`);
  }

  // 2. Wide diagram with split top band (deployment/06) left-aligns onto Namespace: frontend
  await example.selectOption('deployment/06_kubernetes_pods_containers');
  await preview.filter({ hasText: 'sidecar-logger' }).waitFor();
  await waitTwoFrames(page);
  await assertNoOverflow(page, width);

  const d06Metrics = await previewHost.evaluate((host) => {
    const svg = host.querySelector('#preview-stage > svg');
    const vb = (svg?.getAttribute('viewBox') || '').trim().split(/[\s,]+/).map(Number);
    const svgRect = svg.getBoundingClientRect();
    const hostRect = host.getBoundingClientRect();
    const slText = [...svg.querySelectorAll('text')].find((el) => el.textContent.trim() === 'sidecar-logger');
    const slRect = slText?.getBoundingClientRect();
    const scale = vb[2] > 0 ? svgRect.width / vb[2] : 1;
    return {
      viewBoxWidth: vb[2],
      scale,
      renderedNodeFontPx: scale * 13,
      renderedSmallFontPx: scale * 10,
      scrollTop: host.scrollTop,
      slVisibleX: Boolean(slRect && slRect.left >= hostRect.left - 1 && slRect.right <= hostRect.right + 1),
    };
  });
  assert(d06Metrics.renderedNodeFontPx >= 11, 'deployment/06 13px node labels render >= 11px');
  assert(d06Metrics.renderedSmallFontPx >= 9, 'deployment/06 10px labels render >= 9px');
  assert.equal(d06Metrics.scrollTop, 0);
  assert(d06Metrics.slVisibleX, `at ${width}px, deployment/06 opens framed on left-most top content`);

  // 3. Explicit Fit shows whole diagram with zero overflow inside preview host
  await fitBtn.click();
  await waitTwoFrames(page);
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'true');
  assert.equal(await actualBtn.getAttribute('aria-pressed'), 'false');
  const fitState = await previewHost.evaluate((host) => ({
    fitsX: host.scrollWidth <= host.clientWidth + 1,
    fitsY: host.scrollHeight <= host.clientHeight + 1,
    scrollLeft: host.scrollLeft,
    scrollTop: host.scrollTop,
    leftCue: host.getAttribute('data-scroll-left'),
    rightCue: host.getAttribute('data-scroll-right'),
    topCue: host.getAttribute('data-scroll-top'),
    bottomCue: host.getAttribute('data-scroll-bottom'),
  }));
  assert(fitState.fitsX && fitState.fitsY, `at ${width}px, Fit mode fits the whole diagram inside the box`);
  assert.equal(fitState.scrollLeft, 0);
  assert.equal(fitState.scrollTop, 0);
  assert.equal(fitState.leftCue, 'false');
  assert.equal(fitState.rightCue, 'false');
  assert.equal(fitState.topCue, 'false');
  assert.equal(fitState.bottomCue, 'false');
  const fitPercent = parseInt(await readout.innerText(), 10);
  assert(fitPercent > 0 && fitPercent < 100, `at ${width}px, Fit readout reflects shrunk scale (${fitPercent}%)`);

  const [fitDownload] = await Promise.all([page.waitForEvent('download'), download.click()]);
  const fitSvgText = await readFile(await fitDownload.path(), 'utf8');

  // 4. Explicit Actual size (100%) renders crisp 1:1 CSS pixels
  await actualBtn.click();
  await waitTwoFrames(page);
  assert.equal(await actualBtn.getAttribute('aria-pressed'), 'true');
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'false');
  assert.equal((await readout.innerText()).trim(), '100%');
  const actualWidth = await preview.evaluate((svg) => svg.getBoundingClientRect().width);
  assert(Math.abs(actualWidth - d06Metrics.viewBoxWidth) <= 2,
    `Actual size must render 1:1 CSS pixels (expected ~${d06Metrics.viewBoxWidth}, got ${actualWidth})`);

  // 5. Step zoom + / - and canonical Download SVG invariance
  await zoomIn.click();
  assert.equal((await readout.innerText()).trim(), '125%');
  assert.equal(await actualBtn.getAttribute('aria-pressed'), 'false');
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'false');

  const [zoomedDownload] = await Promise.all([page.waitForEvent('download'), download.click()]);
  const zoomedSvgText = await readFile(await zoomedDownload.path(), 'utf8');
  assert.equal(zoomedSvgText, fitSvgText, 'Download SVG must export identical canonical SVG at any zoom level');
  assert.match(zoomedSvgText, /viewBox="0 0 /);

  await zoomOut.click();
  assert.equal((await readout.innerText()).trim(), '100%');

  // 6. Keyboard focus, arrow panning, shortcuts, and non-hijacking in <select> / CodeMirror
  await resetViewBtn.click();
  await waitTwoFrames(page);
  await focusWithKeyboard(page, previewHost);
  const beforePan = await previewHost.evaluate((el) => ({ left: el.scrollLeft, top: el.scrollTop }));
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Shift+ArrowDown');
  const afterPan = await previewHost.evaluate((el) => ({ left: el.scrollLeft, top: el.scrollTop }));
  assert(afterPan.left > beforePan.left, 'ArrowRight pans viewport horizontally');
  assert(afterPan.top >= beforePan.top + 100, 'Shift+ArrowDown pans viewport vertically in large steps');

  if (!mobile) {
    const hostBox = await previewHost.boundingBox();
    assert(hostBox, 'preview host must have a box for drag-to-pan');
    const cx = hostBox.x + hostBox.width * 0.6;
    const cy = hostBox.y + hostBox.height * 0.5;
    await page.mouse.move(cx, cy);
    await page.mouse.down();
    await page.mouse.move(cx - 70, cy - 50, { steps: 4 });
    await page.mouse.up();
    const afterDrag = await previewHost.evaluate((el) => ({ left: el.scrollLeft, top: el.scrollTop }));
    assert(afterDrag.left > afterPan.left || afterDrag.top > afterPan.top,
      'desktop mouse drag pans the diagram preview');
  }

  await previewHost.focus();
  await page.keyboard.press('f');
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'true', 'f shortcut triggers Fit');
  await page.keyboard.press('1');
  assert.equal(await actualBtn.getAttribute('aria-pressed'), 'true', '1 shortcut triggers 100%');
  await page.keyboard.press('+');
  assert.equal((await readout.innerText()).trim(), '125%', '+ shortcut zooms in');
  await page.keyboard.press('-');
  assert.equal((await readout.innerText()).trim(), '100%', '- shortcut zooms out');
  await page.keyboard.press('0');
  assert.equal(await actualBtn.getAttribute('aria-pressed'), 'false', '0 shortcut resets view to Auto');
  assert.equal(await previewHost.evaluate((el) => el.scrollTop), 0);

  // Shortcuts must not hijack <select> inside #preview-pane or typing inside CodeMirror
  await dialect.focus();
  await page.keyboard.press('f');
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'false',
    'pressing f inside dialect select must not trigger preview Fit');

  await copy.click();
  const originalD06 = await page.evaluate(() => navigator.clipboard.readText());
  assert(originalD06.includes('@enduml'), 'clipboard read captures full CodeMirror source');

  await source.focus();
  await page.keyboard.type('f');
  assert.equal(await fitBtn.getAttribute('aria-pressed'), 'false',
    'typing f inside CodeMirror must not trigger preview Fit');
  await copy.click();
  const typedSource = await page.evaluate(() => navigator.clipboard.readText());
  assert.notEqual(typedSource, originalD06, 'typing f inside CodeMirror must insert text into the editor');

  // 7. Reset view never mutates .puml source text, and live edits + syntax error recovery preserve viewport
  const editedD06 = originalD06.replace('@startuml', "@startuml\n' viewport-check-1");
  await source.fill(editedD06);
  await render.click();
  await preview.filter({ hasText: 'sidecar-logger' }).waitFor();

  await zoomIn.click();
  assert.equal((await readout.innerText()).trim(), '125%');
  await previewHost.evaluate((el) => { el.scrollTop = 180; el.scrollLeft = 220; });
  await waitTwoFrames(page);
  const savedBeforeEdit = await previewHost.evaluate((el) => ({
    left: el.scrollLeft,
    top: el.scrollTop,
  }));
  assert(savedBeforeEdit.top > 100, 'scrollTop moved before live edit');

  // Live edit preserves zoom and scroll offsets
  const editedD06Two = editedD06.replace('viewport-check-1', 'viewport-check-2');
  await source.fill(editedD06Two);
  await render.click();
  await page.locator('#preview-host[aria-busy="false"]').waitFor();
  await preview.filter({ hasText: 'sidecar-logger' }).waitFor();
  await waitTwoFrames(page);
  const afterLiveEdit = await previewHost.evaluate((el) => ({
    left: el.scrollLeft,
    top: el.scrollTop,
  }));
  assert.equal((await readout.innerText()).trim(), '125%', 'live edit preserves zoom level');
  assert(Math.abs(afterLiveEdit.left - savedBeforeEdit.left) <= 2, 'live edit preserves scrollLeft');
  assert(Math.abs(afterLiveEdit.top - savedBeforeEdit.top) <= 2, 'live edit preserves scrollTop');

  // Transient syntax error disables zoom controls, then recovery restores viewport state
  await source.fill('@startuml\n!!!invalid syntax!!!\n@enduml');
  await render.click();
  await diagnostics.waitFor();
  await previewHost.locator('.preview-placeholder').waitFor();
  assert(await fitBtn.isDisabled(), 'Fit is disabled during render error');
  assert(await actualBtn.isDisabled(), 'Actual size is disabled during render error');
  assert(await resetViewBtn.isDisabled(), 'Reset view is disabled during render error');
  assert(await expandBtn.isEnabled(), 'Expand stays enabled during render error');
  assert.equal(await page.locator('#preview-stage').count(), 0, 'error placeholder leaves no stale preview-stage');

  await source.fill(editedD06Two);
  await render.click();
  await preview.filter({ hasText: 'sidecar-logger' }).waitFor();
  await waitTwoFrames(page);
  const afterRecovery = await previewHost.evaluate((el) => ({
    left: el.scrollLeft,
    top: el.scrollTop,
  }));
  assert.equal((await readout.innerText()).trim(), '125%', 'syntax error recovery preserves zoom level');
  assert(Math.abs(afterRecovery.left - savedBeforeEdit.left) <= 2, 'syntax error recovery preserves scrollLeft');
  assert(Math.abs(afterRecovery.top - savedBeforeEdit.top) <= 2, 'syntax error recovery preserves scrollTop');

  // Reset view restores auto top-content view without touching source
  await resetViewBtn.click();
  await waitTwoFrames(page);
  assert.equal(await previewHost.evaluate((el) => el.scrollTop), 0);
  await copy.click();
  const afterResetViewSource = await page.evaluate(() => navigator.clipboard.readText());
  assert.equal(afterResetViewSource, editedD06Two, 'Reset view must never modify .puml source');

  // 8. Expand / Exit full view (Esc) returns focus to #preview-expand-btn
  await expandBtn.click();
  await waitTwoFrames(page);
  assert(await previewPane.evaluate((el) => el.classList.contains('is-expanded')), 'Expand sets .is-expanded');
  assert.equal(await expandBtn.getAttribute('aria-pressed'), 'true');
  assert.equal((await expandBtn.innerText()).trim(), 'Exit full view');
  const expandedBox = await previewPane.boundingBox();
  assert(
    expandedBox && Math.abs(expandedBox.width - width) <= 2 && Math.abs(expandedBox.height - height) <= 2,
    `at ${width}px, expanded preview fills the viewport`,
  );
  await assertNoOverflow(page, width);

  const inertState = await page.evaluate(() => {
    const isInert = (sel) => {
      const el = document.querySelector(sel);
      return Boolean(el && (el.inert || el.closest('[inert]')));
    };
    return {
      inertCount: document.querySelectorAll('[inert]').length,
      sourceInert: isInert('#source-pane'),
      navInert: isInert('.site-nav'),
      footerInert: isInert('.site-footer'),
      previewInert: isInert('#preview-pane'),
    };
  });
  assert(
    inertState.inertCount > 0 && inertState.sourceInert && inertState.navInert
      && inertState.footerInert && !inertState.previewInert,
    `at ${width}px, expanded preview marks background landmarks inert`,
  );
  const visitedInside = new Set();
  for (let step = 0; step < 15; step += 1) {
    await page.keyboard.press(useWebKit ? 'Alt+Tab' : 'Tab');
    const active = await previewPane.evaluate((pane) => {
      const el = document.activeElement;
      return {
        inside: Boolean(el && pane.contains(el)),
        desc: `${el?.tagName || 'NONE'}#${el?.id || ''}`,
      };
    });
    assert(active.inside,
      `at ${width}px, expanded Tab step ${step + 1} escaped #preview-pane to ${active.desc}`);
    visitedInside.add(active.desc);
  }
  assert(visitedInside.size >= 2, `at ${width}px, expanded Tab traversal cycles across preview controls`);

  await page.keyboard.press('Escape');
  await waitTwoFrames(page);
  assert(await previewPane.evaluate((el) => !el.classList.contains('is-expanded')), 'Escape exits full view');
  assert.equal(await expandBtn.getAttribute('aria-pressed'), 'false');
  assert.equal((await expandBtn.innerText()).trim(), 'Expand');
  assert(await expandBtn.evaluate((node) => node === document.activeElement),
    'exiting full view via Escape returns focus to #preview-expand-btn');
  assert.equal(await page.evaluate(() => document.querySelectorAll('[inert]').length), 0,
    `at ${width}px, exiting full view clears inert from background elements`);

  // 8b. Escape from a focused <select> inside the expanded preview also exits (#1681)
  const frontendPicker = page.locator('#frontend-picker');
  await expandBtn.click();
  await waitTwoFrames(page);
  assert(await previewPane.evaluate((el) => el.classList.contains('is-expanded')),
    `at ${width}px, preview re-expands before select Escape check`);
  const pickerValueBefore = await frontendPicker.inputValue();
  await frontendPicker.focus();
  assert(await frontendPicker.evaluate((node) => node === document.activeElement),
    `at ${width}px, #frontend-picker is focused inside expanded preview`);
  await page.keyboard.press('Escape');
  await waitTwoFrames(page);
  assert(await previewPane.evaluate((el) => !el.classList.contains('is-expanded')),
    `at ${width}px, Escape from #frontend-picker exits full view`);
  assert(await expandBtn.evaluate((node) => node === document.activeElement),
    `at ${width}px, Escape from #frontend-picker returns focus to #preview-expand-btn`);
  assert.equal(await frontendPicker.inputValue(), pickerValueBefore,
    `at ${width}px, Escape from #frontend-picker preserves the selected dialect`);
  assert.equal(await page.evaluate(() => document.querySelectorAll('[inert]').length), 0,
    `at ${width}px, Escape from #frontend-picker clears inert from background elements`);

  // 9. Mobile return to editing
  if (mobile) {
    await page.getByRole('link', { name: 'Jump to source' }).click();
    assert(await source.evaluate((node) => node === document.activeElement),
      'Source jump link returns focus cleanly to editing');
  }
  await assertNoOverflow(page, width);
}

async function assertTouchTarget(locator, label) {
  const box = await locator.boundingBox();
  assert(
    box && box.width >= 43.95 && box.height >= 43.95,
    `${label} needs a >= 44px touch target (got ${box ? `${box.width.toFixed(1)}×${box.height.toFixed(1)}` : 'none'})`,
  );
}

async function assertLightSelectionContrast(page, source) {
  await source.click();
  await page.keyboard.press('ControlOrMeta+a');
  await waitTwoFrames(page);
  if ((await page.locator('.cm-selectionBackground').count()) === 0) {
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+a' : 'Control+a');
    await waitTwoFrames(page);
  }
  const metrics = await page.evaluate(() => {
    function parseColor(str) {
      if (!str || str === 'transparent' || str === 'none') return null;
      let m = str.match(/rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+%?))?\s*\)/i);
      if (m) {
        const a = m[4] === undefined ? 1 : (m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]));
        return { r: Number(m[1]), g: Number(m[2]), b: Number(m[3]), a };
      }
      m = str.match(/color\(\s*srgb\s+([\d.eE+-]+)\s+([\d.eE+-]+)\s+([\d.eE+-]+)(?:\s*\/\s*([\d.eE+-]+%?))?\s*\)/i);
      if (m) {
        const a = m[4] === undefined ? 1 : (m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]));
        return {
          r: Math.max(0, Math.min(255, Number(m[1]) * 255)),
          g: Math.max(0, Math.min(255, Number(m[2]) * 255)),
          b: Math.max(0, Math.min(255, Number(m[3]) * 255)),
          a,
        };
      }
      const c = document.createElement('canvas');
      c.width = 1;
      c.height = 1;
      const ctx = c.getContext('2d', { willReadFrequently: true });
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = str;
      ctx.fillRect(0, 0, 1, 1);
      const d = ctx.getImageData(0, 0, 1, 1).data;
      return { r: d[0], g: d[1], b: d[2], a: d[3] / 255 };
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
        const bg = parseColor(getComputedStyle(cur).backgroundColor);
        if (bg && bg.a > 0) layers.push(bg);
        if (bg && bg.a >= 0.999) break;
        cur = cur.parentElement;
      }
      let out = { r: 255, g: 255, b: 255, a: 1 };
      const bodyBg = parseColor(getComputedStyle(document.body).backgroundColor);
      if (bodyBg && bodyBg.a >= 0.999) out = bodyBg;
      for (let i = layers.length - 1; i >= 0; i -= 1) out = composite(layers[i], out);
      return out;
    }
    function relLum(c) {
      const lin = (v) => {
        const s = Math.max(0, Math.min(255, v)) / 255;
        return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
      };
      return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    }
    const selEl = [...document.querySelectorAll('.cm-selectionBackground')].find((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    });
    const contentEl = document.querySelector('.cm-content');
    if (!selEl || !contentEl) return { found: false };
    const bg = effectiveBg(selEl);
    const fgRaw = parseColor(getComputedStyle(contentEl).color);
    if (!fgRaw) return { found: false };
    const fg = composite(fgRaw, bg);
    const l1 = relLum(fg);
    const l2 = relLum(bg);
    const contrast = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    return {
      found: true,
      contrast: Number(contrast.toFixed(2)),
      bgLuminance: Number(l2.toFixed(4)),
      rawSelBg: getComputedStyle(selEl).backgroundColor,
    };
  });
  assert(metrics.found, 'light theme selection must render visible .cm-selectionBackground');
  assert(metrics.bgLuminance > 0.45,
    `light theme CM6 selection background must not be dark (lum=${metrics.bgLuminance}, raw=${metrics.rawSelBg})`);
  assert(metrics.contrast >= 4.5,
    `light theme CM6 selection text contrast must be >= 4.5:1 (got ${metrics.contrast}:1, raw=${metrics.rawSelBg})`);
}
