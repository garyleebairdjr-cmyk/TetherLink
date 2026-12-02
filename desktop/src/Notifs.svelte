<script>
  import { app, call, confirm } from './state.svelte.js'
  import { when, linkify, ruleFor, afterLabel, AFTER } from './lib.js'
  import { linksOf, follow, kindLabel, addRule, offer } from './notifs.svelte.js'
  import Avatar from './Avatar.svelte'
  let replies = $state({}), only = $state(''), shape = $state(null)
  const rules = $derived(app.settings?.config.auto_dismiss ?? [])
  const all = $derived([...app.status.notifs].sort((a, b) => b.time - a.time))
  const kinds = $derived([...new Set(all.map((n) => n.kind))])
  const shown = $derived(all.filter((n) => !only || n.kind === only))
  async function reply(n) {
    const text = (replies[n.key] ?? '').trim()
    if (text && (await call('notif_reply', { key: n.key, text })) !== undefined) replies[n.key] = ''
  }
  async function dismiss(n) {
    const r = await call('notif_dismiss', { key: n.key })
    // Dismissing these by hand has become a habit: offer to do it automatically.
    if (r) offer(r)
  }
  function clears(n) {
    const r = ruleFor(rules, n.pkg, n.kind)
    if (!r || r.after < 0) return ''
    const left = Math.ceil((n.time + r.after * 60000 - app.now) / 60000)
    return left <= 0 ? 'Clearing…' : left < 60 ? `Clears in ${left} min` : `Clears in ${Math.round(left / 60)} h`
  }
  function like(n) { shape = { n, scope: 'both', after: 0 } }
  async function saveShape() {
    const { n, scope, after } = shape
    if (await addRule({ kind: scope === 'app' ? '' : n.kind, pkg: scope === 'kind' ? '' : n.pkg, app: scope === 'kind' ? '' : n.app, after })) shape = null
  }
</script>
<div class="page"><div class="top"><h1>Notifications</h1>{#if app.status.notifs.length}<button onclick={async () => { if (await confirm(`Dismiss all ${app.status.notifs.length} notifications on your phone? This is like Clear all on the phone; ongoing ones stay.`, 'Dismiss all')) call('notif_dismiss_all') }}>Dismiss all</button>{/if}</div>
  {#if kinds.length > 1}<div class="seg kinds" role="group" aria-label="Show">{#each [['', 'All'], ...kinds.map((k) => [k, kindLabel(k)])] as [k, t]}<button class:on={only === k} aria-pressed={only === k} onclick={() => (only = k)}>{t}</button>{/each}</div>{/if}
  {#each shown as n (n.key)}
    {@const links = linksOf(n)}
    <article><Avatar name={n.app} />
      <div class="mid"><div class="row"><span class="dim">{n.app} · <span class="kind">{kindLabel(n.kind)}</span>{#if clears(n)} · {clears(n)}{/if}</span><span class="dim">{when(n.time)}</span></div>
        {#if links[0] && links[0].to !== 'phone'}<button class="link title" onclick={() => follow(links[0], n)}>{n.title}</button>{:else}<b>{n.title}</b>{/if}
        <div class="text">{#each linkify(n.text ?? '') as s}{#if s.url}<button class="link" onclick={() => { call('notif_used', { key: n.key }); call('open_url', { url: s.url }) }}>{s.url}</button>{:else}{s.text}{/if}{/each}</div>
        <div class="acts">{#if n.reply}<input bind:value={replies[n.key]} placeholder="Reply" aria-label="Reply" onkeydown={(e) => e.key === 'Enter' && reply(n)} /><button class="primary" onclick={() => reply(n)}>Reply</button>{/if}
          {#each links as l}<button onclick={() => follow(l, n)}>{l.label}</button>{/each}
          <button onclick={() => dismiss(n)}>Dismiss</button><button class="link more" onclick={() => like(n)}>Auto-dismiss like this…</button></div></div></article>
  {:else}<p class="dim">{app.status.via ? (only ? 'None of this kind right now.' : 'Nothing right now. Notifications on your phone appear here.') : 'Your phone is not connected.'}</p>{/each}
</div>
{#if shape}<div class="veil"><div class="dialog" role="dialog" aria-modal="true" aria-label="Auto-dismiss">
  <p><b>Auto-dismiss notifications like this one</b></p>
  <div class="radios">{#each [['both', `${kindLabel(shape.n.kind)} from ${shape.n.app}`], ['app', `Everything from ${shape.n.app}`], ['kind', `${kindLabel(shape.n.kind)} from any app`]] as [k, t]}<label><input type="radio" name="scope" checked={shape.scope === k} onchange={() => (shape.scope = k)} />{t}</label>{/each}</div>
  <label class="when">When<select bind:value={shape.after}>{#each AFTER as [m, t]}<option value={m}>{m < 0 ? 'Never (keep, even if another rule says otherwise)' : t}</option>{/each}</select></label>
  <p class="dim">Dismissing clears it on the phone too. Right away also skips the alert on this computer. Change rules any time in Settings, Notifications.</p>
  <div class="btns"><button onclick={() => (shape = null)}>Cancel</button><button class="primary" onclick={saveShape}>Save rule</button></div></div></div>{/if}
<style>
  .top { display: flex; justify-content: space-between; align-items: center; } .kinds { flex-wrap: wrap; justify-self: start; }
  article { display: flex; gap: 14px; background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 14px 16px; } .mid { flex: 1; min-width: 0; display: grid; gap: 4px; } .row { display: flex; justify-content: space-between; } .text { white-space: pre-wrap; overflow-wrap: anywhere; } .acts { display: flex; gap: 8px; margin-top: 6px; flex-wrap: wrap; align-items: center; }
  .title { font-weight: 700; text-align: left; justify-self: start; padding: 0; } .kind { font-weight: 500; } .more { font-size: 13px; color: var(--dim); }
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 7; } .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(460px, 90vw); display: grid; gap: 14px; } .dialog p { margin: 0; }
  .radios { display: grid; gap: 8px; } .radios label { display: flex; gap: 10px; align-items: center; } .radios input { width: auto; accent-color: var(--accent); } .when { display: grid; gap: 4px; color: var(--dim); font-size: 13.5px; } .when select { color: var(--ink); } .btns { display: flex; justify-content: flex-end; gap: 8px; }
</style>
