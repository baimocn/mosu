// Run against the local Vite dev server with a Playwright installation.
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');
const output = process.argv[2];
if (output) await mkdir(output, { recursive: true });
import assert from 'node:assert/strict';
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_BIN });
try {
  const page = await browser.newPage({
    timezoneId: 'Asia/Shanghai',
    viewport: { width: 1440, height: 900 },
  });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on('pageerror', (e) => {
    errors.push(String(e));
    console.log(e.message.slice(0, 200));
  });
  page.on('console', (m) => {
    if (m.type() === 'error') errors.push(m.text().slice(0, 150));
  });
  await page.route('**/src/main.tsx*', async (route) => {
    const response = await route.fetch();
    const body =
      (await response.text()).split('ReactDOM.createRoot')[0] +
      `
import '/tests/browser/diary-fixture.js';`;
    await route.fulfill({ response, body });
  });
  await page.goto('http://127.0.0.1:15431/');
  const click = async (name) => page.getByText(name, { exact: true }).first().click();
  const editor = page.getByLabel('日记正文');
  await editor.fill('手写内容');
  await page.locator('input[type=date]').fill('2024-01-01');
  assert.equal(await editor.inputValue(), '');
  await click('今天');
  assert.equal(await editor.inputValue(), '手写内容');
  await page.locator('.diary-studio summary').first().click();
  await click('发送素材并生成');
  assert.equal(await page.locator('.diary-studio').count(), 1);
  await click('查看依据 · 1');
  await click('微信原文');
  assert.deepEqual(await page.evaluate(() => window.jumped), ['wechat', 'g', 'm1']);
  await click('返回日记');
  assert.equal(await editor.inputValue(), '手写内容');
  await click('追加到编辑区');
  await click('保存日记');
  assert.equal(await page.evaluate(() => window.saved), '手写内容\n\n同学提醒我明天交材料。');
  await page
    .getByText(/^管家记忆 · 已确认/)
    .first()
    .click();
  await page.getByLabel('选择当天线索').selectOption('0');
  await click('确认让管家记住');
  await click('更正');
  await page.getByLabel('记忆内容').fill('周末提交');
  await click('确认让管家记住');
  await page.getByText('周末提交', { exact: true }).waitFor();
  await click('忘记');
  await page.getByText('周末提交', { exact: true }).waitFor({ state: 'hidden' });
  await page
    .getByText(/^管家记忆 · 已确认/)
    .first()
    .click();
  await click('周记与月度回顾');
  await click('发送日记并生成回顾');
  await page.getByText('周记正文', { exact: true }).waitFor();
  await click('周记与月度回顾');
  await click('阅读');
  await click('查看依据 · 1');
  for (const [width, height, theme] of [
    [1440, 900, 'light'],
    [834, 1194, 'light'],
    [720, 520, 'light'],
    [390, 844, 'light'],
    [1440, 900, 'dark'],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate(
      (t) => document.documentElement.classList.toggle('dark', t === 'dark'),
      theme
    );
    await page.waitForTimeout(190);
    if (output) await page.screenshot({ path: join(output, 'diary-' + width + theme + '.png') });
    const result = await page.evaluate(() => ({
      x: document.documentElement.scrollWidth - innerWidth,
      broken: [...document.images].filter((i) => !i.naturalWidth).length,
      overflow: [...document.querySelectorAll('.diary-layout *')]
        .filter(
          (e) =>
            e.clientWidth > 0 &&
            e.scrollWidth > e.clientWidth + 1 &&
            !['SELECT', 'INPUT'].includes(e.tagName)
        )
        .map((e) => e.className)
        .slice(0, 4),
    }));
    console.log(width, theme, result);
    assert.equal(result.x, 0);
    assert.equal(result.broken, 0);
    assert.deepEqual(result.overflow, []);
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
