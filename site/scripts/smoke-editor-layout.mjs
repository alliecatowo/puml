import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const base = new URL(process.argv[2] || 'http://127.0.0.1:1111/');
if (!base.pathname.endsWith('/')) base.pathname += '/';

const browser = await chromium.launch({
  executablePath: process.env.PUML_CHROMIUM_EXECUTABLE,
});
const viewports = [
  { width: 320, height: 740, mobile: true, colorScheme: 'dark' },
  { width: 390, height: 844, mobile: true, colorScheme: 'dark' },
  { width: 1024, height: 900, mobile: false, colorScheme: 'light' },
  { width: 1440, height: 900, mobile: false, colorScheme: 'dark' },
];

try {
  for (const { width, height, mobile, colorScheme } of viewports) {
    const context = await browser.newContext({
      viewport: { width, height },
      isMobile: mobile,
      hasTouch: mobile,
      colorScheme,
      permissions: ['clipboard-read', 'clipboard-write'],
    });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(15_000);
      await page.goto(base.toString());
      await assertNoOverflow(page, width);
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
        await reset.click();
        await preview.waitFor();
        assert.equal((await source.innerText()).trim(), defaultText.trim());
        assert.equal(await diagnostics.boundingBox(), null);

        await example.selectOption('sequence/01_basic');
        await page.getByRole('status').filter({ hasText: /^Loaded / }).waitFor();
        await preview.waitFor();
        const [svg] = await Promise.all([page.waitForEvent('download'), download.click()]);
        assert.equal(svg.suggestedFilename(), 'diagram.svg');
        assert.equal(await svg.failure(), null);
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
