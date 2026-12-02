<script>
  import { app, call, saveConfig, confirm, say } from './state.svelte.js'
  import { afterLabel } from './lib.js'
  import { addRule } from './notifs.svelte.js'
  import Toggle from './Toggle.svelte'
  let data = $state(null), all = $state(false)
  const load = async () => (data = (await call('notif_patterns')) ?? data)
  $effect(() => { load() })
  const rows = $derived((data?.rows ?? []).slice(0, all ? undefined : 12))
  const hour = (h) => (h === null || h === undefined ? '' : new Date(2000, 0, 1, h).toLocaleTimeString([], { hour: 'numeric' }))
  async function apply(r) { if (await addRule({ kind: r.kind, pkg: r.pkg, app: r.app, after: r.suggest.after })) load() }
  async function clear() { if (await confirm('Forget everything learned about how you handle notifications? Rules stay.', 'Forget')) { await call('notif_patterns_clear'); load() } }
  async function exportCsv() { const f = await call('settings_export', { format: 'patterns', password: '', patterns: false }); if (f) say('Saved to ' + f, () => call('show_file', { path: f }), 'Show') }
</script>
<div class="card"><h2>Patterns</h2>
  <Toggle label="Learn from how I handle notifications" note="Counts, per app and kind, how many arrive and whether they are opened, answered or cleared. Kept on this computer. Never the text." on={app.settings.config.learn_patterns} change={async (v) => { await saveConfig({ learn_patterns: v }); load() }} />
  {#if rows.length}
    <div class="scroll"><table>
      <thead><tr><th>App</th><th>Kind</th><th title="Notifications seen">Seen</th><th title="Opened or answered from this computer">Used</th><th title="Dismissed here or cleared on the phone">Cleared</th><th>Usually</th><th>Rule</th></tr></thead>
      <tbody>{#each rows as r (r.pkg + r.kind)}
        <tr><td title={r.pkg}>{r.app || r.pkg}</td><td>{r.kindLabel}</td><td>{r.seen}</td><td>{r.opened + r.replied}</td><td>{r.dismissed + r.cleared}</td>
          <td class="dim">{r.avgMinutes >= 0 ? (r.avgMinutes < 60 ? `gone in ${Math.max(1, r.avgMinutes)} min` : `gone in ${Math.round(r.avgMinutes / 60)} h`) : ''}{#if r.busiestHour !== null}{r.avgMinutes >= 0 ? ', ' : ''}most at {hour(r.busiestHour)}{/if}</td>
          <td>{#if r.rule}{r.rule.after < 0 ? 'Kept' : afterLabel(r.rule.after)}{:else if r.suggest}<button class="primary" title={r.suggest.reason} onclick={() => apply(r)}>{afterLabel(r.suggest.after)}?</button>{:else}<span class="dim">—</span>{/if}</td></tr>
        {#if r.suggest && !r.rule}<tr class="why"><td colspan="7">{r.suggest.reason}</td></tr>{/if}
      {/each}</tbody></table></div>
    <div class="acts">{#if (data?.rows.length ?? 0) > 12}<button onclick={() => (all = !all)}>{all ? 'Show fewer' : `Show all ${data.rows.length}`}</button>{/if}
      <button onclick={exportCsv}>Export as CSV</button><button class="danger" onclick={clear}>Forget patterns</button></div>
  {:else}<p class="dim">{app.settings.config.learn_patterns ? 'Nothing learned yet. Suggestions appear after a few notifications from the same app.' : 'Learning is off.'}</p>{/if}
</div>
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; } .card p { margin: 0; } .acts { display: flex; gap: 8px; flex-wrap: wrap; }
  .scroll { overflow-x: auto; } table { border-collapse: collapse; width: 100%; font-size: 13.5px; } th { text-align: left; color: var(--dim); font-weight: 500; } th, td { padding: 6px 8px; border-bottom: 1px solid var(--line); } td button { padding: 3px 10px; font-size: 13px; }
  .why td { color: var(--dim); font-size: 12.5px; padding-top: 0; } tr:has(+ .why) td { border-bottom: 0; }
</style>
