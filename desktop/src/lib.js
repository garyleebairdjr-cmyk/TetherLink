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
