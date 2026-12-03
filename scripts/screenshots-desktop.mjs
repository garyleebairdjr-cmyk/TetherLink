// Desktop screenshots from demo mode. Run by scripts/screenshots.sh, which starts the demo server.
// node scripts/screenshots-desktop.mjs <base url> <out dir>
import { createRequire } from 'node:module'
import { mkdirSync, writeFileSync } from 'node:fs'
const require = createRequire(new URL('../desktop/package.json', import.meta.url))
const { chromium } = require('playwright')

const [base = 'http://localhost:5190', out = 'docs/screenshots/desktop'] = process.argv.slice(2)
mkdirSync(out, { recursive: true })
const shots = [], failed = []
let n = 0

const browser = await chromium.launch()
async function session({ width = 1440, height = 900, scale = 2, dark = false } = {}) {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale, colorScheme: dark ? 'dark' : 'light' })
  page.on('pageerror', (e) => failed.push(`page error: ${e.message}`))
  await page.goto(`${base}/?demo&shots`)
  await page.waitForFunction(() => window.__app && window.__demo && window.__app.app.settings)
  await page.waitForTimeout(800)
  return page
}
const app = (page, f, arg) => page.evaluate(f, arg)
const scene = (page, s) => page.evaluate((x) => window.__demo.scene(x), s)
const view = (page, v) => app(page, (x) => { if (x === 'calls') window.__app.openCalls(); else window.__app.app.view = x }, v)
const thread = (page, id) => app(page, (x) => { window.__app.app.gotoThread = x; window.__app.app.view = 'chats' }, id)
const wait = (page, ms = 500) => page.waitForTimeout(ms)
const click = async (page, name, opts = {}) => { await page.getByRole('button', { name, ...opts }).first().click(); await wait(page) }

/** One numbered screenshot. `set` arranges the screen; a failure is recorded and the run goes on. */
async function shot(page, name, caption, group, set, { full = false } = {}) {
  const file = `desktop-${String(++n).padStart(2, '0')}-${name}.png`
  try {
    if (set) await set(page)
    await wait(page, 600)
    // A tall page is cut just below its content, so long settings tabs show whole without empty space.
    const clip = full ? await page.evaluate(() => {
      const leaves = [...document.querySelectorAll('main *')].filter((e) => !e.closest('nav') && e.children.length === 0 && e.getBoundingClientRect().height > 0)
      const bottom = Math.max(...leaves.map((e) => e.getBoundingClientRect().bottom)) + 16
      return { x: 0, y: 0, width: innerWidth, height: Math.min(innerHeight, Math.max(900, Math.ceil(bottom) + 24)) }
    }) : undefined
    await page.screenshot({ path: `${out}/${file}`, clip })
    // The exact text on screen, typed fields included, for the scrub check.
    const text = await page.evaluate(() => [document.body.innerText, ...[...document.querySelectorAll('input, textarea, select')].map((e) => e.value), ...[...document.querySelectorAll('[title], img[alt]')].map((e) => e.title || e.alt)].join('\n'))
    shots.push({ file, caption, group, text })
  } catch (e) {
    failed.push(`${file}: ${String(e.message ?? e).split('\n')[0]}`)
  }
}

// ---- 1440x900 at 2x, light ----
let p = await session()
// First run and connecting.
await shot(p, 'first-run', 'First run, before a phone is paired', 'First run and connecting', async (p) => { await scene(p, 'unpaired'); await wait(p, 800) })
await shot(p, 'connect-choose', 'Choose how to connect: Wi-Fi or Bluetooth', 'First run and connecting', (p) => app(p, () => window.__app.pair('choose')))
await shot(p, 'connect-wifi-qr', 'Wi-Fi pairing: QR code, address, port and firewall check', 'First run and connecting', async (p) => { await app(p, () => window.__app.pair('wifi')); await wait(p, 800) })
await shot(p, 'connect-code-compare', 'Compare the short code shown on both devices', 'First run and connecting', (p) => scene(p, 'pair-code'))
await shot(p, 'connect-bt-ready', 'Bluetooth: get both devices ready', 'First run and connecting', async (p) => { await app(p, () => window.__app.pair('btready')); await wait(p, 600) })
await shot(p, 'connect-bt-pick', 'Bluetooth: choose the phone', 'First run and connecting', async (p) => { await app(p, () => window.__app.pair('bt')); await wait(p, 1400) })
await shot(p, 'connect-bt-code', 'Bluetooth: confirm the pairing code', 'First run and connecting', async (p) => { await p.getByText('Demo Phone').first().click(); await wait(p, 1400) })
await shot(p, 'connect-bt-qr', 'Bluetooth: scan the code with Tether Link on the phone', 'First run and connecting', async (p) => {
  await app(p, () => { window.__app.app.bt = null }); await app(p, () => window.__app.pair('btcode')); await wait(p, 800) })
