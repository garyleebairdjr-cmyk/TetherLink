// A fake phone and computer for demo mode and screenshots. Everything comes from demo/fixture.json,
// which is fictional; nothing here touches the network, Bluetooth, files or the real cache.
import fixture from '../../../demo/fixture.json'
import qrSvg from '../../../demo/pair-qr.svg?raw'
import landscapeSvg from '../../../demo/landscape.svg?raw'
import avatarSvg from '../../../demo/avatar.svg?raw'
import inviteQr from '../../../demo/invite-qr.svg?raw'
import { numberKey } from '../lib.js'
import tauriConf from '../../src-tauri/tauri.conf.json'

const svgUrl = (s) => 'data:image/svg+xml;base64,' + btoa(unescape(encodeURIComponent(s)))
const MIN = 60_000
const now = () => Date.now()
const ago = (m) => now() - m * MIN
const F = fixture
const PC = F.computer
const handlers = new Set()
const emit = (e) => setTimeout(() => handlers.forEach((h) => h({ payload: e })), 0)
const later = (ms, e) => setTimeout(() => emit(e), ms)

// ---- settings, as config.rs has them by default, plus a few rules ----
const KINDS = [['codes', 'Sign-in codes', 'One-time codes and verification texts.'], ['messages', 'Messages', 'Texts and chat apps. Replying through Google Messages may stop working once its notification is gone.'],
  ['calls', 'Calls and voicemail', 'Missed calls and voicemail.'], ['email', 'Email', ''], ['social', 'Social', 'Likes, follows, comments and posts.'],
  ['deliveries', 'Orders and deliveries', 'Shipping, delivery and ride updates.'], ['promotions', 'Offers and promotions', 'Sales, deals, coupons and suggestions.'],
  ['calendar', 'Calendar and reminders', 'Events, reminders and alarms.'], ['news', 'News', ''], ['media', 'Music and video', ''],
  ['system', 'Phone and system', 'Updates, battery, backups and other phone housekeeping.'], ['other', 'Everything else', '']]
let config = {
  port: PC.port, wifi: true, bluetooth: true, theme: 'system', notify_messages: true, notify_calls: true, notify_apps: true, mute_sounds: false,
  hide_content: false, close_to_tray: true, start_hidden: false, call_audio: 'computer', answer_with: 'ask', call_mic: '', call_speaker: '',
  noise_suppression: true, noise_level: 'low', mic_ducking: true, auto_gain: true, call_delay_ms: 40, call_mic_volume: 0, echo_reduce: 'normal',
  auto_dismiss: F.rules.map((r) => ({ ...r })), learn_patterns: true,
}

// ---- the phone ----
const e164 = (n) => '+1' + n.replace(/\D/g, '').slice(-10)
const contacts = F.contacts.map((c) => ({
  id: c.id, rev: 'r' + c.id, name: c.name, first: c.first, last: c.last, company: c.company, starred: c.starred, photo: false, editable: true, account: 'Phone',
  where: [{ label: 'Phone', type: 'local', name: '', writable: true }],
  phones: c.phones.map((p, i) => ({ value: p.value, type: p.type, label: '', ro: false, ids: [c.id * 10 + i] })),
  emails: c.emails.map((p, i) => ({ value: p.value, type: p.type, label: '', ro: false, ids: [c.id * 10 + 5 + i] })),
}))
let nextId = 5000
// The phone sends a group sender's contact name when it has one.
const nameFor = (n) => F.contacts.find((c) => c.phones.some((p) => numberKey(p.value) === numberKey(n)))?.name ?? n
const threads = F.threads.map((t) => ({
  id: t.id, title: t.title, addresses: t.addresses, group: t.group, sms: t.sms, unread: t.unread, members: t.members ?? [], route: !!t.route,
  messages: t.messages.map((m, i) => ({
    kind: m.image || t.group ? 'mms' : t.rcs ? 'mms' : 'sms', id: t.id * 100 + i, thread: t.id, date: ago(m.ago), out: m.out,
    sender: m.out ? '' : nameFor(m.sender ?? t.addresses[0]), body: m.body, rcs: !!m.rcs, read: true, status: m.out ? '' : '',
    parts: m.image ? [{ id: t.id * 100 + i, mime: 'image/png', name: 'trail-view.png' }] : [],
  })),
  problems: t.problem ? [{ cid: 'demo-' + t.id, text: t.problem.text, state: t.problem.state, error: t.problem.error, at: ago(t.problem.ago) }] : [],
}))
// Unread: the newest messages from others.
for (const t of threads) { let n = t.unread; for (const m of [...t.messages].reverse()) { if (n > 0 && !m.out) { m.read = false; n-- } } }
let notifs = F.notifications.map((n) => ({ key: n.key, pkg: n.pkg, app: n.app, title: n.title, text: n.text, time: ago(n.ago), reply: n.reply, thread: n.thread ?? 0,
  category: n.category, channel: '', number: n.number ?? '', open: !!n.open, kind: n.kind }))
