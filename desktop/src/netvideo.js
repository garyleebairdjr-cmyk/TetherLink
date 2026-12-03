// Pure helpers for Settings > Video calls and the internet, testable without a window.

/** Offered only behind an explicit button with a disclosure; never used by default. */
export const PUBLIC_STUN = [
  { host: 'stun.nextcloud.com:443', by: 'Nextcloud GmbH' },
  { host: 'stun.cloudflare.com:3478', by: 'Cloudflare' },
]

/** One server per line (or comma), trimmed, without blanks or repeats, at most 5. */
export function splitServers(text) {
  const seen = new Set()
  return String(text).split(/[\n,]/).map((s) => s.trim()).filter((s) => s && !seen.has(s) && seen.add(s)).slice(0, 5)
}

export const PATH_WORDS = { lan: 'Connected over your Wi-Fi', internet: 'Connected over the internet', relay: 'Connected through a relay' }

/** The path of a call from its chosen candidate pair (the same words as the Linux engine). */
export function pathOf(localType, remoteType, remoteAddress) {
  if (localType === 'relay' || remoteType === 'relay') return 'relay'
  const a = String(remoteAddress ?? '')
  const local = /^(10\.|192\.168\.|127\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)/.test(a) || /^(fe80|fc|fd)/i.test(a) || a.endsWith('.local')
  return local ? 'lan' : 'internet'
}

/** ICE servers for the window's own WebRTC (Windows, macOS) from the saved settings. */
export function iceServers(cfg, login) {
  if (!cfg || cfg.lan_only) return { iceServers: [], iceTransportPolicy: 'all' }
  const host = (s) => s.replace(/^(stun|turn):/, '')
  const list = (cfg.stun_servers ?? []).map((s) => ({ urls: `stun:${host(s)}` }))
  if (cfg.turn_server) list.push({ urls: `turn:${host(cfg.turn_server)}?transport=udp`, username: login?.user ?? '', credential: login?.pass ?? '' })
  return { iceServers: list, iceTransportPolicy: cfg.relay_only && cfg.turn_server ? 'relay' : 'all' }
}
