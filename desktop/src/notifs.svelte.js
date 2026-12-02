import { app, call, say, saveConfig, openChat, openCalls } from './state.svelte.js'
import { byName } from './people.svelte.js'
import { notifLinks, withRule, afterLabel } from './lib.js'

/** Links for a phone notification, best first. */
export const linksOf = (n) => notifLinks(n, app.threads, (name) => byName(name)?.phones?.[0]?.value ?? '')
export const kindLabel = (k) => app.settings?.kinds?.find((x) => x.key === k)?.label ?? 'Everything else'

export function follow(link, n) {
  if (link.to === 'phone') {
    call('notif_open', { key: n.key }).then((r) => r !== undefined && say(`Tap “Open in ${n.app}” on your phone.`))
    return
  }
  call('notif_used', { key: n.key })
  if (link.to === 'chat') { app.gotoThread = link.thread; app.view = 'chats' }
  else if (link.to === 'text') openChat(link.number)
  else if (link.to === 'call') openCalls(link.number, n.title)
  else openCalls()
}
/** The best link that stays on this computer, or null. */
export const primary = (n) => linksOf(n).find((l) => l.to !== 'phone') ?? null

export async function addRule(rule) {
  const ok = await saveConfig({ auto_dismiss: withRule(app.settings.config.auto_dismiss ?? [], rule) })
  if (ok && rule.after !== null && rule.after !== undefined) {
    const what = [rule.kind ? kindLabel(rule.kind) : 'Everything', rule.app ? `from ${rule.app}` : ''].filter(Boolean).join(' ')
    say(rule.after < 0 ? `${what} will be kept.` : `${what}: auto-dismiss ${afterLabel(rule.after).toLowerCase()}.`)
  }
  return ok
}
/** Offers a rule that a pattern suggests, as a toast with one button. */
export function offer(row) {
  if (!row?.suggest) return
  const when = afterLabel(row.suggest.after).toLowerCase()
  say(`${row.kindLabel} from ${row.app || row.pkg}: ${row.suggest.reason} Auto-dismiss them ${when}?`,
    () => addRule({ kind: row.kind, pkg: row.pkg, app: row.app, after: row.suggest.after }), 'Auto-dismiss')
}