let peer = F.phone.name, via = 'wifi'
let callState = { state: 'idle' }
let mutedRing = false
const local = { [numberKey(F.localPicture)]: svgUrl(avatarSvg) }

const snippet = (t) => { const m = t.messages[t.messages.length - 1]; return m ? (m.out ? 'You: ' : '') + (m.body || 'Attachment') : '' }
const threadRow = (t) => ({ id: t.id, title: t.title, addresses: t.addresses, group: t.group, snippet: snippet(t), date: t.messages.at(-1)?.date ?? 0,
  unread: t.messages.filter((m) => !m.read && !m.out).length, sms: t.sms, ...(t.members.length ? { members: t.members } : {}) })
const status = () => ({ peer, via, routes: threads.filter((t) => t.route).map((t) => ({ thread: t.id, live: true })), notifs: via ? notifs : [], call: callState, updated: 0 })

// ---- calls ----
function ctl(route, extra = {}) {
  return { phase: 'active', since: now() - 3 * MIN - 25_000, muted: false, canHold: true, route, btAddr: route === 'bluetooth' ? PC.bt : '', ...extra }
}
function setCall(c) { callState = c; emit({ t: 'call', ...c }); emit({ t: 'audio' }) }
const who = () => F.incoming
function active(route, speaker = false) { setCall({ state: 'active', ...who(), speaker, ctl: ctl(route) }) }
export const scenes = {
  idle: () => setCall({ state: 'idle' }),
  ringing: () => { mutedRing = false; setCall({ state: 'ringing', ...who(), controls: true }) },
  'active-phone': () => active('earpiece'),
  'active-speaker': () => active('speaker', true),
  'active-computer': () => active('bluetooth'),
  dialing: () => setCall({ state: 'active', number: '+18015550142', name: 'Alex Rivera', speaker: false, ctl: ctl('bluetooth', { phase: 'dialing', since: 0 }) }),
  unpaired: () => { peer = null; via = null; emit({ t: 'status' }) },
  offline: () => { peer = F.phone.name; via = null; emit({ t: 'status' }) },
  connected: () => { peer = F.phone.name; via = 'wifi'; emit({ t: 'status' }) },
  'pair-code': () => emit({ t: 'pair.code', code: F.pairCode, name: F.phone.name }),
  'bt-code': () => emit({ t: 'bt.code', code: F.pairCode, name: F.phone.name }),
}

// ---- commands ----
const meter = () => {
  const s = now() / 1000
  const far = -26 + 8 * Math.sin(s * 2.1), near = -48 + 6 * Math.sin(s * 1.3)
  return { active: true, processing: true, farDb: Math.round(far), nearDb: Math.round(near), ducked: far > -26, echo: false, farMs: 58, nearMs: 24 }
}
const steps = [`${clock(ago(4))} phone ringing`, `${clock(ago(4))} answer sent, audio to computer`, `${clock(ago(4))} phone did answer`, `${clock(ago(4))} phone picked up`,
  `${clock(ago(4))} asking the phone to move the audio to computer`, `${clock(ago(4))} this computer's speaker and microphone are on the call`, `${clock(ago(1))} call ended`]
function clock(ms) { return new Date(ms).toTimeString().slice(0, 8) }

