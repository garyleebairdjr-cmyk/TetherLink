import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { dialable } from './lib.js'

export const app = $state({
  status: { peer: null, via: null, routes: [], notifs: [], call: {} }, threads: [], current: null, view: 'chats', toast: '', settings: null, net: null,
  pairing: null, pairStep: null, code: null, ask: null, undo: null, bt: null, btState: null, btAddr: '', goto: null, now: Date.now(),
  calls: { recent: [], people: [], note: '', loaded: false, number: '', name: '', dialing: false },
})

let sayTimer
/** A short message; `undo` adds an Undo button for a few seconds. */
export function say(t, undo = null, label = 'Undo') { app.toast = t; app.undo = undo; app.undoLabel = label; clearTimeout(sayTimer); sayTimer = setTimeout(() => { app.toast = ''; app.undo = null }, undo ? 9000 : 6000) }
export function undoNow() { const u = app.undo; app.toast = ''; app.undo = null; u?.() }
const HERE = 'Deleted on this computer only. It is still on your phone.'
export async function deleteMessages(items) {
  if ((await call('delete_messages', { items, undo: false })) === undefined) return
  say(items.length === 1 ? 'Message deleted. ' + HERE.replace('It is', 'It is') : `${items.length} messages deleted. ` + HERE.replace('It is', 'They are'), () => call('delete_messages', { items, undo: true }))
}
export async function markRead(ids, read = true) {
  if ((await call('mark_read', { ids, read })) === undefined) return
  await loadThreads()
}
export async function deleteChats(ids) {
  const was = await call('delete_chats', { ids })
  if (was === undefined) return
  if (ids.includes(app.current?.id)) app.current = null
  say(ids.length === 1 ? 'Chat deleted. ' + HERE : `${ids.length} chats deleted. ` + HERE.replace('It is', 'They are'), () => call('undelete_chats', { was }))
}
/** Undefined means it failed and the user was told. */
export const call = (c, a) => invoke(c, a).catch((e) => { say(String(e)); return undefined })
export const refresh = async () => {
  app.status = (await call('status')) ?? app.status
  // The phone can connect by itself while the guide is open.
  if (app.status.via && ['btcode', 'wifi'].includes(app.pairStep)) { app.pairing = null; app.pairStep = 'done' }
}
export async function loadThreads() {
  app.threads = (await call('threads')) ?? app.threads
  if (app.current) app.current = app.threads.find((t) => t.id === app.current.id) ?? null
}
export async function loadSettings() { app.settings = (await call('settings_get')) ?? app.settings; theme() }
export async function loadNet() { app.net = (await call('net_info')) ?? app.net }
export function theme() { document.documentElement.dataset.theme = app.settings?.config.theme ?? 'system' }
export async function saveConfig(change) {
  const config = { ...app.settings.config, ...change }
  const ok = (await call('settings_set', { config })) !== undefined
  await loadSettings()
  return ok
}
/** Steps: choose, btready (checks), bt (pick a phone), btcode or wifi (scan), done (verify). */
export async function pair(step = 'choose') {
  app.code = null; app.pairing = null; app.pairStep = step
  loadNet()
  if (step === 'wifi' || step === 'btcode') { app.pairing = (await call('pair_open', { via: step === 'wifi' ? 'wifi' : 'bluetooth' })) ?? null; if (!app.pairing) app.pairStep = 'choose' }
  if (step === 'bt') btStart()
  if (step === 'btready') btCheck()
}
/** Bluetooth is off until the user chooses it here. */
export async function btEnable() {
  if (!app.settings?.config.bluetooth) { if (!(await saveConfig({ bluetooth: true }))) return; await new Promise((r) => setTimeout(r, 1200)) }
  pair('bt')
}
export async function btCheck() { app.btState = (await call('bt_state')) ?? null; app.btAddr = app.btState?.addr ?? '' }
export function pairEnd() { app.pairing = null; app.pairStep = null; app.code = null; app.bt = null; call('pair_close') }
export const fetchCalls = (contacts) => app.status.via && call('calls_get', { contacts })
export function openCalls(number = '', name = '') {
  app.view = 'calls'
  if (number) { app.calls.number = number; app.calls.name = name }
  fetchCalls(false)
}
/** Opens the chat with a number, or a new text to it. */
export function openChat(number) { app.goto = number; app.view = 'chats' }
export const idle = () => (app.status.call?.state ?? 'idle') === 'idle'
let dialTimer
export async function dial() {
  const number = dialable(app.calls.number)
  if (!number || !app.status.via || app.calls.dialing || !idle()) return
  app.calls.dialing = true
  clearTimeout(dialTimer); dialTimer = setTimeout(() => (app.calls.dialing = false), 8000)
  if ((await call('dial', { number })) === undefined) app.calls.dialing = false
}
export const act = (action) => call('call_action', { action })
export async function btStart() {
  app.bt = { devices: [], code: null, name: '', connecting: '', error: '', on: true, asked: false }
  const asked = await call('bt_start')
  app.bt = { ...app.bt, on: asked !== undefined && app.bt.on, asked: !!asked }
}
export function btAnswer(yes) { call('bt_answer', { yes }); app.bt = { ...app.bt, code: null } }
/** An in-app yes/no question. */
export const confirm = (text, yes) => new Promise((done) => (app.ask = { text, yes, done: (v) => { app.ask = null; done(v) } }))

