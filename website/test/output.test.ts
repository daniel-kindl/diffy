import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { BASE, DIST, ORIGIN, distFile } from './site.ts';

const html = (): string => readFileSync(join(DIST, 'index.html'), 'utf8');

function attributes(text: string, name: string): string[] {
  return [...text.matchAll(new RegExp(`\\s${name}="([^"]*)"`, 'g'))].map((match) => match[1] ?? '');
}

function meta(name: string): string | undefined {
  return new RegExp(`<meta (?:name|property)="${name}" content="([^"]*)"`).exec(html())?.[1];
}

void test('each file and anchor that the page names exists', () => {
  const page = html();
  const styles = readdirSync(DIST, { recursive: true, encoding: 'utf8' })
    .filter((file) => file.endsWith('.css'))
    .map((file) => readFileSync(join(DIST, file), 'utf8'));
  const names = [
    ...attributes(page, 'href'),
    ...attributes(page, 'src'),
    ...attributes(page, 'srcset').flatMap((set) =>
      set.split(',').map((entry) => entry.trim().split(' ')[0] ?? ''),
    ),
    ...[page, ...styles].flatMap((text) =>
      [...text.matchAll(/url\(["']?([^"')]+)["']?\)/g)].map((match) => match[1] ?? ''),
    ),
  ];
  assert.ok(names.length > 10);
  for (const name of names) {
    if (name.startsWith('data:')) continue;
    const url = new URL(name, `${ORIGIN}${BASE}`);
    if (url.origin !== ORIGIN) continue;
    const file = distFile(url.pathname);
    assert.ok(file !== undefined && existsSync(file), `missing: ${name}`);
    if (url.hash !== '') assert.ok(page.includes(` id="${url.hash.slice(1)}"`), `missing: ${name}`);
  }
});

void test('a shared link has a title, a text and an image', () => {
  const canonical = /<link rel="canonical" href="([^"]*)"/.exec(html())?.[1];
  assert.equal(canonical, `${ORIGIN}${BASE}`);
  assert.match(html(), /<title>Diffy[^<]+<\/title>/);
  assert.ok((meta('description') ?? '').length > 50);
  assert.equal(meta('twitter:card'), 'summary_large_image');

  const image = new URL(meta('og:image') ?? '');
  assert.equal(image.origin, ORIGIN);
  const png = readFileSync(distFile(image.pathname) ?? '');
  assert.equal(png.toString('latin1', 1, 4), 'PNG');
  assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [1200, 630]);
});

void test('each download goes to the latest release, never to one version', () => {
  const buttons = html().match(/<a\b[^>]*\bdata-download\b[^>]*>/g) ?? [];
  assert.equal(buttons.length, 4);
  for (const button of buttons) {
    assert.deepEqual(attributes(button, 'href'), [
      'https://github.com/daniel-kindl/diffy/releases/latest',
    ]);
  }
});