const C = {
  status,
  threads: () => threads.filter((t) => !t.deleted).map(threadRow).sort((a, b) => b.date - a.date),
  messages: ({ thread }) => { const t = threads.find((x) => x.id === thread); return { messages: t ? t.messages.filter((m) => !m.gone) : [], problems: t?.problems ?? [] } },
  older: () => {},
  send: ({ thread, addresses, text }) => {
    let t = threads.find((x) => x.id === thread)
    if (!t) { t = { id: ++nextId, title: addresses.join(', '), addresses, group: addresses.length > 1, sms: true, unread: 0, members: [], messages: [], problems: [] }; threads.push(t) }
    t.messages.push({ kind: 'sms', id: ++nextId, thread: t.id, date: now(), out: true, sender: '', body: text, rcs: false, read: true, status: '', parts: [] })
    later(300, { t: 'threads' }); return 'demo-' + nextId
  },
  dismiss: ({ cid }) => { threads.forEach((t) => (t.problems = t.problems.filter((p) => p.cid !== cid))) },
  mark_read: ({ ids, read }) => { threads.filter((t) => ids.includes(t.id)).forEach((t) => t.messages.forEach((m) => (m.read = read || m.out))) },
  delete_messages: ({ items, undo }) => { for (const [, id] of items) threads.forEach((t) => t.messages.forEach((m) => { if (m.id === id) m.gone = !undo })); later(100, { t: 'threads' }) },
  delete_chats: ({ ids }) => { const was = []; threads.forEach((t) => { if (ids.includes(t.id)) { t.deleted = true; was.push([t.id, null]) } }); later(100, { t: 'threads' }); return was },
  undelete_chats: ({ was }) => { threads.forEach((t) => { if (was.some((w) => w[0] === t.id)) t.deleted = false }); later(100, { t: 'threads' }) },
  open_on_phone: () => {}, bt_settings_on_phone: () => {},
  notif_reply: ({ key }) => { notifs = notifs.filter((n) => n.key !== key); later(100, { t: 'notif.removed', key }) },
  notif_dismiss: ({ key }) => { notifs = notifs.filter((n) => n.key !== key); later(100, { t: 'notif.removed', key }); return null },
  notif_dismiss_all: () => { notifs = []; later(100, { t: 'status' }) },
  notif_open: () => {}, notif_used: () => {},
  notif_patterns: () => ({ learning: config.learn_patterns, rows: F.patterns.map((p) => ({ ...p, kindLabel: KINDS.find((k) => k[0] === p.kind)?.[1] ?? 'Everything else', last: ago(30),
    rule: config.auto_dismiss.find((r) => r.pkg === p.pkg || (!r.pkg && r.kind === p.kind)) ?? null })) }),
  notif_patterns_clear: () => {},
  settings_get: () => ({ config: structuredClone(config), autostart: false, autostartSupported: true, version: tauriConf.version, os: 'linux', bluetoothSupported: true,
    kinds: KINDS.map(([key, label, note]) => ({ key, label, note })) }),
  settings_set: ({ config: c }) => { config = structuredClone(c); later(50, { t: 'net' }) },
  settings_export: ({ format }) => format === 'csv' ? 'kind,app,package,after\ncodes,,,15\n' : JSON.stringify({ app: 'Tether Link', config }, null, 2),
  save_export: ({ name }) => '/home/demo/Downloads/' + name,
  show_file: () => {},
  settings_import: () => ({ rules: config.auto_dismiss.length, rulesSkipped: 0, patterns: true, portKept: false, skipped: [] }),
  backups_list: () => [{ name: 'settings-before-import.json', at: ago(60 * 24 * 3) }, { name: 'settings-weekly.json', at: ago(60 * 24 * 10) }],
  backup_restore: () => ({ rules: config.auto_dismiss.length, rulesSkipped: 0, patterns: true, portKept: false, skipped: [] }),
  autostart_set: () => {},
  net_info: () => ({ listening: config.wifi, port: config.port, error: null, addrs: config.wifi ? [`${PC.ip}:${config.port}`] : [], wifiName: PC.wifi,
    firewall: config.wifi ? { product: 'ufw', state: 'open', can_fix: false, detail: `Port ${config.port} is open for Tether Link.`, admin: '' } : null }),
  firewall_fix: () => {}, restart: () => location.reload(),
  quit: async () => { if (window.__TAURI_INTERNALS__) (await import('@tauri-apps/api/core')).invoke('quit') },
  open_url: () => {},
  // Pairing.
  pair_open: ({ via: v }) => ({ qr: svgUrl(qrSvg), addrs: v === 'wifi' ? [`${PC.ip}:${config.port}`] : [], bluetooth: true }),
  pair_close: () => {}, pair_answer: ({ yes }) => { if (yes) { peer = F.phone.name; via = 'wifi'; later(400, { t: 'paired' }); later(500, { t: 'status' }) } },
  forget: () => { peer = null; via = null; later(100, { t: 'status' }) },
  bt_state: () => ({ adapter: true, on: true, name: PC.name, addr: PC.bt }),
  bt_start: () => { later(200, { t: 'bt.waiting' }); later(800, { t: 'bt.devices', devices: [{ name: F.phone.name, addr: F.phone.bt, paired: false }] }); return true },
  bt_stop: () => {}, bt_forget: () => {},
  bt_pick: () => { later(100, { t: 'bt.connecting', name: F.phone.name }); later(900, { t: 'bt.code', code: F.pairCode, name: F.phone.name }) },
  bt_answer: ({ yes }) => { if (yes) later(400, { t: 'bt.paired' }) },
  // Video calls are not part of the demo: the screen says so, and every command answers emptily.
  vc_info: () => ({ engine: 'none', short: F.video.short, addrs: [], pairing: false }),
  vc_contacts: () => F.video.contacts.map((c) => ({ fp: c.fp, name: c.name, short: c.short, safety: F.video.safety.replace(/ /g, ''), verified: c.verified, added: ago(c.addedAgo), linked: c.linked })),
  vc_calls: () => F.video.log.map((r) => ({ fp: r.fp, name: F.video.contacts.find((c) => c.fp === r.fp)?.name, start: ago(r.ago), end: ago(r.ago - r.mins), dir: r.dir, kind: r.kind, result: r.result })),
  vc_rename: () => {}, vc_verify: () => {}, vc_remove: () => {}, vc_pair_open: () => null, vc_pair_close: () => {}, vc_pair_answer: () => {},
  vc_pair_link: () => { throw new Error('Not in the demo') }, vc_pair_code: () => { throw new Error('Not in the demo') }, vc_nearby: () => [],
  vc_call: () => { throw new Error('Not in the demo') }, vc_accept: () => {}, vc_decline: () => {}, vc_hangup: () => {}, vc_sdp: () => {},
  vc_extra: () => {}, vc_media_up: () => {}, vc_mute: () => {}, vc_level: () => null, vc_frame: () => {}, vc_keyframe: () => {},
  vc_subscribe: () => {}, vc_sound_again: () => {}, vc_selftest_report: () => {},
  vc_share_asking: () => {}, vc_sharing: () => {}, vc_share_stop: () => {},
  // Group calls are not part of the demo either.
  vc_volume: () => {}, vc_levels: () => ({}), vc_conf_state: () => null, vc_extra_all: () => {},
  vc_conf_start: () => { throw new Error('Not in the demo') }, vc_conf_join: () => { throw new Error('Not in the demo') },
  vc_conf_invite: () => {}, vc_conf_link: () => ({ link: F.video.invite, qr: svgUrl(inviteQr) }), vc_conf_revoke: () => {}, vc_conf_admit: () => {},
  vc_conf_remove: () => {}, vc_conf_lock: () => {}, vc_conf_waiting_room: () => {}, vc_conf_mute_all: () => {}, vc_conf_end: () => {},
  vc_conf_leave: () => {}, vc_conf_hand: () => {}, vc_chat: () => {}, vc_conf_use_sfu: () => { throw new Error('Not in the demo') },
  vc_sfu_secret: () => {},
  vc_net_state: () => ({ signal: { state: 'off' }, turnUser: '', turnPass: false, sfuSecret: false }), vc_turn_login: () => {}, vc_net_test: () => 'STUN reached: stun.example.test.', vc_ice: () => ({ config: {}, login: {} }),
  // Call audio.
  audio_devices: () => ({ mics: [{ name: 'demo_mic_builtin', label: 'Built-in Microphone' }, { name: 'demo_mic_usb', label: 'USB Headset Microphone' }],
    speakers: [{ name: 'demo_spk_builtin', label: 'Built-in Speakers' }, { name: 'demo_spk_usb', label: 'USB Headset' }], phone: true,
    active: callState.ctl?.route === 'bluetooth', chain: '' }),
  audio_test: () => {}, echo_tune: () => ({ micVolume: 35, was: 60, clipped: 0, leftover: 2 }),
  call_meter: () => (callState.ctl?.route === 'bluetooth' ? meter() : { active: false }),
  call_steps: () => steps,
  measure_call_delay: () => new Promise((r) => setTimeout(() => r({ measured: 22, best: 40 }), 1500)),
  test_mics: () => new Promise((r) => setTimeout(() => r([
    { name: 'demo_mic_usb', label: 'USB Headset Microphone', volume: 70, score: { voiceDb: -22, noiseDb: -71, clarityDb: 49, clipped: 0, verdict: 'good', rank: 49 } },
    { name: 'demo_mic_builtin', label: 'Built-in Microphone', volume: 26, score: { voiceDb: -47, noiseDb: -68, clarityDb: 21, clipped: 0, verdict: 'quiet', rank: 18.9 } },
    { name: 'demo_mic_webcam', label: 'Webcam Microphone', volume: 100, score: { voiceDb: -30, noiseDb: -39, clarityDb: 9, clipped: 0, verdict: 'noisy', rank: 9 } },
  ]), 6000)),
  play_mic_test: () => new Promise((r) => setTimeout(r, 1500)),
  answer_call: ({ how }) => active(how === 'computer' ? 'bluetooth' : how === 'speaker' ? 'speaker' : 'earpiece', how === 'speaker'),
  call_action: ({ action }) => {
    const c = callState
    if (action === 'answer') return active('earpiece')
    if (action === 'decline') { later(300, { t: 'call', state: 'idle' }); callState = { state: 'idle' }; return }
    if (action === 'mute') { mutedRing = true; return }
    if (!c.ctl) return
    const route = action === 'speaker.on' ? 'speaker' : action === 'speaker.off' || action === 'audio.phone' ? 'earpiece' : action === 'audio.computer' ? 'bluetooth' : c.ctl.route
    const next = { ...c, speaker: route === 'speaker', ctl: { ...c.ctl, route, btAddr: route === 'bluetooth' ? PC.bt : '',
      muted: action === 'mic.off' ? true : action === 'mic.on' ? false : c.ctl.muted, phase: action === 'hold.on' ? 'held' : action === 'hold.off' ? 'active' : c.ctl.phase } }
    setCall(next)
  },
  dial: ({ number }) => { const ct = contacts.find((x) => x.phones.some((p) => numberKey(p.value) === numberKey(number)))
    setCall({ state: 'active', number: e164(number), name: ct?.name ?? '', speaker: config.call_audio === 'speaker',
      ctl: ctl(config.call_audio === 'computer' ? 'bluetooth' : config.call_audio === 'speaker' ? 'speaker' : 'earpiece', { phase: 'dialing', since: 0 }) })
    later(300, { t: 'call.result', action: 'dial', ok: true }) },
  calls_get: ({ contacts: withContacts }) => { later(150, { t: 'calls', calls: F.calls.map((c) => ({ ...c, date: ago(c.ago) })), error: '', ...(withContacts ? { contacts } : {}) }) },
  contacts_get: () => { later(150, { t: 'contacts', seq: 0, last: true, contacts, error: '', accounts: [{ label: 'Phone', type: 'local', name: '' }], canEdit: true }) },
  contact_change: ({ change }) => { const cid = 'demo-' + ++nextId; later(300, { t: 'contact.result', cid, ok: true, id: change?.id ?? nextId }); return cid },
  contact_photos: () => {},
  local_photos: () => ({ ...local }),
  local_photo_set: ({ key, data }) => { if (data) local[key] = data; else delete local[key] },
  part: () => svgUrl(landscapeSvg),
  save_part: ({ name }) => '/home/demo/Downloads/' + name,
}

export async function invoke(cmd, args = {}) {
  const f = C[cmd]
  if (!f) throw `Not in demo mode: ${cmd}`
  return f(args)
}
export async function listen(_name, fn) {
  handlers.add(fn)
  return () => handlers.delete(fn)
}

// For the screenshot script: window.__demo.scene('ringing'), window.__demo.emit({...}).
if (typeof window !== 'undefined') {
  window.__demo = { scene: (s) => scenes[s]?.(), emit, scenes: Object.keys(scenes) }
  const first = new URLSearchParams(location.search).get('scene')
  if (first) setTimeout(() => scenes[first]?.(), 600)
}
