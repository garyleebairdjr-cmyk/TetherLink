<script>
  import { app, call, say, confirm } from './state.svelte.js'
  import { people, change, transfer, places, picturesOf, loadContacts } from './people.svelte.js'
  import { findDuplicates, toVCard, toCSV, placeOf, formatPhone } from './lib.js'
  import Avatar from './Avatar.svelte'
  // what: export | duplicates | transfer. `shown`: the contacts currently listed. `place`: the filter.
  let { what, shown, place, close } = $props()
  const canEdit = $derived(people.canEdit && app.status.via)

  // ---- export ----
  let format = $state('vcf'), scope = $state('all'), pics = $state(true), busy = $state(''), stop = false
  async function exportNow() {
    const list = scope === 'all' ? people.list : shown
    busy = 'Preparing…'
    const photos = format === 'vcf' && pics ? await picturesOf(list) : {}
    const day = new Date().toISOString().slice(0, 10)
    const path = await call('save_export', { name: `Contacts ${day}.${format}`, content: format === 'vcf' ? toVCard(list, photos) : toCSV(list) })
    busy = ''
    if (path) { close(); say(`${list.length} contacts saved to ${path}`, () => call('show_file', { path }), 'Show') }
  }

  // ---- duplicates ----
  const groups = $derived(what === 'duplicates' ? findDuplicates(people.list) : [])
  let skip = $state({}), done = $state(0)
  const chosen = $derived(groups.filter((_, i) => !skip[i]))
  async function mergeNow() {
    busy = 'merge'; done = 0; stop = false
    for (const g of chosen) {
      if (stop) break
      if ((await change('merge', { ids: g.map((c) => c.id), revs: g.map((c) => c.rev) })) === undefined) break
      done++
    }
    busy = ''; loadContacts()
    say(`${done} merged`); if (done === chosen.length) close()
  }

  // ---- copy or move many ----
  const p = $derived(places())
  const from = $derived(place)
  let to = $state(null), move = $state(false)
  const targets = $derived(from === 'google' ? (p.phone ? [p.phone] : []) : from === 'phone' ? p.google : [])
  $effect(() => { if (!to && targets.length) to = targets[0] })
  // Only contacts not already saved in the target, and that can be changed.
  const todo = $derived(to ? shown.filter((c) => c.editable && !(c.where ?? []).some((w) => w.type === to.type && w.name === to.name)) : [])
  async function transferNow() {
    const sync = to.type === 'com.google' ? ' They will sync to Google and your other devices.' : ''
    const gone = from === 'google' ? ' They are deleted from Google, so they disappear from Google on your other devices and on the web.' : ''
    if (!(await confirm(move ? `Move ${todo.length} contacts to ${to.label}?${gone}${sync}` : `Copy ${todo.length} contacts to ${to.label}?${sync}`, move ? 'Move' : 'Copy'))) return
    busy = 'transfer'; done = 0; stop = false
    for (const c of todo) {
      if (stop) break
      if ((await transfer(c, to, move)) === undefined) break
      done++
    }
    busy = ''; loadContacts()
    say(`${done} contacts ${move ? 'moved' : 'copied'}`); if (done === todo.length) close()
  }
  const label = (w) => (w ?? []).map((x) => x.label).join(' + ')
