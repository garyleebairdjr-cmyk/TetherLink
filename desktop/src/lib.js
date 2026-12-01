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
