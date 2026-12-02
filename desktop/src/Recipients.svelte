<script>
  import { people } from './people.svelte.js'
  import { suggest, formatPhone, findContacts, dialable, numberKey } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  // chosen: [{ name, number }]
  let { chosen = $bindable([]), done } = $props()
  let text = $state(''), at = $state(0), picking = $state(false), find = $state(''), ticked = $state({}), box = $state()
  const list = $derived(suggest(people.list, text, chosen))
  const pool = $derived(findContacts(people.list.filter((c) => c.phones.some((p) => dialable(p.value))), find))
  $effect(() => { text; at = 0 })
  export const focus = () => box?.focus()
  function add(s) { if (!chosen.some((c) => numberKey(c.number) === numberKey(s.number))) chosen = [...chosen, { name: s.name, number: s.number }]; text = ''; box?.focus() }
  function keys(e) {
    if (e.key === 'ArrowDown' && list.length) { e.preventDefault(); at = (at + 1) % list.length }
    else if (e.key === 'ArrowUp' && list.length) { e.preventDefault(); at = (at - 1 + list.length) % list.length }
    else if ((e.key === 'Enter' || e.key === ',' || e.key === 'Tab') && text.trim()) { if (list[at]) { e.preventDefault(); add(list[at]) } else if (e.key !== 'Tab') e.preventDefault() }
    else if (e.key === 'Enter' && !text && chosen.length) { e.preventDefault(); done?.() }
    else if (e.key === 'Backspace' && !text && chosen.length) chosen = chosen.slice(0, -1)
  }
  const key = (c, p) => `${c.id}:${p.value}`
  function openPicker() { ticked = {}; for (const c of chosen) ticked[c.number] = c; find = ''; picking = true }
  function toggle(c, p) { const k = p.value; if (ticked[k]) delete ticked[k]; else ticked[k] = { name: c.name, number: p.value }; ticked = { ...ticked } }
  function apply() {
    const keep = chosen.filter((c) => !people.list.some((x) => x.phones.some((p) => numberKey(p.value) === numberKey(c.number))) && !ticked[c.number])
    chosen = [...keep, ...Object.values(ticked)]
    picking = false; box?.focus()
  }
</script>
<div class="to">
  <span class="lab">To</span>
  {#each chosen as c, i (c.number)}<span class="chip"><Avatar name={c.name} number={c.number} size={22} card />{c.name || formatPhone(c.number)}<button aria-label={'Remove ' + (c.name || c.number)} onclick={() => (chosen = chosen.filter((_, k) => k !== i))}><Icon name="x" size={14} /></button></span>{/each}
  <input bind:this={box} bind:value={text} onkeydown={keys} placeholder={chosen.length ? 'Add another' : 'Name or phone number'} aria-label="Add recipient" aria-autocomplete="list" aria-expanded={list.length > 0} />
  <button class="icon" title="Choose from contacts" aria-label="Choose from contacts" onclick={openPicker}><Icon name="people" /></button>
  {#if list.length}<div class="menu" role="listbox">{#each list as s, i}<button role="option" aria-selected={i === at} class:on={i === at} onmousedown={(e) => { e.preventDefault(); add(s) }}>
    <Avatar name={s.name} number={s.number} size={30} /><span><b>{s.name || formatPhone(s.number)}</b><small>{s.id ? `${formatPhone(s.number)} · ${s.label}` : 'Send to this number'}</small></span></button>{/each}</div>
  {:else if text.trim() && !dialable(text)}<div class="menu"><p class="dim">No contact or number matches.</p></div>{/if}
</div>
{#if picking}<div class="veil"><div class="dialog" role="dialog" tabindex="-1" aria-modal="true" aria-label="Choose people">
  <h2>Choose people</h2>
  <label class="search"><Icon name="search" size={18} /><input bind:value={find} placeholder="Search contacts" aria-label="Search contacts" /></label>
  <div class="pick">{#each pool.slice(0, 400) as c (c.id)}{#each c.phones.filter((p) => dialable(p.value)) as p (key(c, p))}
    <label class="row"><input type="checkbox" checked={!!ticked[p.value]} onchange={() => toggle(c, p)} /><Avatar contact={c} name={c.name} size={32} /><span><b>{c.name || formatPhone(p.value)}</b><small>{formatPhone(p.value)} · {p.type === 'custom' ? p.label : p.type}</small></span></label>{/each}
  {:else}<p class="dim">{people.loaded ? 'No matches.' : 'Loading contacts from your phone…'}</p>{/each}</div>
  <div class="acts"><span class="dim">{Object.keys(ticked).length} chosen{Object.keys(ticked).length > 1 ? ' · a group text' : ''}</span><span class="gap"></span><button onclick={() => (picking = false)}>Cancel</button><button class="primary" onclick={apply}>Done</button></div>
</div></div>{/if}
<style>
  .to { position: relative; flex: 1; display: flex; flex-wrap: wrap; gap: 6px; align-items: center; min-width: 0; } .lab { color: var(--dim); margin-right: 4px; }
  .to input { flex: 1; min-width: 160px; border: 0; background: none; padding: 6px 2px; outline: none; }
  .chip { display: inline-flex; align-items: center; gap: 6px; background: var(--accent-soft); border-radius: 99px; padding: 2px 4px 2px 3px; font-size: 14px; } .chip button { border: 0; background: none; padding: 2px; display: grid; color: var(--dim); }
  .menu { position: absolute; top: 100%; left: 0; right: 0; z-index: 4; margin-top: 6px; background: var(--panel); border: 1px solid var(--line); border-radius: 12px; box-shadow: 0 10px 30px #0003; padding: 6px; display: grid; max-height: 340px; overflow-y: auto; } .menu p { margin: 8px; }
  .menu button { display: flex; gap: 10px; align-items: center; border: 0; background: none; text-align: left; padding: 7px 8px; border-radius: 8px; } .menu .on, .menu button:hover { background: var(--accent-soft); }
  span:has(> b) { display: grid; min-width: 0; } small { color: var(--dim); font-size: 12.5px; }
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 6; } .dialog { background: var(--panel); border-radius: 16px; padding: 20px; width: min(460px, 94vw); height: min(640px, 88vh); display: flex; flex-direction: column; gap: 12px; }
  .pick { flex: 1; overflow-y: auto; display: grid; align-content: start; gap: 2px; margin: 0 -6px; } .row { display: flex; gap: 12px; align-items: center; padding: 6px; border-radius: 10px; cursor: pointer; } .row:hover { background: var(--soft); } .row input { width: 18px; height: 18px; accent-color: var(--accent); flex: none; }
  .acts { display: flex; gap: 8px; align-items: center; } .gap { flex: 1; }
</style>