</script>
<div class="veil"><div class="dialog" role="dialog" tabindex="-1" aria-modal="true" aria-label={what}>
  {#if what === 'export'}
    <h2>Export contacts</h2>
    <fieldset><legend>Format</legend>
      <label><input type="radio" bind:group={format} value="vcf" /><span><b>vCard (.vcf)</b><small>Imports into Google Contacts, Outlook, Apple Contacts and phones.</small></span></label>
      <label><input type="radio" bind:group={format} value="csv" /><span><b>Spreadsheet (.csv)</b><small>Opens in LibreOffice Calc or Excel. No pictures.</small></span></label></fieldset>
    <fieldset><legend>Which</legend>
      <label><input type="radio" bind:group={scope} value="all" /><span><b>All {people.list.length} contacts</b></span></label>
      <label><input type="radio" bind:group={scope} value="shown" disabled={shown.length === people.list.length} /><span><b>Only the {shown.length} shown now</b><small>Uses the current search and filter.</small></span></label></fieldset>
    {#if format === 'vcf'}<label class="chk"><input type="checkbox" bind:checked={pics} /> Include pictures</label>{/if}
    <p class="dim">Saved to your Downloads folder, readable only by your user account. The file is not encrypted; keep it somewhere safe.</p>
    <div class="acts"><button onclick={close}>Cancel</button><button class="primary" disabled={!!busy || !people.list.length} onclick={exportNow}>{busy || 'Export'}</button></div>
  {:else if what === 'duplicates'}
    <h2>Possible duplicates</h2>
    <p class="dim">The same number or the same full name, saved as separate contacts. Merging shows them as one, as the phone’s own Merge does. Nothing is deleted; each part stays where it is saved.</p>
    <div class="list">{#each groups as g, i}<label class="grp"><input type="checkbox" checked={!skip[i]} onchange={(e) => (skip[i] = !e.target.checked)} />
      <span>{#each g as c (c.id)}<span class="who"><Avatar contact={c} name={c.name} size={28} /><span><b>{c.name || formatPhone(c.phones[0]?.value)}</b><small>{label(c.where)}{c.phones[0] ? ' · ' + formatPhone(c.phones[0].value) : ''}</small></span></span>{/each}</span></label>
    {:else}<p>{people.loaded ? 'No duplicates found.' : 'Loading contacts from your phone…'}</p>{/each}</div>
    <div class="acts">{#if busy}<span class="dim">Merged {done} of {chosen.length}…</span><button onclick={() => (stop = true)}>Stop</button>{:else}<button onclick={close}>Close</button>
      <button class="primary" disabled={!chosen.length || !canEdit} onclick={mergeNow}>Merge {chosen.length || ''}</button>{/if}</div>
    {#if !canEdit}<p class="warn">Allow Edit contacts in the phone app, and keep the phone connected, to merge.</p>{/if}
  {:else}
    <h2>{from === 'google' ? 'Google contacts to the phone' : 'Phone contacts to Google'}</h2>
    {#if !targets.length}<p>{from === 'google' ? 'This phone has no phone-only storage that Tether Link can save to.' : 'No Google account on the phone can be saved to.'}</p>
    {:else}
      {#if targets.length > 1}<label class="field">Google account<select bind:value={to}>{#each targets as t}<option value={t}>{t.name}</option>{/each}</select></label>{/if}
      <fieldset><legend>{todo.length} of the {shown.length} shown {todo.length === 1 ? 'is' : 'are'} not in {to?.label} yet</legend>
        <label><input type="radio" bind:group={move} value={false} /><span><b>Copy</b><small>{from === 'google' ? 'A phone-only copy, kept even without the Google account. The Google contact stays.' : 'Also in Google, so it is backed up and on your other devices.'}</small></span></label>
        <label><input type="radio" bind:group={move} value={true} /><span><b>Move</b><small>{from === 'google' ? 'Then deleted from Google, on every device and on the web.' : 'Then removed from the phone’s own storage, so it lives only in Google.'}</small></span></label></fieldset>
      <p class="dim">Pictures, addresses, notes and birthdays come along. Parts from apps such as WhatsApp are never changed.</p>
    {/if}
    <div class="acts">{#if busy}<span class="dim">{move ? 'Moved' : 'Copied'} {done} of {todo.length}…</span><button onclick={() => (stop = true)}>Stop</button>{:else}<button onclick={close}>Close</button>
      <button class="primary" disabled={!todo.length || !canEdit || !targets.length} onclick={transferNow}>{move ? 'Move' : 'Copy'} {todo.length || ''}</button>{/if}</div>
  {/if}
</div></div>
<style>
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 5; } .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(560px, 94vw); max-height: 90vh; display: flex; flex-direction: column; gap: 12px; } p { margin: 0; }
  fieldset { border: 1px solid var(--line); border-radius: 12px; display: grid; gap: 10px; padding: 10px 14px; } legend { color: var(--dim); font-size: 13.5px; } fieldset label { display: flex; gap: 10px; align-items: flex-start; } input[type='radio'], input[type='checkbox'] { width: auto; margin-top: 4px; accent-color: var(--accent); } fieldset span, .who > span { display: grid; } small { color: var(--dim); font-size: 13px; }
  .chk { display: flex; gap: 8px; align-items: center; } .field { display: grid; gap: 4px; color: var(--dim); font-size: 13.5px; } .warn { color: var(--warn); }
  .list { overflow-y: auto; min-height: 0; display: grid; gap: 8px; } .grp { display: flex; gap: 12px; align-items: flex-start; border: 1px solid var(--line); border-radius: 12px; padding: 10px 12px; } .grp > span { display: grid; gap: 6px; } .who { display: flex; gap: 10px; align-items: center; }
  .acts { display: flex; justify-content: flex-end; align-items: center; gap: 8px; }
</style>
