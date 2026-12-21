import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash, randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { chromium } from 'playwright'

assert(process.argv[2], 'Usage: node frontend/tests/release.mjs <rustyfile binary>')
const binary = resolve(process.argv[2])
console.log('Testing', binary, 'sha256', createHash('sha256').update(readFileSync(binary)).digest('hex'))
const host = '127.0.0.1'
const listener = createServer().listen(0, host)
await once(listener, 'listening')
const { port } = listener.address()
await new Promise(done => listener.close(done))
const baseURL = `http://${host}:${port}`
const temp = mkdtempSync(join(tmpdir(), 'rustyfile-release-'))
const root = join(temp, 'files')
const read = path => readFileSync(join(root, path), 'utf8')
const write = (path, data) => writeFileSync(join(root, path), data)
const password = randomUUID()
const large = Buffer.alloc(5 * 1024 * 1024 + 1, 97)
const button = (parent, name) => parent.getByRole('button', { name, exact: true })
const link = (page, name) => page.locator('main').getByRole('link', { name, exact: true })
const checkbox = (page, name) => page.getByRole('checkbox', { name: `Select ${name}`, exact: true })
const errors = []

function seed() {
  for (const dir of ['Notes', 'Inbox', 'Scope', 'Many']) mkdirSync(join(root, dir), { recursive: true })
  write('Notes/notes.txt', 'day one')
  symlinkSync('Notes', join(root, 'Shortcut'))
  write('.rustyfile_tmp_notes.txt', 'keep this')
  write('Scope/hidden.txt', 'preserve')
  write('Scope/visible.txt', 'delete')
  write('slow.txt', 'old')
  write('large.txt', large)
  mkdirSync(join(root, 'Reports'))
  for (let n = 0; n < 2100; n++) {
    write(`Reports/report-${n}.txt`, `invoice record ${n} for contract number ${n + 2114}.\n`.repeat(20))
  }
  for (let n = 0; n < 101; n++) write(`Many/item-${String(n).padStart(3, '0')}.txt`, 'data')
}

async function login(page, setup) {
  page.setDefaultTimeout(10_000)
  page.on('pageerror', error => errors.push(error.message))
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.fill('#username', 'reviewer')
  await page.fill('#password', password)
  await button(page, setup ? 'CREATE ACCOUNT' : 'SIGN IN').click()
  await page.locator('main').getByText('Notes', { exact: true }).filter({ visible: true }).waitFor()
}

async function checkTabs(page) {
  const tabs = []
  try {
    for (let i = 0; i < 2; i++) {
      const tab = await page.context().newPage()
      tabs.push(tab)
      tab.setDefaultTimeout(6000)
      await tab.goto('/browse', { waitUntil: 'domcontentloaded' })
      await link(tab, 'Notes').waitFor()
    }
    const status = await page.evaluate(async () =>
      (await fetch('/api/health', { signal: AbortSignal.timeout(3000) })).status)
    assert.equal(status, 200)
    console.log('PASS three open file browsers still allow requests')
  } finally {
    await Promise.all(tabs.map(tab => tab.close()))
  }
}

async function checkZip(page) {
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    link(page, 'Download Notes as ZIP').click(),
  ])
  assert.equal(await download.failure(), null, 'folder ZIP was canceled')
  assert.equal(download.suggestedFilename(), 'Notes.zip')
  const path = await download.path()
  const unzip = (...args) => execFileSync('unzip', args, { encoding: 'utf8', timeout: 5000 })
  unzip('-t', path)
  assert.deepEqual(unzip('-Z1', path).trim().split('\n'), ['Notes/', 'Notes/notes.txt'])
  assert.equal(unzip('-p', path, 'Notes/notes.txt'), 'day one')
  assert.equal((await page.request.get('/api/health')).status(), 200)
  assert.equal(read('.rustyfile_tmp_notes.txt'), 'keep this')
  console.log('PASS setup, startup cleanup, browser ZIP contents and server health')
}

async function confirmDelete(page, path) {
  const dialog = page.getByRole('dialog')
  await dialog.getByText(`DELETE ${path}?`, { exact: true }).waitFor()
  const [res] = await Promise.all([
    page.waitForResponse(r => r.request().method() === 'DELETE'),
    button(dialog, 'YES').click(),
  ])
  assert.equal(new URL(res.url()).pathname, `/api/entries/${path}`)
  assert.equal(res.status(), 200)
}

