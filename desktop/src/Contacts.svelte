<script>
  import { app, say, confirm, openCalls, openChat } from './state.svelte.js'
  import { people, loadContacts, newContact, editContact, saveEdit, change, unsaved } from './people.svelte.js'
  import { findContacts, formatPhone, contactProblem, dialable } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Picture from './Picture.svelte'
  import ImportPictures from './ImportPictures.svelte'
  let find = $state(''), importing = $state(false), busy = $state(false), addTo = $state(''), limit = $state(300), form = $state()
  const found = $derived(findContacts(people.list, find))
  const stars = $derived(find ? [] : found.filter((c) => c.starred))
  const c = $derived(people.list.find((x) => x.id === people.selected) ?? null)
  const e = $derived(people.edit)
  const problem = $derived(e ? contactProblem(e) : '')
  const canEdit = $derived(people.canEdit && app.status.via)
  const letter = (x) => { const l = (x.name[0] ?? '#').toUpperCase(); return /\p{L}/u.test(l) ? l : '#' }
  const PT = [['mobile', 'Mobile'], ['home', 'Home'], ['work', 'Work'], ['main', 'Main'], ['other', 'Other'], ['custom', 'Custom']]
  const ET = [['home', 'Home'], ['work', 'Work'], ['other', 'Other'], ['custom', 'Custom']]
  const label = (v, types) => (v.type === 'custom' ? v.label || 'Other' : types.find((t) => t[0] === v.type)?.[1])
  $effect(() => { if (e) form?.querySelector('input')?.focus() })
  // Leaving a half-made edit asks first.
  async function pick(x) {
    if (unsaved() && !(await confirm('Discard the changes you have not saved?', 'Discard'))) return
    people.edit = null; people.selected = x.id
  }
  async function save() { if (problem) { say(problem); return } busy = true; await saveEdit(); busy = false }
  async function remove() {
    const sync = c.account && c.account !== 'This phone only' ? ` It is also removed from ${c.account} and your other devices.` : ''
    if (!(await confirm(`Delete ${c.name || 'this contact'} from your phone?${sync}`, 'Delete contact'))) return
    if ((await change('delete', { id: c.id, rev: c.rev })) !== undefined) { people.selected = 0; say('Deleted from your phone'); loadContacts() }
  }
  async function star() {
    const own = (l) => l.filter((v) => !v.ro)
    await saveEdit({ id: c.id, rev: c.rev, first: c.first, last: c.last, company: c.company, starred: !c.starred, phones: own(c.phones), emails: own(c.emails) })
  }
  function keys(ev) { if (ev.ctrlKey && ev.key === 's' && people.edit) { ev.preventDefault(); save() } }
