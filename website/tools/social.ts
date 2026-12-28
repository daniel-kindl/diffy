// Makes public/social.png, the picture of a shared link, from the first screen of the built
// page. Run `npm run build` first, then `node tools/social.ts`.
import { chromium } from 'playwright';
import { serve } from '../test/site.ts';

const { server, url } = await serve();
const browser = await chromium.launch();
const page = await browser.newPage({
  viewport: { width: 1200, height: 630 },
  reducedMotion: 'reduce',
});
await page.goto(url);
await page.evaluate(() => document.fonts.ready);
await page.addStyleTag({ content: 'header nav, .downloads { display: none }' });
await page.screenshot({ path: 'public/social.png' });
await browser.close();
server.close();
