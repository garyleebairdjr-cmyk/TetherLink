<script>
  import { app, say } from './state.svelte.js'
  import { people, peopleIndex, openPicture, crop, setPicture, loadContacts } from './people.svelte.js'
  import { matchPicture } from './lib.js'
  let { close } = $props()
  let rows = $state.raw([]), where = $state(people.canEdit && app.status.via ? 'phone' : 'computer'), done = $state(-1), pick = $state()
  const ready = $derived(rows.filter((r) => r.on && r.id))
  const syncs = $derived([...new Set(people.accounts.map((a) => a.label).filter((l) => l !== 'This phone only'))].join(', '))
  const sorted = $derived([...people.list].sort((a, b) => a.name.localeCompare(b.name)))
  async function add(files) {
    const out = []
    for (const f of [...files].slice(0, 300)) {
      try { const img = await openPicture(f); const c = matchPicture(f.name, peopleIndex()); out.push({ name: f.name, file: f, thumb: 'data:image/jpeg;base64,' + crop(img, {}, 80), id: c?.id ?? 0, on: !!c }) } catch { out.push({ name: f.name, bad: true }) }
    }
    rows = [...rows, ...out]
  }
  const set = (i, v) => (rows = rows.map((r, k) => (k === i ? { ...r, ...v } : r)))
  async function run() {
    let good = 0
    const todo = ready
    for (let i = 0; i < todo.length; i++) {
      done = i
      const c = people.list.find((c) => c.id === todo[i].id)
      if (c && (await setPicture(c, crop(await openPicture(todo[i].file)), where, false))) good++
      else break
    }
    done = -1
    loadContacts()
    say(good === todo.length ? `${good} picture${good === 1 ? '' : 's'} saved` : `${good} of ${todo.length} saved, then stopped. The message above says why.`)
    if (good === todo.length) close(); else rows = rows.filter((r) => !todo.slice(0, good).includes(r))
  }
</script>
<div class="veil"><div class="dialog" role="dialog" tabindex="-1" aria-modal="true" aria-label="Import pictures" ondragover={(e) => e.preventDefault()} ondrop={(e) => { e.preventDefault(); add(e.dataTransfer.files) }}>
  <h2>Import pictures</h2>
  <p class="dim">Choose several pictures at once. A file named after a contact or number, such as “Ana Lopez.jpg” or “5550100123.png”, is matched for you. Pick the person for the rest.</p>
  <div><button onclick={() => pick.click()}>Choose pictures…</button><input type="file" accept="image/*" multiple hidden bind:this={pick} onchange={(e) => { add(e.target.files); e.target.value = '' }} /></div>
  {#if rows.length}<div class="rows">{#each rows as r, i}<div class="r">{#if r.bad}<span class="t"></span><span class="cut">{r.name}</span><span class="warn">Could not be opened</span>{:else}
    <img class="t" src={r.thumb} alt="" /><span class="cut">{r.name}</span>
    <select value={r.id} aria-label={'Contact for ' + r.name} onchange={(e) => set(i, { id: +e.target.value, on: +e.target.value > 0 })}><option value={0}>Choose contact…</option>{#each sorted as c (c.id)}<option value={c.id}>{c.name || c.phones[0]?.value}</option>{/each}</select>
    <input type="checkbox" checked={r.on} disabled={!r.id} aria-label={'Import ' + r.name} onchange={(e) => set(i, { on: e.target.checked })} />{/if}</div>{/each}</div>
    <div class="seg" role="group"><button class:on={where === 'phone'} disabled={!people.canEdit || !app.status.via} aria-pressed={where === 'phone'} onclick={() => (where = 'phone')}>Save on phone</button><button class:on={where === 'computer'} aria-pressed={where === 'computer'} onclick={() => (where = 'computer')}>Only this computer</button></div>
    <p class="dim">{where === 'phone' ? `Replaces the picture each person has now.${syncs ? ` Contacts in an online account sync there (${syncs}).` : ''}` : 'Not sent to your phone or anywhere else.'}</p>{/if}
  <div class="acts"><button disabled={done >= 0} onclick={close}>Cancel</button><button class="primary" disabled={!ready.length || done >= 0} onclick={run}>{done >= 0 ? `Saving ${done + 1} of ${ready.length}…` : `Save ${ready.length} picture${ready.length === 1 ? '' : 's'}`}</button></div>
</div></div>
<style>
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 5; } .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(640px, 94vw); max-height: 90vh; display: flex; flex-direction: column; gap: 12px; } p { margin: 0; } .rows { overflow-y: auto; min-height: 0; display: grid; gap: 6px; } .r { display: grid; grid-template-columns: 40px 1fr 200px 24px; gap: 10px; align-items: center; } .t { width: 40px; height: 40px; border-radius: 50%; object-fit: cover; } input[type='checkbox'] { width: 18px; height: 18px; accent-color: var(--accent); } .acts { display: flex; justify-content: flex-end; gap: 8px; } .warn { color: var(--warn); }
</style>
