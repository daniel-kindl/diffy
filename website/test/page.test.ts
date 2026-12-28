import assert from 'node:assert/strict';
import type { Server } from 'node:http';
import { after, before, test } from 'node:test';
import { chromium, type Browser, type BrowserContextOptions, type Page } from 'playwright';
import { serve } from './site.ts';

// Each side of the breakpoint, the narrowest phone and a wide screen.
const WIDTHS = [320, 390, 640, 760, 761, 1024, 1280, 1440, 1920, 2560];

let browser: Browser;
let server: Server;
let url: string;

before(async () => {
  ({ server, url } = await serve());
  // CI uses the Chrome of the runner image. Without CHROME, Playwright uses its own Chromium.
  const chrome = process.env['CHROME'];
  browser = await chromium.launch(chrome === undefined ? {} : { executablePath: chrome });
});

after(async () => {
  await browser.close();
  server.close();
});

async function open(
  width: number,
  height = 900,
  options: BrowserContextOptions = {},
): Promise<Page> {
  const page = await browser.newPage({
    viewport: { width, height },
    reducedMotion: 'reduce',
    ...options,
  });
  await page.goto(url, { waitUntil: 'load' });
  if (options.javaScriptEnabled !== false) await page.evaluate(() => document.fonts.ready);
  return page;
}

void test('the page loads each file, and only from its own host', async () => {
  const page = await browser.newPage();
  const problems: string[] = [];
  page.on('request', (request) => {
    if (!request.url().startsWith(url)) problems.push(`other host: ${request.url()}`);
  });
  page.on('response', (response) => {
    if (!response.ok()) problems.push(`${String(response.status())}: ${response.url()}`);
  });
  page.on('pageerror', (error) => problems.push(error.message));
  await page.goto(url);
  for (const image of await page.locator('img').all()) {
    await image.scrollIntoViewIfNeeded();
    await image.evaluate((element: HTMLImageElement) => element.decode());
  }
  assert.deepEqual(problems, []);
  await page.close();
});

void test('no text is cut off, and no headline crosses the divider, at any width', async () => {
  for (const width of WIDTHS) {
    const page = await open(width);
    const problems = await page.evaluate(() => {
      const found: string[] = [];
      const limit = document.documentElement.clientWidth;
      if (document.documentElement.scrollWidth > limit) found.push('the page scrolls sideways');
      for (const element of document.querySelectorAll('h1, h2, .headline, p, li, a, pre')) {
        const side = element.closest('.side')?.getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(element);
        for (const box of range.getClientRects()) {
          if (box.left < (side?.left ?? 0) || box.right > (side?.right ?? limit)) {
            found.push(`cut off: ${element.textContent.trim().slice(0, 30)}`);
          }
        }
      }
      return [...new Set(found)];
    });
    assert.deepEqual(problems, [], `at ${String(width)} px`);
    await page.close();
  }
});

void test('the two halves of each window meet at the divider', async () => {
  for (const width of [761, 1440, 2560]) {
    const page = await open(width);
    const windows = await page.evaluate(() =>
      [...document.querySelectorAll('.pair')].flatMap((pair) => {
        const [before, after] = [...pair.querySelectorAll('.picture')].map((picture) =>
          picture.getBoundingClientRect(),
        );
        if (before === undefined || after === undefined) return [];
        const middle = document.documentElement.clientWidth / 2;
        return [
          Math.abs(before.right - middle),
          Math.abs(after.left - middle),
          Math.abs(before.top - after.top),
          Math.abs(before.bottom - after.bottom),
        ];
      }),
    );
    assert.equal(windows.length, 12);
    assert.ok(Math.max(...windows) <= 1, `at ${String(width)} px: ${windows.join()}`);
    await page.close();
  }
});

