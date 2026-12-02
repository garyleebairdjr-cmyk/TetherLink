<script>
  import { app } from './state.svelte.js'
  import { AFTER } from './lib.js'
  import { addRule, kindLabel } from './notifs.svelte.js'
  const rules = $derived(app.settings?.config.auto_dismiss ?? [])
  const kindRule = (k) => rules.find((r) => !r.pkg && r.kind === k)
  const appRules = $derived(rules.filter((r) => r.pkg).sort((a, b) => (a.app || a.pkg).localeCompare(b.app || b.pkg)))
</script>
<div class="card"><h2>Auto-dismiss</h2>
  <p class="dim">Clears phone notifications by kind, on the phone too. A rule for one app wins over a rule for its kind. Rules run while this computer is connected to the phone.</p>
  {#each app.settings.kinds as k}
    <div class="row"><span><b>{k.label}</b>{#if k.note}<small>{k.note}</small>{/if}</span>
      <select aria-label={`Auto-dismiss ${k.label}`} value={kindRule(k.key)?.after ?? -1} onchange={(e) => addRule({ kind: k.key, after: +e.target.value < 0 ? null : +e.target.value })}>
        {#each AFTER as [m, t]}<option value={m}>{t}</option>{/each}</select></div>
  {/each}
  {#if appRules.length}<h3>For one app</h3>
    {#each appRules as r (r.pkg + r.kind)}
      <div class="row"><span><b>{r.app || r.pkg}</b><small>{r.kind ? kindLabel(r.kind) : 'Every kind'}</small></span>
        <span class="acts"><select aria-label={`Auto-dismiss ${r.app || r.pkg}`} value={r.after} onchange={(e) => addRule({ ...r, after: +e.target.value })}>{#each AFTER as [m, t]}<option value={m}>{m < 0 ? 'Never' : t}</option>{/each}</select>
          <button onclick={() => addRule({ ...r, after: null })} aria-label={`Remove rule for ${r.app || r.pkg}`}>Remove</button></span></div>
    {/each}
  {:else}<p class="dim">To add a rule for one app, use “Auto-dismiss like this…” on a notification, or Apply on a pattern below.</p>{/if}
</div>
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; } .card p, h3 { margin: 0; } h3 { margin-top: 8px; font-size: 15px; }
  .row { display: flex; justify-content: space-between; gap: 20px; align-items: center; padding: 4px 0; } .row span { display: grid; } .row b { font-weight: 500; } .row small { color: var(--dim); font-size: 13px; } .acts { display: flex !important; gap: 8px; } select { color: var(--ink); min-width: 150px; }
</style>
