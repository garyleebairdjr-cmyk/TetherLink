import { app, say, saveConfig } from './state.svelte.js'
import { withRule, afterLabel } from './lib.js'

export const kindLabel = (k) => app.settings?.kinds?.find((x) => x.key === k)?.label ?? 'Everything else'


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
