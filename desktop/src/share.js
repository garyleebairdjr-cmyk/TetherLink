// Screen sharing steps that do not need a screen, so they can be tested on their own.
// A share is: say "asking" → the system picker → "on" (or "cancelled", and nothing was captured)
// → "off". The other side shows each state in words, never a frozen or black picture.

/** Asks the system for a screen or window and starts sending it. Nothing is captured before the
 *  picker returns a stream, and nothing at all when it is cancelled.
 *  pick() → MediaStream (the system picker); begin(track) starts encoding; send(body) signals. */
export async function startShare({ pick, begin, send }) {
  send({ t: 'video.share', state: 'asking' })
  let stream
  try {
    stream = await pick()
  } catch (e) {
    send({ t: 'video.share', state: 'cancelled' })
    const denied = ['NotAllowedError', 'AbortError', 'SecurityError'].includes(e?.name)
    return { ok: false, cancelled: denied, error: denied ? '' : String(e?.message || e) }
  }
  const track = stream?.getVideoTracks?.()[0]
  if (!track) {
    stream?.getTracks?.().forEach((t) => t.stop())
    send({ t: 'video.share', state: 'cancelled' })
    return { ok: false, cancelled: true, error: '' }
  }
  const s = track.getSettings?.() ?? {}
  begin(track)
  send({ t: 'video.share', state: 'on', w: s.width ?? 0, h: s.height ?? 0 })
  return { ok: true, stream, track }
}

/** Ends a share: every captured track is stopped, then the other side is told. */
export function stopShare({ stream, end, send }) {
  stream?.getTracks?.().forEach((t) => t.stop())
  end?.()
  send({ t: 'video.share', state: 'off' })
}

/** Largest picture for a share, keeping the shape and even sizes (VP8 wants even), within `lines`. */
export function fitShare(w, h, lines) {
  if (!w || !h) return [0, 0]
  const maxW = Math.round(lines * 16 / 9), scale = Math.min(1, lines / h, maxW / w)
  const even = (x) => Math.max(2, Math.round(x * scale / 2) * 2)
  return [even(w), even(h)]
}

/** What the viewer says about the other side's share. */
export function shareWords(state, name) {
  switch (state) {
    case 'asking': return `${name} is choosing what to share…`
    case 'cancelled': return `${name} cancelled sharing`
    case 'off': return `${name} stopped sharing`
    case 'paused': return `${name} paused sharing for a phone call`
    default: return ''
  }
}

/** A fictional desktop for tests and two copies on one computer: windows, text, a frame number and
 *  the time it was drawn. Never a real screen. */
export function drawFakeScreen(cx, w, h, n) {
  cx.fillStyle = '#2b4a6f'; cx.fillRect(0, 0, w, h)
  const win = (x, y, ww, hh, title, lines) => {
    cx.fillStyle = '#f4f4f4'; cx.fillRect(x, y, ww, hh)
    cx.fillStyle = '#3b3f4a'; cx.fillRect(x, y, ww, 28)
    cx.fillStyle = '#fff'; cx.font = '18px sans-serif'; cx.fillText(title, x + 10, y + 20)
    cx.fillStyle = '#222'; cx.font = '26px sans-serif'
    lines.forEach((l, i) => cx.fillText(l, x + 18, y + 70 + i * 36))
  }
  win(w * 0.05, h * 0.12, w * 0.5, h * 0.6, 'Notes — example.txt', ['Shared screen test pattern', 'Nothing here is real.', `Frame ${n}`, 'The quick brown fox jumps over the lazy dog.', 'Text should stay sharp: 0 1 2 3 4 5 6 7 8 9'])
  win(w * 0.6, h * 0.3, w * 0.35, h * 0.45, 'Clock', [new Date(0).toISOString().slice(0, 10), `Tick ${n % 1000}`])
  // A moving mark so a frozen picture is easy to see.
  cx.fillStyle = '#ffcc00'; cx.fillRect((n * 7) % Math.max(1, w - 40), h - 60, 40, 40)
  cx.fillStyle = '#fff'; cx.font = `${Math.round(h / 16)}px sans-serif`; cx.fillText(`Share frame ${n}`, w * 0.6, h * 0.9)
}