</script>
<svelte:window onkeydown={keys} />
<div class="wrap">
  <div class="left">
    <div class="top"><h1>Contacts</h1><span><button class="icon" title="Import pictures" aria-label="Import pictures" disabled={!people.list.length} onclick={() => (importing = true)}><Icon name="clip" /></button><button class="icon" title="New contact" aria-label="New contact" disabled={!canEdit} onclick={() => newContact()}><Icon name="plus" /></button></span></div>
    <label class="search"><Icon name="search" size={18} /><input bind:value={find} placeholder="Search {people.list.length || ''} contacts" aria-label="Search contacts" /></label>
    {#if people.error}<p class="warn">{people.error}</p>{:else if people.loaded && !people.canEdit && app.status.via}<p class="warn">To make changes, allow Edit contacts in Tether Link on your phone.</p>{/if}
    <div class="rows">
      {#snippet row(x)}<button class="person" class:on={people.selected === x.id && !(e && !e.id)} onclick={() => pick(x)}><Avatar contact={x} name={x.name} /><span class="mid"><span class="cut name">{x.name || formatPhone(x.phones[0]?.value) || 'No name'}</span><span class="cut dim">{x.company || formatPhone(x.phones[0]?.value) || x.emails[0]?.value || ''}</span></span></button>{/snippet}
      {#if stars.length}<div class="day">Favorites</div>{#each stars as x (x.id)}{@render row(x)}{/each}{/if}
      {#each found.slice(0, limit) as x, i (x.id)}{#if i === 0 || letter(found[i - 1]) !== letter(x)}<div class="day">{letter(x)}</div>{/if}{@render row(x)}
      {:else}<p class="dim pad">{!app.status.via && !people.loaded ? 'Your phone is not connected.' : !people.loaded ? 'Loading from your phone…' : find ? 'No matches.' : people.error ? '' : 'No contacts yet.'}</p>{/each}
      {#if found.length > limit}<button class="more" onclick={() => (limit += 500)}>Show more ({found.length - limit})</button>{/if}
    </div>
  </div>
  <div class="right">
    {#if e}
      <form bind:this={form} class="card" onsubmit={(ev) => { ev.preventDefault(); save() }}>
        <h2>{e.id ? 'Edit contact' : 'New contact'}</h2>
        {#if !e.id && e.phones[0]?.value && people.list.length}<label class="to">Add this number to someone you already have
          <select bind:value={addTo} onchange={() => { const x = people.list.find((x) => x.id === +addTo); if (x) editContact(x, e.phones[0].value); addTo = '' }}><option value="">No, make a new contact</option>{#each people.list.filter((x) => x.editable) as x (x.id)}<option value={x.id}>{x.name || x.phones[0]?.value}</option>{/each}</select></label>{/if}
        <div class="two"><label>First name<input bind:value={e.first} maxlength="100" /></label><label>Last name<input bind:value={e.last} maxlength="100" /></label></div>
        <label>Company<input bind:value={e.company} maxlength="100" /></label>
        {#snippet values(list, types, what, mode)}
          {#each list as v, i}<div class="val"><input bind:value={v.value} maxlength="100" inputmode={mode} placeholder={what} aria-label={what} />
            <select bind:value={v.type} aria-label={what + ' type'}>{#each types as [k, t]}<option value={k}>{t}</option>{/each}</select>
            {#if v.type === 'custom'}<input class="lab" bind:value={v.label} maxlength="60" placeholder="Label" aria-label="Label" />{/if}
            <button type="button" class="icon" aria-label={'Remove ' + what.toLowerCase()} onclick={() => list.splice(i, 1)}><Icon name="x" size={18} /></button></div>{/each}
          <button type="button" class="link" onclick={() => list.push({ ids: [], value: '', type: types[0][0], label: '' })}>Add {what.toLowerCase()}</button>{/snippet}
        <b>Phone numbers</b>{@render values(e.phones, PT, 'Phone number', 'tel')}
        <b>E-mail</b>{@render values(e.emails, ET, 'E-mail address', 'email')}
        <label class="chk"><input type="checkbox" bind:checked={e.starred} /> Favorite</label>
        {#if !e.id && people.accounts.length}<label>Save to<select bind:value={e.account}>{#each people.accounts as a, i}<option value={i}>{a.label}{a.name && a.label !== 'This phone only' ? ` (${a.name})` : ''}</option>{/each}</select></label>{/if}
        {#if problem}<p class="dim">{problem}</p>{/if}
        <div class="acts"><button type="button" onclick={() => (people.edit = null)}>Cancel</button><button class="primary" disabled={busy || !!problem || !canEdit}>{busy ? 'Saving…' : 'Save'}</button></div>
        {#if !canEdit}<p class="warn">{app.status.via ? 'Allow Edit contacts in the phone app to save.' : 'Your phone is not connected.'}</p>{/if}
      </form>
    {:else if c}
      <div class="card view">
        {#key c.id}<Picture contact={c} />{/key}
        <h2>{c.name || formatPhone(c.phones[0]?.value) || 'No name'}</h2>
        {#if c.company}<p class="dim">{c.company}</p>{/if}
        <div class="acts mid2">
          <button class="primary" disabled={!canEdit || !c.editable} onclick={() => editContact(c)}><Icon name="edit" size={17} /> Edit</button>
          <button disabled={!canEdit || !c.editable} aria-pressed={c.starred} onclick={star}><Icon name="star" size={17} /> {c.starred ? 'Remove favorite' : 'Favorite'}</button>
          <button class="danger" disabled={!canEdit || !c.editable} onclick={remove}>Delete</button></div>
        <dl>{#each c.phones as p}<div><dt>{label(p, PT)}{p.ro ? ' · from another app' : ''}</dt><dd><span>{formatPhone(p.value)}</span>
            <button class="icon" aria-label={'Call ' + p.value} title="Call" disabled={!dialable(p.value)} onclick={() => openCalls(p.value, c.name)}><Icon name="phone" /></button><button class="icon" aria-label={'Message ' + p.value} title="Message" onclick={() => openChat(p.value)}><Icon name="chat" /></button></dd></div>{/each}
          {#each c.emails as m}<div><dt>{label(m, ET)}</dt><dd><span>{m.value}</span></dd></div>{/each}</dl>
        <p class="dim">{c.editable ? `Saved in: ${c.account}` : `From ${c.account || 'another app'}, which does not allow changes.`}</p>
      </div>
    {:else}<div class="blank"><Icon name="people" size={44} /><p>Choose a contact, or add a new one</p></div>{/if}
  </div>
</div>
{#if importing}<ImportPictures close={() => (importing = false)} />{/if}
<style>
  .wrap { flex: 1; min-width: 0; display: flex; min-height: 0; } .left { width: 320px; flex: none; border-right: 1px solid var(--line); background: var(--panel); display: flex; flex-direction: column; gap: 12px; padding: 20px 14px 0; min-height: 0; } .top { display: flex; justify-content: space-between; align-items: center; padding-left: 6px; } .top span { display: flex; } .rows { flex: 1; overflow-y: auto; margin: 0 -6px; padding-bottom: 12px; }
  .day { padding: 12px 10px 4px; font-size: 12px; font-weight: 600; color: var(--dim); } .person { display: flex; gap: 12px; align-items: center; width: 100%; padding: 8px 10px; border: 0; background: none; border-radius: 12px; text-align: left; content-visibility: auto; contain-intrinsic-size: auto 56px; } .person:hover { background: var(--soft); } .person.on { background: var(--accent-soft); } .mid { flex: 1; min-width: 0; display: grid; } .name { font-weight: 500; } .pad { padding: 0 10px; } .more { margin: 10px; } .warn { color: var(--warn); margin: 0; font-size: 14px; }
  .right { flex: 1; min-width: 0; overflow-y: auto; padding: 24px; display: flex; flex-direction: column; } .card { width: min(560px, 100%); margin: 0 auto; background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 24px; display: grid; gap: 12px; } .card p { margin: 0; } .view { justify-items: center; text-align: center; } .acts { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; } .acts button { display: inline-flex; gap: 7px; align-items: center; } .mid2 { justify-content: center; }
  dl { width: 100%; margin: 8px 0 0; text-align: left; } dl div { padding: 8px 0; border-top: 1px solid var(--line); } dt { font-size: 12.5px; color: var(--dim); } dd { margin: 0; display: flex; align-items: center; } dd span { flex: 1; overflow-wrap: anywhere; user-select: text; }
  form label { display: grid; gap: 4px; font-size: 13.5px; color: var(--dim); } form label :global(input), form select { color: var(--ink); } .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; } .val { display: flex; gap: 8px; align-items: center; } .val select { width: 110px; flex: none; } .lab { width: 110px; } .chk { display: flex !important; align-items: center; } .chk input { width: 18px; height: 18px; accent-color: var(--accent); } .to { background: var(--soft); border-radius: 12px; padding: 10px 12px; } .link { justify-self: start; } .blank { margin: auto; display: grid; justify-items: center; color: var(--dim); }
</style>
