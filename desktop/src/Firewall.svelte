<script>
  import { app, call, loadNet, copy, say } from './state.svelte.js'
  import Icon from './Icon.svelte'
  let { quiet = false } = $props()
  let busy = $state(false), show = $state(false)
  const f = $derived(app.net?.firewall)
  const works = $derived(app.status.via === 'wifi')
  const bad = $derived(f && !works && (f.state === 'closed' || f.state === 'unknown'))
  async function fix() {
    busy = true
    const ok = (await call('firewall_fix')) !== undefined
    await loadNet(); busy = false
    if (ok) say('The firewall now allows your phone'); else show = true
  }
</script>
{#if app.net?.error}<div class="box warn"><Icon name="shield" /><div><b>Not listening on Wi-Fi</b><p>{app.net.error}</p></div></div>{/if}
{#if f && (!quiet || bad)}
  <div class="box" class:warn={bad}>
    <Icon name="shield" />
    <div>
      <b>{works ? 'Firewall: your phone is getting through' : f.state === 'off' ? 'Firewall: nothing is blocking' : f.state === 'open' ? 'Firewall: port is open' : 'The firewall may block your phone'}</b>
      <p class="dim">{f.detail}</p>
      <div class="acts">
        {#if bad && f.can_fix}<button class="primary" disabled={busy} onclick={fix}>{busy ? 'Waiting for approval…' : `Open port ${app.net.port}`}</button>{/if}
        {#if bad || !quiet}<button onclick={() => (show = !show)}>{show ? 'Hide' : 'Request for an administrator'}</button>{/if}
        {#if !quiet}<button onclick={loadNet}>Check again</button>{/if}
      </div>
      {#if show}<textarea readonly rows="9" aria-label="Request for an administrator">{f.admin}</textarea><button onclick={() => copy(f.admin)}>Copy request</button>{/if}
    </div>
  </div>
{/if}
<style>
  .box { display: flex; gap: 12px; border: 1px solid var(--line); border-radius: 12px; padding: 14px; } .box > div { flex: 1; min-width: 0; display: grid; gap: 6px; justify-items: start; }
  .box.warn { border-color: var(--warn); background: var(--warn-soft); } p { margin: 0; } .acts { display: flex; gap: 8px; flex-wrap: wrap; } textarea { font: 12px/1.5 monospace; }
</style>