void test('the first screen shows both headlines, and the downloads on a computer', async () => {
  for (const [width, height, selector] of [
    [1440, 900, '.hero h1, .hero .headline, .hero [data-download]'],
    [1280, 720, '.hero h1, .hero .headline, .hero [data-download]'],
    [390, 844, '.hero h1, .hero .headline, header a'],
  ] as const) {
    const page = await open(width, height);
    const low = await page
      .locator(selector)
      .evaluateAll((all) => all.map((element) => element.getBoundingClientRect().bottom));
    assert.ok(low.length >= 4);
    assert.ok(Math.max(...low) <= height, `at ${String(width)} x ${String(height)}`);
    await page.close();
  }
});

void test('the fix lands when the visitor sees it, and stays', async () => {
  const page = await open(1440, 900, { reducedMotion: 'no-preference' });
  const earlier = page.locator('.earlier');
  const opacity = (): Promise<string> =>
    earlier.evaluate((element) => getComputedStyle(element).opacity);
  assert.equal(await opacity(), '0');
  await earlier.evaluate((element) => {
    element.parentElement?.scrollIntoView({ block: 'center', behavior: 'instant' });
  });
  await page.waitForFunction(() => {
    const element = document.querySelector('.earlier');
    return element !== null && getComputedStyle(element).opacity === '1';
  });
  await earlier.evaluate((element) =>
    Promise.all(element.getAnimations().map((animation) => animation.finished)),
  );
  assert.equal(await opacity(), '0');
  await page.close();
});

void test('nothing moves when the visitor asks for reduced motion', async () => {
  const page = await open(1440);
  await page.locator('.earlier').evaluate((element) => {
    element.parentElement?.scrollIntoView({ block: 'center' });
  });
  assert.equal(await page.evaluate(() => document.getAnimations().length), 0);
  assert.equal(
    await page.evaluate(() => getComputedStyle(document.documentElement).scrollBehavior),
    'auto',
  );
  await page.close();
});

void test('the page is complete without scripts', async () => {
  const page = await open(1440, 900, { javaScriptEnabled: false });
  assert.equal(await page.locator('.pair').count(), 6);
  assert.equal(await page.locator('.earlier').evaluate((e) => getComputedStyle(e).opacity), '0');
  await page.close();
});

void test('a heading has the name of its whole pair', async () => {
  const page = await open(1440);
  await page
    .getByRole('heading', { level: 1, name: 'Your agent is “done.” Catch what it got wrong.' })
    .waitFor();
  assert.equal(await page.getByRole('heading').count(), 6);
  await page.close();
});

void test('text has enough contrast on its half', async () => {
  for (const width of [390, 1440]) {
    const page = await open(width);
    const problems = await page.evaluate(() => {
      const parse = (color: string): number[] => (color.match(/[\d.]+/g) ?? []).map(Number);
      const luminance = (color: string): number => {
        const [red = 0, green = 0, blue = 0] = parse(color).map((part) => {
          const value = part / 255;
          return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
      };
      const contrast = (one: string, two: string): number => {
        const [high = 0, low = 0] = [luminance(one), luminance(two)].sort((a, b) => b - a);
        return (high + 0.05) / (low + 0.05);
      };
      const root = getComputedStyle(document.documentElement);
      const fills = { before: root.backgroundColor, after: '' };
      const probe = document.createElement('i');
      probe.style.color = root.getPropertyValue('--after');
      document.body.append(probe);
      fills.after = getComputedStyle(probe).color;
      const middle = document.documentElement.clientWidth / 2;
      const found: string[] = [];
      for (const element of document.querySelectorAll('h1, h2, .headline, p, li, a, pre')) {
        let fill = '';
        for (let at: Element | null = element; at !== null && fill === ''; at = at.parentElement) {
          const color = getComputedStyle(at).backgroundColor;
          if (at !== document.documentElement && parse(color)[3] !== 0) fill = color;
        }
        const right = element.getBoundingClientRect().left >= middle && innerWidth > 760;
        const ratio = contrast(
          getComputedStyle(element).color,
          fill === '' ? (right ? fills.after : fills.before) : fill,
        );
        if (ratio < 4.5) {
          found.push(`${element.textContent.trim().slice(0, 30)}: ${ratio.toFixed(2)}`);
        }
      }
      return found;
    });
    assert.deepEqual(problems, [], `at ${String(width)} px`);
    await page.close();
  }
});
