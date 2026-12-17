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
      const preview = page.locator('#preview-host svg').first();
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

      const sourcePane = await page.getByRole('region', { name: 'source.puml' }).boundingBox();
      const previewPane = page.getByRole('region', { name: 'preview.svg' });
      const previewBox = await previewPane.boundingBox();
      assert(sourcePane && previewBox, 'both studio panes must have a box');
      if (mobile) {
        assert(sourcePane.y + sourcePane.height <= previewBox.y, 'phone panes stack in source order');
        await page.getByRole('link', { name: 'Jump to preview' }).click();
        assert(await previewPane.evaluate((node) => node === document.activeElement),
          'the preview jump must move keyboard focus to its destination');
      } else {
        assert(sourcePane.x + sourcePane.width <= previewBox.x && sourcePane.y === previewBox.y,
          'desktop keeps the source and preview side by side');
      }

      await source.focus();
      await page.keyboard.press('Tab');
      assert(await dialect.evaluate((node) => node === document.activeElement),
        'Tab must reach the dialect selector from the source editor');

      if (width === 320 || width === 900 || width === 1024) {
        await checkPageDownloads(page, { source, dialect, preview, render, download, reset, mobile });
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
        await focusWithKeyboard(page, pill);
        await page.keyboard.press('Space');
        await pill.locator('.include-pill-detail').waitFor();
        await page.keyboard.press('Enter');
        await pill.locator('.include-pill-detail').waitFor({ state: 'hidden' });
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
  await focusWithKeyboard(page, diagnostics.locator('.diag-loc').first());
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
  assert.equal(await page.locator('#preview-host > svg').count(), 1);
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
