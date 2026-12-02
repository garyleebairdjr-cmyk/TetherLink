<script>
  import { app, say, confirm, openCalls, openChat } from './state.svelte.js'
  import { people, loadContacts, editContact, saveEdit, change, places, transfer } from './people.svelte.js'
  import { formatPhone, contactProblem, dialable } from './lib.js'
  import Icon from './Icon.svelte'
  import Picture from './Picture.svelte'
  // The details of people.selected, or the form for people.edit. `close` is set inside the pop-up card.
  let { close = null } = $props()
  let busy = $state(false), addTo = $state(''), form = $state()
  const c = $derived(people.list.find((x) => x.id === people.selected) ?? null)
  const e = $derived(people.edit)
  const problem = $derived(e ? contactProblem(e) : '')
  const canEdit = $derived(people.canEdit && app.status.via)
  const PT = [['mobile', 'Mobile'], ['home', 'Home'], ['work', 'Work'], ['main', 'Main'], ['other', 'Other'], ['custom', 'Custom']]
  const ET = [['home', 'Home'], ['work', 'Work'], ['other', 'Other'], ['custom', 'Custom']]
  const label = (v, types) => (v.type === 'custom' ? v.label || 'Other' : types.find((t) => t[0] === v.type)?.[1])
  $effect(() => { if (e) form?.querySelector('input')?.focus() })
  async function save() { if (problem) { say(problem); return } busy = true; await saveEdit(); busy = false }
  async function remove() {
    const sync = c.account && c.account !== 'This phone only' ? ` It is also removed from ${c.account} and your other devices.` : ''
    if (!(await confirm(`Delete ${c.name || 'this contact'} from your phone?${sync}`, 'Delete contact'))) return
    if ((await change('delete', { id: c.id, rev: c.rev })) !== undefined) { people.selected = 0; say('Deleted from your phone'); loadContacts(); close?.() }
  }
  async function star() {
    const own = (l) => l.filter((v) => !v.ro)
    await saveEdit({ id: c.id, rev: c.rev, first: c.first, last: c.last, company: c.company, starred: !c.starred, phones: own(c.phones), emails: own(c.emails) })
  }
  const go = (f) => () => { close?.(); f() }
  // Where this contact is saved, and where it could go.
  const where = $derived((c?.where ?? []).map((w) => w.label))
  const p = $derived(places())
  const inGoogle = $derived((c?.where ?? []).some((w) => w.type === 'com.google'))
  const inPhone = $derived((c?.where ?? []).some((w) => w.label === 'This phone only'))
  async function moveTo(to, move) {
    const gone = move && inGoogle && to.label === 'This phone only' ? ' It is deleted from Google, on every device and on the web.' : move ? ' It is removed from the phone’s own storage.' : ''
    const sync = to.type === 'com.google' ? ' It syncs to Google and your other devices.' : ''
    if (!(await confirm(`${move ? 'Move' : 'Copy'} ${c.name || 'this contact'} to ${to.label}${to.type === 'com.google' ? ` (${to.name})` : ''}?${gone}${sync}`, move ? 'Move' : 'Copy'))) return
    busy = true
    const id = await transfer(c, to, move)
    busy = false
    if (id !== undefined) { people.selected = id; say(move ? `Moved to ${to.label}` : `Copied to ${to.label}`); loadContacts() }
  }
  function keys(ev) { if (ev.ctrlKey && ev.key === 's' && people.edit) { ev.preventDefault(); save() } }
</script>
<svelte:window onkeydown={keys} />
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
        <div class="acts"><button type="button" onclick={() => { people.edit = null; if (!c) close?.() }}>Cancel</button><button class="primary" disabled={busy || !!problem || !canEdit}>{busy ? 'Saving…' : 'Save'}</button></div>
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
            <button class="icon" aria-label={'Call ' + p.value} title="Call" disabled={!dialable(p.value)} onclick={go(() => openCalls(p.value, c.name))}><Icon name="phone" /></button><button class="icon" aria-label={'Message ' + p.value} title="Message" onclick={go(() => openChat(p.value))}><Icon name="chat" /></button></dd></div>{/each}
          {#each c.emails as m}<div><dt>{label(m, ET)}</dt><dd><span>{m.value}</span></dd></div>{/each}</dl>
        <p class="dim">{c.editable ? `Saved in: ${where.join(' + ') || c.account}` : `From ${c.account || 'another app'}, which does not allow changes.`}</p>
        {#if c.editable && canEdit && ((inGoogle && !inPhone && p.phone) || (!inGoogle && p.google.length))}<div class="acts mid2">
          {#if inGoogle && !inPhone && p.phone}<button disabled={busy} onclick={() => moveTo(p.phone, false)}>Copy to phone</button><button disabled={busy} onclick={() => moveTo(p.phone, true)}>Move to phone</button>{/if}
          {#if !inGoogle && p.google.length}<button disabled={busy} onclick={() => moveTo(p.google[0], true)}>Move to Google</button>{/if}
        </div>{/if}
      </div>
    {:else if !people.loaded}<p class="dim">Loading contacts from your phone…</p>
    {:else}<p class="dim">This contact is no longer on your phone.</p>{/if}
<style>
  .card { width: min(560px, 100%); margin: 0 auto; background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 24px; display: grid; gap: 12px; } .card p { margin: 0; } .view { justify-items: center; text-align: center; } .acts { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; } .acts button { display: inline-flex; gap: 7px; align-items: center; } .mid2 { justify-content: center; } .warn { color: var(--warn); margin: 0; font-size: 14px; }
  dl { width: 100%; margin: 8px 0 0; text-align: left; } dl div { padding: 8px 0; border-top: 1px solid var(--line); } dt { font-size: 12.5px; color: var(--dim); } dd { margin: 0; display: flex; align-items: center; } dd span { flex: 1; overflow-wrap: anywhere; user-select: text; }
  form label { display: grid; gap: 4px; font-size: 13.5px; color: var(--dim); } form label :global(input), form select { color: var(--ink); } .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; } .val { display: flex; gap: 8px; align-items: center; } .val select { width: 110px; flex: none; } .lab { width: 110px; } .chk { display: flex !important; align-items: center; } .chk input { width: 18px; height: 18px; accent-color: var(--accent); } .to { background: var(--soft); border-radius: 12px; padding: 10px 12px; } .link { justify-self: start; }
</style>
