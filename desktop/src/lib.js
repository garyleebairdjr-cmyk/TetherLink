/** Splits text into plain pieces and http(s) links, so nothing is ever rendered as HTML. */
export function linkify(text) {
  const out = []
  let at = 0
  for (const m of text.matchAll(/https?:\/\/[^\s<>"]+/g)) {
    const url = m[0].replace(/[.,;:!?)\]}'"]+$/, '')
    if (m.index > at) out.push({ text: text.slice(at, m.index) })
    out.push({ url })
    at = m.index + url.length
  }
  if (at < text.length) out.push({ text: text.slice(at) })
  return out
}

/** How a message in this chat can be sent: the first entry is the default. */
export function sendModes(thread, routes) {
  if (!thread) return []
  const r = (routes || []).find((x) => x.thread === thread.id)
  const modes = []
  if (r) modes.push({ mode: 'reply', label: 'Reply via Messages', note: r.live ? '' : 'Notification was dismissed; this may not work.' })
  if (thread.sms) modes.push({ mode: 'sms', label: thread.group ? 'Send as group MMS' : 'Send as SMS', note: r ? '' : 'Carrier rates may apply.' })
  return modes
}

export function when(ms, now = Date.now()) {
  const d = new Date(ms)
  const day = new Date(now).toDateString() === d.toDateString()
  return day
    ? d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
    : d.toLocaleDateString([], { month: 'short', day: 'numeric', ...(now - ms > 300 * 864e5 ? { year: 'numeric' } : {}) })
}

/** Speaker toggle for a call in progress; null when the phone does not report its speaker. */
export function speakerButton(call) {
  if (call?.state !== 'active' || typeof call.speaker !== 'boolean') return null
  return call.speaker ? { action: 'speaker.off', label: 'Turn speaker off' } : { action: 'speaker.on', label: 'Turn speaker on' }
}

/** The number to dial, or null. Codes with * or # are not allowed; the phone checks again. */
export function dialable(text) {
  const s = (text ?? '').replace(/[\s\-().]/g, '')
  return /^\+?\d{2,15}$/.test(s) ? s : null
}

/** Entries whose name contains the text, or whose number contains its digits. */
export function findPeople(rows, text) {
  const q = text.trim().toLowerCase()
  if (!q) return rows
  const digits = /^[\d\s\-+().]+$/.test(q) ? q.replace(/\D/g, '') : ''
  return rows.filter((r) => r.name.toLowerCase().includes(q) || (digits && r.number.replace(/\D/g, '').includes(digits)))
}

const KINDS = { incoming: 'Incoming', outgoing: 'Outgoing', missed: 'Missed', declined: 'Declined', blocked: 'Blocked', voicemail: 'Voicemail', other: 'Call' }
export function callKind(c) {
  const s = c.duration
  const len = s >= 3600 ? `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min` : s >= 60 ? `${Math.floor(s / 60)} min` : `${s} s`
  return (KINDS[c.type] ?? 'Call') + (s > 0 ? ' · ' + len : '')
}

export const initials = (name) => {
  const w = (name || '').replace(/[^\p{L}\p{N}\s]/gu, ' ').trim().split(/\s+/).filter((x) => /^\p{L}/u.test(x))
  return (w.length > 1 ? w[0][0] + w[w.length - 1][0] : (w[0] ?? '').slice(0, 1)).toUpperCase()
}
/** A steady color per person. */
export const hue = (s) => [...(s || '')].reduce((h, c) => (h * 31 + c.codePointAt(0)) % 360, 7)

/** Display form only; what is dialed is never changed by this. */
export function formatPhone(n) {
  const s = (n ?? '').replace(/[^\d+*#]/g, '')
  const m = /^(\+?1)?(\d{3})(\d{3})(\d{4})$/.exec(s)
  if (m && (m[1] || s.length === 10)) return `${m[1] ? '+1 ' : ''}(${m[2]}) ${m[3]}-${m[4]}`
  return /^\d{7}$/.test(s) ? `${s.slice(0, 3)}-${s.slice(3)}` : s || (n ?? '')
}
export function clock(ms) {
  const s = Math.max(0, Math.floor(ms / 1000)), p = (x) => String(x).padStart(2, '0')
  return s >= 3600 ? `${Math.floor(s / 3600)}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}` : `${Math.floor(s / 60)}:${p(s % 60)}`
}
export function dayLabel(ms, now = Date.now()) {
  const d = new Date(ms), n = new Date(now), y = new Date(n.getFullYear(), n.getMonth(), n.getDate() - 1)
  if (d.toDateString() === n.toDateString()) return 'Today'
  if (d.toDateString() === y.toDateString()) return 'Yesterday'
  return d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric', ...(d.getFullYear() !== n.getFullYear() ? { year: 'numeric' } : {}) })
}
/** Marks where a new day or a new run of messages from one person starts. */
export function layout(msgs) {
  let last
  return msgs.map((m) => {
    const day = !last || new Date(last.date).toDateString() !== new Date(m.date).toDateString()
    const first = day || last.out !== m.out || last.sender !== m.sender || m.date - last.date > 6e5
    last = m
    return { m, day, first }
  })
}

/** Same key for the same number written differently; empty when it is not a full number. */
export function numberKey(n) {
  const d = (n ?? '').replace(/\D/g, '')
  const k = d.length === 11 && d[0] === '1' ? d.slice(1) : d
  return k.length >= 3 && k.length <= 15 ? k : ''
}
/** Number and name lookups. Anything two contacts share is left out, so nobody gets the wrong picture. */
export function indexPeople(list) {
  const num = new Map(), name = new Map()
  const put = (m, k, c) => k && m.set(k, m.has(k) && m.get(k) !== c ? null : c)
  for (const c of list) {
    for (const p of c.phones) put(num, numberKey(p.value), c)
    put(name, c.name.trim().toLowerCase(), c)
  }
  return { num, name }
}
/** Contacts whose name, company, e-mail or number matches. */
export function findContacts(list, text) {
  const q = text.trim().toLowerCase()
  if (!q) return list
  const digits = /^[\d\s\-+().]+$/.test(q) ? q.replace(/\D/g, '') : ''
  return list.filter((c) => `${c.name} ${c.company}`.toLowerCase().includes(q) || c.emails.some((e) => e.value.toLowerCase().includes(q)) || (digits && c.phones.some((p) => p.value.replace(/\D/g, '').includes(digits))))
}
/** Finds the contact a picture file is named after: a full number or an exact name. */
export function matchPicture(fileName, index) {
  const base = fileName.replace(/\.[^.]+$/, '')
  if (/^[\d\s\-+().]{7,}$/.test(base)) return index.num.get(numberKey(base)) ?? null
  return index.name.get(base.replace(/[_]+/g, ' ').replace(/\s+/g, ' ').trim().toLowerCase()) ?? null
}
/** One-click problems worth showing before saving. */
export function contactProblem(e) {
  for (const p of e.phones) if (p.value.trim() && !/^[\d+\-() .*#,;/x]*\d[\d+\-() .*#,;/x]*$/.test(p.value)) return `"${p.value}" is not a phone number.`
  for (const m of e.emails) if (m.value.trim() && !/^[^\s@]+@[^\s@]+$/.test(m.value.trim())) return `"${m.value}" is not an e-mail address.`
  if (![e.first, e.last, e.company, ...e.phones.map((p) => p.value), ...e.emails.map((m) => m.value)].some((s) => s.trim())) return 'Enter a name or a number.'
  return ''
}

/** What the user may have to do on this computer, by system. */
export function osGuide(os) {
  return {
    linux: { name: 'Linux', bluetooth: 'If it does not turn on: Ubuntu Settings, Bluetooth.', wifi: 'If the phone cannot connect, the firewall may need a change. Tether Link checks this below.' },
    windows: { name: 'Windows', bluetooth: 'Windows Settings, Bluetooth & devices, Bluetooth: On.', wifi: 'If Windows asks, allow Tether Link on Private networks. Do not allow Public networks.' },
    macos: { name: 'macOS', bluetooth: 'System Settings, Bluetooth: On.', wifi: 'If macOS asks, allow Tether Link to find devices on your local network and to accept incoming connections.' },
  }[os] ?? { name: 'this computer', bluetooth: 'Turn on Bluetooth in the system settings.', wifi: 'If the system asks, allow Tether Link on your local network.' }
}

/** Address-book suggestions for a recipient box: every number of every match, then the typed number. */
export function suggest(people, text, chosen = []) {
  const q = text.trim().toLowerCase()
  if (!q) return []
  const taken = new Set(chosen.map((c) => numberKey(c.number)))
  const digits = /^[\d\s\-+().]+$/.test(q) ? q.replace(/\D/g, '') : ''
  const out = []
  for (const c of people) {
    const byName = c.name.toLowerCase().includes(q)
    const hit = (p) => byName || (digits && p.value.replace(/\D/g, '').includes(digits))
    for (const p of c.phones) if (hit(p) && !taken.has(numberKey(p.value)) && dialable(p.value)) out.push({ name: c.name, number: p.value, label: p.type === 'custom' ? p.label : p.type, id: c.id })
    if (out.length >= 8) break
  }
  const typed = dialable(text)
  // A typed number that is only part of a listed one is not offered on its own.
  if (typed && !taken.has(numberKey(typed)) && !out.some((o) => o.number.replace(/\D/g, '').includes(typed.replace(/\D/g, '')))) out.push({ name: '', number: typed, label: 'new number', id: 0 })
  return out
}

/** Groups of separate contacts that look like the same person: a shared number or the same full name. */
export function findDuplicates(list) {
  const up = list.map((_, i) => i)
  const root = (i) => (up[i] === i ? i : (up[i] = root(up[i])))
  const seen = new Map()
  const link = (k, i) => { if (!k) return; if (seen.has(k)) up[root(i)] = root(seen.get(k)); else seen.set(k, i) }
  list.forEach((c, i) => {
    for (const p of c.phones) link('n' + numberKey(p.value), i)
    const name = c.name.trim().toLowerCase().replace(/\s+/g, ' ')
    // One word is too often two different people.
    if (name.includes(' ') && !/^[\d\s+\-().]+$/.test(name)) link('a' + name, i)
  })
  const groups = new Map()
  list.forEach((c, i) => { if (c.editable) { const r = root(i); groups.set(r, [...(groups.get(r) ?? []), c]) } })
  return [...groups.values()].filter((g) => g.length > 1 && g.length <= 10)
}

const TYPES = { mobile: 'CELL', home: 'HOME', work: 'WORK', main: 'MAIN', other: 'OTHER' }
const vEsc = (s) => String(s ?? '').replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/([,;])/g, '\\$1')
/** Long lines are folded at 75 bytes, as vCard requires. */
function fold(line) {
  const out = []
  let cur = '', n = 0
  for (const ch of line) {
    const b = new TextEncoder().encode(ch).length
    if (n + b > (out.length ? 74 : 75)) { out.push(cur); cur = ''; n = 0 }
    cur += ch; n += b
  }
  out.push(cur)
  return out.join('\r\n ')
}
/** vCard 3.0, which Google, Outlook, Apple and Android all import. `photos` maps contact id to base64 JPEG. */
export function toVCard(list, photos = {}) {
  return list.map((c) => {
    const l = ['BEGIN:VCARD', 'VERSION:3.0', `N:${vEsc(c.last)};${vEsc(c.first)};;;`, `FN:${vEsc(c.name || [c.first, c.last].filter(Boolean).join(' ') || c.company || c.phones[0]?.value || '')}`]
    if (c.company) l.push(`ORG:${vEsc(c.company)}`)
    for (const p of c.phones) l.push(`TEL;TYPE=${p.type === 'custom' ? 'VOICE' : TYPES[p.type] ?? 'VOICE'}:${vEsc(p.value)}`)
    for (const m of c.emails) l.push(`EMAIL;TYPE=INTERNET,${m.type === 'work' ? 'WORK' : m.type === 'home' ? 'HOME' : 'OTHER'}:${vEsc(m.value)}`)
    if (c.starred) l.push('CATEGORIES:Favorites')
    if (photos[c.id]) l.push(`PHOTO;ENCODING=b;TYPE=JPEG:${photos[c.id]}`)
    l.push('END:VCARD')
    return l.map(fold).join('\r\n')
  }).join('\r\n') + '\r\n'
}
/** A spreadsheet-friendly list, one row per contact. */
export function toCSV(list) {
  const q = (s) => { const t = String(s ?? ''); return /[",\n\r]/.test(t) || /^[=+\-@]/.test(t) ? `"${(/^[=+\-@]/.test(t) && !/^\+?\d/.test(t) ? "'" : '') + t.replace(/"/g, '""')}"` : t }
  const np = Math.max(1, ...list.map((c) => c.phones.length)), ne = Math.max(1, ...list.map((c) => c.emails.length))
  const head = ['Name', 'First name', 'Last name', 'Company', 'Favorite', 'Saved in']
  for (let i = 1; i <= np; i++) head.push(`Phone ${i} type`, `Phone ${i}`)
  for (let i = 1; i <= ne; i++) head.push(`E-mail ${i} type`, `E-mail ${i}`)
  const rows = list.map((c) => {
    const r = [c.name, c.first, c.last, c.company, c.starred ? 'yes' : '', (c.where ?? []).map((w) => w.label).join(' + ')]
    for (let i = 0; i < np; i++) r.push(c.phones[i] ? (c.phones[i].type === 'custom' ? c.phones[i].label : c.phones[i].type) : '', c.phones[i]?.value ?? '')
    for (let i = 0; i < ne; i++) r.push(c.emails[i] ? (c.emails[i].type === 'custom' ? c.emails[i].label : c.emails[i].type) : '', c.emails[i]?.value ?? '')
    return r.map(q).join(',')
  })
  return '\ufeff' + [head.map(q).join(','), ...rows].join('\r\n') + '\r\n'
}
/** Where a contact is saved, for filters: google, phone, or other. */
export function placeOf(w) {
  return w.type === 'com.google' ? 'google' : w.label === 'This phone only' ? 'phone' : 'other'
}

const SMS_APPS = ['com.google.android.apps.messaging', 'com.samsung.android.messaging', 'com.android.mms']
/**
 * Where a phone notification can take you, best first: its chat, a new text, a call back, the Calls page, or the phone.
 * `numberOf(name)` finds a contact's number by name.
 */
export function notifLinks(n, threads, numberOf = () => '') {
  const out = []
  const sms = SMS_APPS.includes(n.pkg)
  const calls = n.kind === 'calls'
  const solo = (num) => threads.find((t) => !t.group && t.addresses?.length === 1 && numberKey(t.addresses[0]) === numberKey(num))
  // The phone's own number for the sender comes first, then a title or text that is a number or a contact's name.
  const number = [n.number, n.title, ...(calls ? [n.text] : [])].map((s) => dialable(s) || (s ? dialable(numberOf(s.trim())) : null)).find(Boolean) ?? ''
  let thread = threads.find((t) => t.id === n.thread)
  if (!thread && sms) thread = (number && solo(number)) || threads.find((t) => t.title && t.title === n.title)
  if (thread) out.push({ to: 'chat', thread: thread.id, label: 'Open chat' })
  else if (sms && number) out.push({ to: 'text', number, label: 'Open chat' })
  if (calls) {
    if (number) {
      out.push({ to: 'call', number, label: 'Call back' })
      const t = solo(number)
      out.push(t ? { to: 'chat', thread: t.id, label: 'Open chat' } : { to: 'text', number, label: 'Text' })
    } else out.push({ to: 'calls', label: 'Calls' })
  } else if (!sms && n.kind === 'messages' && number) {
    // Another chat app: the texting chat with the same person is the next best thing.
    const t = solo(number)
    out.push(t ? { to: 'chat', thread: t.id, label: 'Text chat' } : { to: 'text', number, label: 'Text instead' })
  }
  if (n.open) out.push({ to: 'phone', label: 'Open on phone' })
  return out
}

/** Auto-dismiss times, in minutes; -1 keeps. */
export const AFTER = [[-1, 'Keep'], [0, 'Right away'], [5, 'After 5 min'], [15, 'After 15 min'], [60, 'After 1 hour'], [240, 'After 4 hours'], [1440, 'After 1 day']]
export const afterLabel = (m) => AFTER.find((a) => a[0] === m)?.[1] ?? `After ${m} min`
/** The rule for an app and kind, most specific first, as the desktop applies it. */
export function ruleFor(rules, pkg, kind) {
  return rules.find((r) => r.pkg === pkg && r.kind === kind) ?? rules.find((r) => r.pkg === pkg && !r.kind) ?? rules.find((r) => !r.pkg && r.kind === kind) ?? null
}
/** Rules with this one added, or replacing the one for the same app and kind. `after` null removes it. */
export function withRule(rules, { kind = '', pkg = '', app = '', after }) {
  const rest = rules.filter((r) => !(r.kind === kind && r.pkg === pkg))
  return after === null || after === undefined ? rest : [...rest, { kind, pkg, app, after }]
}