async function checkDeletion(page) {
  await button(page, 'Delete Shortcut').click()
  await confirmDelete(page, 'Shortcut')
  assert(!readdirSync(root).includes('Shortcut'), 'shortcut entry still present')
  assert.equal(read('Notes/notes.txt'), 'day one')

  await link(page, 'Scope').click()
  await checkbox(page, 'hidden.txt').check()
  await page.keyboard.press('Control+f')
  await page.getByLabel('Search files', { exact: true }).fill('visible')
  await checkbox(page, 'Scope/visible.txt').check()
  await button(page, 'ALL').click()
  await button(page, 'DELETE').click()
  await confirmDelete(page, 'Scope/visible.txt')
  assert.deepEqual(readdirSync(join(root, 'Scope')), ['hidden.txt'])
  assert.equal(read('Scope/hidden.txt'), 'preserve')
  await page.keyboard.press('Escape')
  await button(page, '~').click()
  console.log('PASS link deletion and search-scoped bulk delete')
}

async function checkShare(page, browser) {
  const trigger = button(page, 'Share Notes')
  await trigger.press('Enter')
  const dialog = page.getByRole('dialog', { name: /share: notes/i })
  await dialog.waitFor()
  assert(await dialog.evaluate(el => el.matches(':modal') && el.contains(document.activeElement)))
  await button(dialog, 'CREATE LINK').press('Enter')
  const url = await dialog.getByLabel('Share URL').inputValue()
  for (let i = 0; i < 10; i++) {
    await page.keyboard.press('Tab')
    assert(await dialog.evaluate(el => el.contains(document.activeElement) || document.activeElement === document.body))
  }
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  assert(await trigger.evaluate(el => el === document.activeElement), 'focus did not return to Share')
  await button(page, 'Share slow.txt').press('Enter')
  await page.getByRole('dialog', { name: /share: slow\.txt/i }).waitFor()
  assert.equal(await page.getByLabel('Share URL').count(), 0, 'previous share URL survived')
  await page.keyboard.press('Escape')
  const recipient = await browser.newPage()
  recipient.setDefaultTimeout(10_000)
  await recipient.goto(url, { waitUntil: 'domcontentloaded' })
  await recipient.getByText('Notes', { exact: true }).waitFor()
  await recipient.getByText('FOLDER (ZIP)', { exact: true }).waitFor()
  await recipient.close()
  console.log('PASS modal focus, fresh link state and anonymous share identity')
}

async function checkPages(page) {
  await link(page, 'Many').press('Enter')
  const nav = page.getByRole('navigation', { name: 'Pagination' })
  await nav.getByText('1-100 OF 101 ITEMS').waitFor()
  await button(nav, 'NEXT').click()
  await link(page, 'item-100.txt').waitFor()
  await page.keyboard.press('Control+f')
  await page.getByLabel('Search files', { exact: true }).fill('item-')
  for (const range of ['1-50', '51-100']) {
    await nav.getByText(`${range} OF 101 RESULTS`).waitFor()
    await button(nav, 'NEXT').click()
  }
  await link(page, 'Many/item-100.txt').waitFor()
  await page.keyboard.press('Escape')
  await button(page, '~').click()
  console.log('PASS directory and search paging through the final result')
}

async function checkUpload(page) {
  await link(page, 'Inbox').click()
  const [picker] = await Promise.all([page.waitForEvent('filechooser'), button(page, 'UPLOAD').click()])
  await picker.setFiles(['sample.txt', 'empty.txt'].map((name, i) => ({
    name, mimeType: 'text/plain', buffer: Buffer.from(i ? '' : 'sample'),
  })))
  await page.getByText('[ UPLOADS 2/2 ]', { exact: true }).waitFor()
  await link(page, 'empty.txt').waitFor()
  assert.equal(read('Inbox/empty.txt'), '')
  assert.equal(read('Inbox/sample.txt'), 'sample')
  await button(page, '~').click()
  console.log('PASS nested uploads and zero-byte file')
}