export async function copy(text) {
  try { await navigator.clipboard.writeText(text) } catch {
    const t = document.createElement('textarea'); t.value = text; document.body.append(t); t.select(); document.execCommand('copy'); t.remove()
  }
  say('Copied')
}

export function start(extra) {
  btCheck(); loadSettings(); refresh().then(() => extra({ t: 'status' })); loadThreads()
  const tick = setInterval(() => (app.now = Date.now()), 1000)
  const off = listen('hub', ({ payload: e }) => {
    if (['status', 'routes', 'notif.posted', 'notif.removed', 'call'].includes(e.t)) refresh()
    if (e.t === 'threads' || e.t === 'status') loadThreads()
    if (e.t === 'send.result' && e.state === 'failed') say('Not sent: ' + e.error)
    if (e.t === 'call.result') {
      if (e.action === 'dial') app.calls.dialing = false
      if (!e.ok) say(e.error)
    }
    if (e.t === 'calls') {
      app.calls.recent = e.calls; app.calls.note = e.error; app.calls.loaded = true
      if (e.contacts) app.calls.people = e.contacts
    }
    // The call log is written shortly after a call ends.
    if (e.t === 'call' && e.state === 'idle' && app.view === 'calls') setTimeout(() => fetchCalls(false), 2000)
    if (e.t === 'status' && app.view === 'calls') refresh().then(() => fetchCalls(false))
    if (e.t === 'net') loadNet()
    if (e.t === 'pair.code') app.code = e
    const bt = (v) => (app.bt = { devices: [], code: null, name: '', connecting: '', error: '', ...(app.bt ?? {}), ...v })
    if (e.t === 'bt.waiting') bt({ on: true })
    if (e.t === 'bt.devices') bt({ devices: e.devices })
    if (e.t === 'bt.connecting') bt({ connecting: e.name, error: '' })
    if (e.t === 'bt.code') bt({ code: e.code, name: e.name })
    if (e.t === 'bt.failed') bt({ connecting: '', code: null, error: e.error })
    if (e.t === 'bt.paired' && app.pairStep === 'bt') {
      // Bluetooth is only the path; the phone still has to prove itself to Tether Link.
      if (app.status.peer && app.status.via) { app.pairStep = 'done' } else pair('btcode')
    }
    if (e.t === 'bt.result' && !e.ok) bt({ error: e.error })
    if (e.t === 'bt.ended') bt({ on: false, code: null, connecting: '', error: e.error || app.bt?.error || '' })
    if (e.t === 'pair.ended') { app.code = null; app.pairing = null; app.pairStep = null; say('Pairing was cancelled') }
    if (e.t === 'paired') { app.code = null; app.pairing = null; app.pairStep = 'done'; refresh() }
    extra(e)
  })
  return () => { clearInterval(tick); off.then((f) => f()) }
}
