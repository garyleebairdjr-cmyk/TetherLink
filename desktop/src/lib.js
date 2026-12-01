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