async function checkEditor(page) {
  const puts = []
  page.on('request', request => {
    if (request.method() === 'PUT') puts.push(request.url())
  })
  await link(page, 'large.txt').click()
  await page.getByText(/5 MiB text editor limit/i).waitFor()
  await page.keyboard.press('Control+s')
  await button(page, 'CLOSE').click()
  assert(readFileSync(join(root, 'large.txt')).equals(large), 'oversize file changed')

  // Hold the real response until the shortcut has run while the editor is loading.
  const path = '/api/entries/slow.txt'
  const gate = Promise.withResolvers()
  await page.route(url => url.pathname === path && url.searchParams.has('content'), async route => {
    await gate.promise
    await route.continue()
  }, { times: 1 })
  await Promise.all([
    page.waitForRequest(r => new URL(r.url()).pathname === path),
    link(page, 'slow.txt').click(),
  ])
  await page.keyboard.press('Control+s')
  gate.resolve()
  const editor = page.locator('.cm-content')
  await editor.getByText('old').waitFor()
  assert.deepEqual(puts, [], 'save sent before a successful load')
  assert.equal(read('slow.txt'), 'old')
  const save = async text => {
    await editor.click()
    await page.keyboard.press('Control+a')
    await page.keyboard.type(text)
    await page.getByText('MODIFIED', { exact: true }).waitFor()
    const [res] = await Promise.all([
      page.waitForResponse(r => r.request().method() === 'PUT'),
      page.keyboard.press('Control+s'),
    ])
    assert(res.request().headers()['if-match'], 'unconditional save')
    return res.status()
  }
  assert.equal(await save('new'), 200)
  await page.getByText('MODIFIED', { exact: true }).waitFor({ state: 'hidden' })
  assert.equal(read('slow.txt'), 'new')
  write('slow.txt', 'external')
  assert.equal(await save('draft'), 412)
  await page.getByText(/file changed or was deleted/i).waitFor()
  assert.equal(read('slow.txt'), 'external')
  assert.equal(await editor.innerText(), 'draft')
  console.log('PASS early and oversize Ctrl+S, conditional save and stale draft')

  await page.context().clearCookies()
  assert.equal(await save('recover me'), 401)
  await page.fill('#username', 'reviewer')
  await page.fill('#password', password)
  await button(page, 'SIGN IN').click()
  await editor.getByText('recover me').waitFor()
  assert.equal(new URL(page.url()).pathname, '/edit/slow.txt')
  assert.equal(await save('still stale'), 412)
  assert.equal(read('slow.txt'), 'external')
  console.log('PASS same-account sign-in restores the draft and keeps the original revision')
}

async function checkMobile(browser) {
  const page = await browser.newPage({ baseURL, viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
  await login(page, false)
  assert.equal(await page.locator('nav:visible [aria-current=page]').count(), 1)
  await page.getByTitle('New folder').tap()
  await page.getByPlaceholder('folder-name').fill('Mobile')
  await page.getByTitle('Create', { exact: true }).tap()
  await checkbox(page, 'Mobile').tap()
  await button(page, 'NONE').tap()
  await button(page, 'Share Mobile').tap()
  await button(page, 'Close share dialog').tap()
  await button(page, 'Delete Mobile').tap()
  await confirmDelete(page, 'Mobile')
  await link(page, 'slow.txt').tap()
  await page.locator('.cm-content').getByText('external').waitFor()
  await page.getByRole('link', { name: 'EDITOR', exact: true }).tap()
  assert.equal(new URL(page.url()).pathname, '/edit/slow.txt')
  console.log('PASS mobile login, folder actions and active editor tab')
}

seed()
const server = spawn(binary, [
  '--root', root, '--data-dir', join(temp, 'state'), '--cache-dir', join(temp, 'cache'),
  '--host', host, '--port', String(port), '--secure-cookie', 'false',
], { cwd: temp, stdio: 'inherit' })
const stopped = once(server, 'exit')
let browser
try {
  const deadline = Date.now() + 15_000
  while (true) {
    assert(server.exitCode === null && server.signalCode === null, 'server exited during startup')
    const health = await fetch(`${baseURL}/api/health`, { signal: AbortSignal.timeout(1000) }).catch(() => null)
    if (health?.ok) break
    assert(Date.now() < deadline, 'server failed to become healthy')
    await delay(100)
  }
  browser = await chromium.launch({ executablePath: process.env.CHROME })
  const context = await browser.newContext({ baseURL })
  const page = await context.newPage()
  await login(page, true)
  await checkTabs(page)
  await checkZip(page)
  await checkDeletion(page)
  await checkShare(page, browser)
  await checkPages(page)
  const response = await page.request.get('/api/fs/search?scope=both&q=invoice', { timeout: 5000 })
  assert.equal(response.status(), 200)
  const { total, results } = await response.json()
  assert.equal(total, 2100)
  assert.equal(new Set(results.map(hit => hit.path)).size, 50)
  assert(results.every(hit => hit.path.startsWith('Reports/') && hit.snippet.includes('invoice')))
  console.log('PASS combined search returns snippets and counts all 2100 matches')
  await checkUpload(page)
  await checkEditor(page)
  await checkMobile(browser)
  assert.deepEqual(errors, [])
} finally {
  await browser?.close()
  server.kill('SIGTERM')
  const forceStop = setTimeout(() => server.kill('SIGKILL'), 5000)
  const [code, signal] = await stopped
  clearTimeout(forceStop)
  rmSync(temp, { recursive: true })
  if (code !== 0) console.error('Server exit', code, signal)
}
assert.equal(server.exitCode, 0, 'server failed to shut down cleanly')
console.log('PASS release smoke test')