await shot(p, 'connect-done', 'Connected', 'First run and connecting', async (p) => { await scene(p, 'connected'); await app(p, () => { window.__app.app.pairing = null; window.__app.app.code = null; window.__app.app.pairStep = 'done' }) })
await app(p, () => { window.__app.app.pairStep = null })
await p.close()

p = await session()
// Messages.
await shot(p, 'chats-list', 'Chat list with unread chats', 'Messages', (p) => view(p, 'chats'))
await shot(p, 'chat-open', 'An SMS chat with a link', 'Messages', (p) => thread(p, 101))
await shot(p, 'chat-reply', 'Writing a reply', 'Messages', async (p) => { await thread(p, 101); await wait(p); await p.locator('textarea').first().fill('Sure, I will bring it. See you at 12:30!') })
await shot(p, 'chat-mms-picture', 'MMS picture shown in the chat, with Save, and a message handed to the phone', 'Messages', (p) => thread(p, 102))
await shot(p, 'chat-group', 'Group chat', 'Messages', (p) => thread(p, 103))
await shot(p, 'chat-rcs-reply-by-notification', 'RCS chat answered through the phone notification', 'Messages', (p) => thread(p, 104))
await shot(p, 'chat-rcs-limited', 'RCS chat that can only be answered on the phone', 'Messages', (p) => thread(p, 105))
await shot(p, 'chat-code', 'Text with a one-time code (fake: 000000)', 'Messages', (p) => thread(p, 106))
await shot(p, 'chat-delete-confirm', 'Deleting a chat from this computer only, after asking', 'Messages', async (p) => {
  await thread(p, 107); await wait(p); await click(p, 'Delete chat') })
await p.close()

p = await session()
// Notifications.
await shot(p, 'notifications', 'Phone notifications, sorted by kind', 'Notifications', (p) => view(p, 'notifs'))
await shot(p, 'notification-reply', 'Replying to a notification', 'Notifications', async (p) => { await view(p, 'notifs'); await p.getByPlaceholder('Reply').first().fill('Count me in!') })
await shot(p, 'notification-auto-dismiss', 'Setting an auto-dismiss rule from a notification', 'Notifications', async (p) => { await view(p, 'notifs'); await p.getByText('Auto-dismiss like this').nth(1).click(); await wait(p) })
await p.close()

p = await session()
// Calls.
await shot(p, 'calls-history', 'Call history', 'Calls', async (p) => { await view(p, 'calls'); await wait(p, 600) })
await shot(p, 'calls-dial', 'Placing a call from the keypad', 'Calls', async (p) => { await view(p, 'calls'); await p.getByLabel('Number to call').fill('(801) 555-0142') })
await shot(p, 'call-incoming', 'Incoming call: Decline, Answer on computer, on phone, or on phone speaker', 'Calls', async (p) => { await view(p, 'calls'); await scene(p, 'ringing') })
await shot(p, 'call-incoming-bar', 'Incoming call bar while reading chats', 'Calls', async (p) => { await view(p, 'chats'); await scene(p, 'ringing') })
await shot(p, 'call-on-computer', 'In a call on this computer, with the audio switch and live meter', 'Calls', async (p) => { await view(p, 'calls'); await scene(p, 'active-computer'); await wait(p, 800) })
await shot(p, 'call-on-phone', 'In a call on the phone earpiece', 'Calls', async (p) => { await view(p, 'calls'); await scene(p, 'active-phone') })
await shot(p, 'call-on-speaker', 'In a call on the phone speaker', 'Calls', async (p) => { await view(p, 'calls'); await scene(p, 'active-speaker') })
await scene(p, 'idle')
await p.close()

p = await session()
// Contacts.
await shot(p, 'contacts', 'Contacts', 'Contacts', async (p) => { await view(p, 'contacts'); await wait(p, 600) })
await shot(p, 'contact-picture', 'A contact with a picture kept only on this computer', 'Contacts', async (p) => { await view(p, 'contacts'); await wait(p, 400); await p.getByText('Taylor Brooks').first().click() })
await shot(p, 'contact-edit', 'Editing a contact', 'Contacts', async (p) => { await p.getByRole('button', { name: /^Edit/ }).first().click() })
await p.close()

// Video calls: fictional contacts, drawn test pictures (demo/video-demo.js), nothing real captured.
p = await session()
const vscene = async (p, s) => { await scene(p, s); await wait(p, 900) }
await shot(p, 'video-contacts', 'Video calls: contacts, recent calls and a safety number', 'Video calls', async (p) => { await view(p, 'video'); await wait(p, 500); await p.getByRole('button', { name: 'Jordan Lee, details' }).click() })
await shot(p, 'video-incoming', 'Video calls: an incoming video call', 'Video calls', (p) => vscene(p, 'video-incoming'))
await shot(p, 'video-call', 'Video calls: a two-person call (test pattern)', 'Video calls', (p) => vscene(p, 'video-call'))
await shot(p, 'video-call-details', 'Video calls: Call details, through a relay whose address is shown only in part', 'Video calls', async (p) => {
  await vscene(p, 'video-call-relay'); await click(p, 'Devices'); await click(p, 'Call details…'); await wait(p, 1200) })
