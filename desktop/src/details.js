// "Call details": the numbers of a call in words, from the network side's statistics (str0m) and
// what the encoders and decoders here report. Nothing is logged or stored.

const PATHS = { lan: 'Your local network, directly', internet: 'The internet, directly', relay: 'Through a relay' }

const pct = (f) => (f == null ? '–' : `${(f * 100).toFixed(f < 0.1 ? 1 : 0)}%`)
const kbit = (k) => (k == null ? '–' : k >= 1000 ? `${(k / 1000).toFixed(1)} Mbit/s` : `${Math.round(k)} kbit/s`)
const pic = (p) => (p && p.w ? `${p.w}×${p.h}, ${p.fps} per second` : 'none')

/**
 * Lines of [label, value] for one connection (a two-person call, one person of a group call, or
 * the group-call server).
 * stats: the engine's vcall.stats; path: "lan" | "internet" | "relay";
 * out: what we send { cam, screen, paused }; inn: what we receive from this person { cam, screen }.
 */
export function details({ stats, path, out, inn, viaServer = false }) {
  const s = stats ?? {}
  const streams = s.streams ?? []
  const sum = (dir) => streams.filter((x) => x.dir === dir).reduce((a, x) => a + (x.kbps ?? 0), 0)
  const one = (dir, kind) => streams.filter((x) => x.dir === dir && x.kind === kind)
  const lossOf = (dir, kind) => { const l = one(dir, kind).map((x) => x.loss).filter((x) => x != null); return l.length ? Math.max(...l) : null }
  const jit = one('in', 'audio').map((x) => x.jitterMs).filter((x) => x != null)
  const lines = [
    ['Connection', (PATHS[path] ?? 'Connecting') + (path === 'relay' && s.relay ? ` (${s.relay})` : '')],
    ['Round trip', s.rttMs == null ? '–' : `${s.rttMs} ms`],
    ['Packets lost', `coming in ${pct(s.lossIn ?? lossOf('in', 'camera'))}, going out ${pct(s.lossOut ?? lossOf('out', 'camera'))}`],
    ['Jitter', (jit.length ? `${Math.max(...jit)} ms` : '–') + (s.jitterMs != null ? `; sound buffer ${s.jitterMs} ms` : '')],
    ['Sending', `${kbit(sum('out'))} (the connection allows ${kbit(s.bweKbps)})`],
    ['Receiving', kbit(sum('in'))],
    ['Your camera', out?.paused ? 'paused: too slow for pictures, sound continues' : pic(out?.cam)],
    ['Your shared screen', pic(out?.screen)],
    ['Their camera', pic(inn?.cam)],
    ['Their shared screen', pic(inn?.screen)],
    ['Codecs', 'VP8 pictures, Opus sound'],
    ['Encryption', viaServer || s.frameE2ee
      ? 'On: DTLS-SRTP to the server, and each picture and sound end to end with the call’s key'
      : 'On: DTLS-SRTP end to end, checked against your contact’s identity'],
  ]
  if (s.shaped != null) lines.push(['Test network', `on (debug build): ${s.shaped} packets dropped`])
  return lines
}
