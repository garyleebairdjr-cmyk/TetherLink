<script>
  import { app, confirm } from './state.svelte.js'
  import { people, newContact, unsaved } from './people.svelte.js'
  import { findContacts, formatPhone } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import ContactPanel from './ContactPanel.svelte'
  import ImportPictures from './ImportPictures.svelte'
  let find = $state(''), importing = $state(false), limit = $state(300)
  const found = $derived(findContacts(people.list, find))
  const stars = $derived(find ? [] : found.filter((c) => c.starred))
  const c = $derived(people.list.find((x) => x.id === people.selected) ?? null)
  const e = $derived(people.edit)
  const canEdit = $derived(people.canEdit && app.status.via)
  const letter = (x) => { const l = (x.name[0] ?? '#').toUpperCase(); return /\p{L}/u.test(l) ? l : '#' }
  // Leaving a half-made edit asks first.
  async function pick(x) {
    if (unsaved() && !(await confirm('Discard the changes you have not saved?', 'Discard'))) return
    people.edit = null; people.selected = x.id
  }
</script>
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
    {#if e || c}<ContactPanel />
    {:else}<div class="blank"><Icon name="people" size={44} /><p>Choose a contact, or add a new one</p></div>{/if}
  </div>
</div>
{#if importing}<ImportPictures close={() => (importing = false)} />{/if}
<style>
  .wrap { flex: 1; min-width: 0; display: flex; min-height: 0; } .left { width: 320px; flex: none; border-right: 1px solid var(--line); background: var(--panel); display: flex; flex-direction: column; gap: 12px; padding: 20px 14px 0; min-height: 0; } .top { display: flex; justify-content: space-between; align-items: center; padding-left: 6px; } .top span { display: flex; } .rows { flex: 1; overflow-y: auto; margin: 0 -6px; padding-bottom: 12px; }
  .day { padding: 12px 10px 4px; font-size: 12px; font-weight: 600; color: var(--dim); } .person { display: flex; gap: 12px; align-items: center; width: 100%; padding: 8px 10px; border: 0; background: none; border-radius: 12px; text-align: left; content-visibility: auto; contain-intrinsic-size: auto 56px; } .person:hover { background: var(--soft); } .person.on { background: var(--accent-soft); } .mid { flex: 1; min-width: 0; display: grid; } .name { font-weight: 500; } .pad { padding: 0 10px; } .more { margin: 10px; } .warn { color: var(--warn); margin: 0; font-size: 14px; }
  .right { flex: 1; min-width: 0; overflow-y: auto; padding: 24px; display: flex; flex-direction: column; }
  .blank { margin: auto; display: grid; justify-items: center; color: var(--dim); }
</style>