await click(p, 'Close call details')
await shot(p, 'video-their-share', 'Video calls: the other person shares their phone screen (fictional)', 'Video calls', (p) => vscene(p, 'video-their-share'))
await shot(p, 'video-sharing', 'Video calls: you are sharing your screen', 'Video calls', (p) => vscene(p, 'video-sharing'))
await shot(p, 'video-group', 'Group call of four (test patterns)', 'Video calls', (p) => vscene(p, 'video-group'))
await shot(p, 'video-group-share', 'Group call: someone shares a computer screen (fictional)', 'Video calls', (p) => vscene(p, 'video-group-share'))
await shot(p, 'video-waiting', 'Group call: someone in the waiting room', 'Video calls', async (p) => { await vscene(p, 'video-waiting'); await click(p, '1 waiting to join') })
await shot(p, 'video-invite', 'Group call: an invite link and its QR code (fictional link)', 'Video calls', async (p) => { await click(p, 'New invite link'); await wait(p, 600) })
await scene(p, 'video-idle')
await p.close()
// The small "You are sharing" window that stays above other windows.
p = await browser.newPage({ viewport: { width: 420, height: 44 }, deviceScaleFactor: 2 })
await p.addInitScript(() => { window.__TETHERLINK_BAR__ = 'share' })
await p.goto(`${base}/?demo&shots`)
await wait(p, 800)
await shot(p, 'video-share-bar', 'The "You are sharing" window, above all other windows while you share', 'Video calls')
await p.close()

// Settings: every tab in full. A tall window shows each tab without scrolling.
p = await session({ height: 2800 })
for (const [tab, label] of [['Connection', 'connection'], ['Calls', 'calls'], ['Notifications', 'notifications'], ['General', 'general'], ['Backup', 'backup'], ['Keyboard', 'keyboard'], ['About', 'about']]) {
  await shot(p, `settings-${label}`, `Settings: ${tab}`, 'Settings', async (p) => { await view(p, 'settings'); await wait(p, 300); await p.locator('.seg').first().getByRole('button', { name: tab, exact: true }).click(); await wait(p, 800) }, { full: true })
}
await shot(p, 'settings-mic-test', 'Settings: Calls, microphone test results', 'Settings', async (p) => {
  await p.locator('.seg').first().getByRole('button', { name: 'Calls', exact: true }).click(); await click(p, 'Test microphones'); await wait(p, 6800) }, { full: true })
await shot(p, 'settings-find-delay', 'Settings: Calls, Find best delay result', 'Settings', async (p) => { await click(p, 'Find best delay'); await wait(p, 2000) }, { full: true })
await p.close()

// ---- dark theme ----
p = await session({ dark: true })
await shot(p, 'dark-chat', 'Dark theme: chat', 'Dark theme', (p) => thread(p, 103))
await shot(p, 'dark-notifications', 'Dark theme: notifications', 'Dark theme', (p) => view(p, 'notifs'))
await shot(p, 'dark-call', 'Dark theme: call on this computer', 'Dark theme', async (p) => { await view(p, 'calls'); await scene(p, 'active-computer'); await wait(p, 800) })
await scene(p, 'idle')
await p.close()
p = await session({ dark: true, height: 2800 })
await shot(p, 'dark-settings-calls', 'Dark theme: Settings, Calls', 'Dark theme', async (p) => { await view(p, 'settings'); await wait(p, 300); await p.locator('.seg').first().getByRole('button', { name: 'Calls', exact: true }).click() }, { full: true })
await p.close()

// ---- 1280x800 at 1x ----
p = await session({ width: 1280, height: 800, scale: 1 })
await shot(p, '1280-chat', '1280x800: chat', '1280x800', (p) => thread(p, 101))
await shot(p, '1280-calls', '1280x800: incoming call', '1280x800', async (p) => { await view(p, 'calls'); await scene(p, 'ringing') })
await shot(p, '1280-notifications', '1280x800: notifications', '1280x800', async (p) => { await scene(p, 'idle'); await view(p, 'notifs') })
await shot(p, '1280-settings', '1280x800: settings', '1280x800', async (p) => { await view(p, 'settings') })
await p.close()

await browser.close()
writeFileSync(`${out}/shots.json`, JSON.stringify({ shots, failed }, null, 2))
console.log(`${shots.length} desktop screenshots, ${failed.length} problems`)
for (const f of failed) console.log('  ' + f)
