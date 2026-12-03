<script>
  import { app, dial, act, idle, btCallsOff } from './state.svelte.js'
  import BtCalls from './BtCalls.svelte'
  import { dialable, findPeople, callKind, formatPhone, clock, dayLabel } from './lib.js'
  import { people, byNumber, newContact } from './people.svelte.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Answer from './Answer.svelte'
  import Meter from './Meter.svelte'
  let tab = $state('recent'), find = $state(''), pad = $state(false), typed = $state(''), box = $state()
  const K = app.calls
  const book = $derived(people.list.flatMap((c) => c.phones.map((p) => ({ name: c.name, number: p.value, label: p.type === 'custom' ? p.label : p.type[0].toUpperCase() + p.type.slice(1) }))))
  const c = $derived(app.status.call ?? {})
  const inCall = $derived(c.state === 'active')
  const ringing = $derived(c.state === 'ringing')
  const onPc = $derived(c.ctl?.route === 'bluetooth' && !!c.ctl?.btAddr && app.btAddr && c.ctl.btAddr.toUpperCase() === app.btAddr.toUpperCase())
  const source = $derived(tab === 'recent' ? K.recent : tab === 'missed' ? K.recent.filter((r) => r.type === 'missed') : book)
  const rows = $derived(findPeople(source, find))
  const ok = $derived(dialable(K.number) && app.status.via && !K.dialing && idle())
  const match = $derived(K.name || (dialable(K.number)?.length >= 7 ? byNumber(K.number)?.name : '') || '')
  const keys = [['1', ''], ['2', 'ABC'], ['3', 'DEF'], ['4', 'GHI'], ['5', 'JKL'], ['6', 'MNO'], ['7', 'PQRS'], ['8', 'TUV'], ['9', 'WXYZ'], ['*', ''], ['0', '+'], ['#', '']]
  const arrow = { incoming: 'in', outgoing: 'out', missed: 'missed', declined: 'x', blocked: 'block' }
  $effect(() => { if (!inCall) { pad = false; typed = '' } })
  // Where the call's audio is now, and the switches to the other places.
  const route = $derived(onPc ? 'computer' : c.speaker ? 'speaker' : 'phone')
  const ROUTES = [['computer', 'Computer', 'laptop'], ['phone', 'Phone', 'phone'], ['speaker', 'Phone speaker', 'speaker']]
  const routeWhy = (k) => k === 'computer' ? (!c.ctl ? 'Needs the in-call setup on the phone' : app.btCalls === false ? 'Bluetooth calls are off on the phone' : app.btCalls === null ? 'Not available on this system yet' : '')
    : k === 'phone' && !c.ctl && !c.speaker ? 'Needs the in-call setup on the phone' : ''
  function moveTo(k) {
    if (k === route) return
    if (k === 'computer') act('audio.computer')
    else if (k === 'speaker') act('speaker.on')
    else act(c.ctl ? 'audio.phone' : 'speaker.off')
  }
  function pick(r) { K.number = r.number; K.name = r.name; box?.focus() }
  function add(d) { K.number += d; K.name = '' }
  function tone(d) { typed = (typed + d).slice(-24); act('tone.' + d) }
  let timer, long = false
  function down(d) { long = false; clearTimeout(timer); if (d === '0') timer = setTimeout(() => { long = true; add('+') }, 500) }
  function tap(d) { clearTimeout(timer); if (long) long = false; else add(d) }
</script>
<div class="calls">
  <div class="left">
    <h1>Calls</h1>
    {#if btCallsOff()}<BtCalls />{/if}
    <label class="search"><Icon name="search" size={18} /><input bind:value={find} placeholder="Search name or number" aria-label="Search calls and contacts" /></label>
    <div class="seg" role="group">{#each [['recent', 'Recent'], ['missed', 'Missed'], ['contacts', 'Contacts']] as [k, t]}<button class:on={tab === k} aria-pressed={tab === k} onclick={() => (tab = k)}>{t}</button>{/each}</div>
    {#if tab === 'contacts' ? people.error : K.note}<p class="note">{tab === 'contacts' ? people.error : K.note}</p>{/if}
    <div class="rows">
      {#each rows as r, i (tab + i)}
        {#if tab !== 'contacts' && (i === 0 || dayLabel(rows[i - 1].date) !== dayLabel(r.date))}<div class="day">{dayLabel(r.date)}</div>{/if}
        {#if tab === 'contacts' && (i === 0 || (rows[i - 1].name[0] ?? '').toUpperCase() !== (r.name[0] ?? '').toUpperCase())}<div class="day">{(r.name[0] ?? '#').toUpperCase()}</div>{/if}
        <button class="person" class:on={r.number && r.number === K.number} disabled={!dialable(r.number)} onclick={() => pick(r)}>
          <Avatar name={r.name} number={r.number} />
          <span class="mid"><span class="name" class:miss={r.type === 'missed'}>{r.name || formatPhone(r.number) || 'Private number'}</span>
            <span class="sub">{#if r.type}<Icon name={arrow[r.type] ?? 'phone'} size={14} /> {callKind(r)}{:else}{r.label} · {formatPhone(r.number)}{/if}</span></span>
          {#if r.date}<span class="sub">{new Date(r.date).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}</span>{/if}
        </button>
      {:else}<p class="empty">{!app.status.via ? 'Your phone is not connected.' : !(tab === 'contacts' ? people.loaded : K.loaded) ? 'Loading from your phone…' : find ? 'No matches.' : K.note ? '' : tab === 'contacts' ? 'No contacts with a phone number.' : tab === 'missed' ? 'No missed calls.' : 'No recent calls.'}</p>{/each}
    </div>
  </div>
  <div class="right">
    {#if ringing}
      <Avatar name={c.name} number={c.number} size={96} card />
      <h2>{c.name || formatPhone(c.number) || 'Unknown number'}</h2>
      <p class="sub">{c.name ? formatPhone(c.number) : ''}</p>
      <p class="timer">Incoming call</p>
      <Answer {c} big />
      <button class="text" onclick={() => act('mute')}>Silence ringing</button>
    {:else if inCall}
      <Avatar name={c.name} number={c.number} size={96} card />
      <h2>{c.name || formatPhone(c.number) || 'Unknown number'}</h2>
      <p class="sub">{c.name ? formatPhone(c.number) : ''}</p>
      <p class="timer">{c.ctl?.phase === 'dialing' ? 'Calling…' : c.ctl?.phase === 'held' ? 'On hold' : c.ctl?.since > 0 ? clock(app.now - c.ctl.since) : 'On your phone'}</p>
      {#if pad && c.ctl}
        <div class="display small">{typed || ' '}</div>
        <div class="keys">{#each keys as [d, l]}<button class="key" onclick={() => tone(d)} aria-label={'Tone ' + d}><b>{d}</b><small>{l === '+' ? '' : l}</small></button>{/each}</div>
      {:else}
        <div class="tools">
          <button class:on={c.ctl?.muted} aria-pressed={!!c.ctl?.muted} disabled={!c.ctl} onclick={() => act(c.ctl.muted ? 'mic.on' : 'mic.off')}><i><Icon name={c.ctl?.muted ? 'micoff' : 'mic'} size={24} /></i>Mute</button>
          <button disabled={!c.ctl} onclick={() => (pad = true)}><i><Icon name="keypad" size={24} /></i>Keypad</button>
          <button class:on={c.ctl?.phase === 'held'} aria-pressed={c.ctl?.phase === 'held'} disabled={!c.ctl?.canHold} onclick={() => act(c.ctl.phase === 'held' ? 'hold.off' : 'hold.on')}><i><Icon name="pause" size={24} /></i>Hold</button>
        </div>
        <div class="seg route" role="radiogroup" aria-label="Call audio">{#each ROUTES as [k, t, ic]}
          <button role="radio" class:on={route === k} aria-checked={route === k} disabled={!!routeWhy(k)} title={routeWhy(k)} onclick={() => moveTo(k)}><Icon name={ic} size={16} /> {t}</button>{/each}</div>
        {#if onPc}<p class="sub">Talking through this computer{app.settings?.config.noise_suppression ? ', with noise suppression' : ''}.</p><Meter />{/if}
        {#if !c.ctl}<p class="sub">Mute, keypad and hold need the one-time in-call setup on the phone.</p>{/if}
      {/if}
      <div class="foot">{#if pad}<button class="text" onclick={() => (pad = false)}>Hide keypad</button>{/if}
        <button class="round end" aria-label="Hang up" onclick={() => act('decline')}><span class="down"><Icon name="phone" size={28} /></span></button></div>
    {:else}
      <form onsubmit={(e) => { e.preventDefault(); dial() }}>
        <input class="display" bind:this={box} value={K.number} oninput={(e) => { K.number = e.target.value; K.name = '' }} onblur={() => { if (dialable(K.number)) K.number = formatPhone(dialable(K.number)) }} placeholder="Enter a number" inputmode="tel" aria-label="Number to call" />
        <div class="match">{#if match}{match}{:else if dialable(K.number)?.length >= 7 && people.loaded && people.canEdit}<button type="button" class="link" onclick={() => newContact(dialable(K.number))}>Add to contacts</button>{/if}</div>
        <div class="keys">{#each keys as [d, l]}
          <button type="button" class="key" disabled={d === '*' || d === '#'} title={d === '*' || d === '#' ? 'Available during a call' : d === '0' ? 'Hold for +' : undefined}
            onpointerdown={() => down(d)} onpointerleave={() => clearTimeout(timer)} onclick={() => tap(d)} aria-label={d}><b>{d}</b><small>{l}</small></button>{/each}</div>
        <div class="foot">
          <span></span>
          <button class="round go" disabled={!ok} aria-label="Call">{#if K.dialing}…{:else}<Icon name="phone" size={28} />{/if}</button>
          <button type="button" class="text" aria-label="Delete last digit" disabled={!K.number} onclick={() => { K.number = K.number.replace(/\D?.$/, ''); K.name = '' }}><Icon name="back" size={24} /></button>
        </div>
      </form>
      <p class="sub hint">{!app.status.via ? 'Your phone is not connected.' : c.state === 'ringing' ? 'Your phone is ringing.' : 'Your phone makes the call, and you talk on the phone.'}</p>
    {/if}
  </div>
</div>
<style>
  .calls { flex: 1; min-width: 0; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 360px; grid-template-rows: minmax(0, 1fr); }
  .left { display: flex; flex-direction: column; gap: 12px; padding: 20px 20px 0; min-height: 0; } .rows { flex: 1; overflow-y: auto; margin: 0 -10px; padding-bottom: 16px; }
  .day { padding: 12px 10px 4px; font-size: 12px; font-weight: 600; color: var(--dim); }
  .person { display: flex; gap: 12px; align-items: center; width: 100%; padding: 8px 10px; border: 0; background: none; border-radius: 10px; text-align: left; } .person:hover:enabled { background: var(--soft); } .person.on { background: var(--accent-soft); }
  .mid { flex: 1; min-width: 0; } .name { display: block; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .miss { color: var(--end); }
  .sub { color: var(--dim); font-size: 13px; display: inline-flex; gap: 5px; align-items: center; } .note { color: var(--warn); margin: 0; } .empty { color: var(--dim); padding: 0 10px; }
  .right { background: var(--panel); border-left: 1px solid var(--line); overflow-y: auto; padding: 24px 30px; display: flex; flex-direction: column; align-items: center; justify-content: safe center; gap: 8px; text-align: center; } .right h2 { margin: 8px 0 0; overflow-wrap: anywhere; } .right p { margin: 0; } form { width: 100%; display: grid; justify-items: center; gap: 8px; }
  .display { border: 0; background: none; text-align: center; font-size: 28px; font-weight: 300; padding: 4px 0; font-variant-numeric: tabular-nums; } .display.small { font-size: 22px; min-height: 36px; } .match { min-height: 22px; color: var(--accent); font-weight: 500; }
  .keys { display: grid; grid-template-columns: repeat(3, 72px); gap: 12px 20px; justify-content: center; } .key { width: 72px; height: 72px; padding: 0; border: 0; border-radius: 50%; background: var(--soft); display: grid; align-content: center; justify-items: center; line-height: 1.1; } .key b { font-size: 26px; font-weight: 400; } .key small { font-size: 10px; letter-spacing: 1.5px; color: var(--dim); min-height: 11px; } .key:hover:enabled { background: var(--accent-soft); } .key:active:enabled { background: var(--accent); color: var(--on-accent); } .key:active small { color: inherit; }
  .foot { display: grid; grid-template-columns: repeat(3, 72px); gap: 20px; align-items: center; justify-items: center; margin-top: 12px; } .foot .round { grid-column: 2; } .foot .text:first-child { grid-column: 1; grid-row: 1; font-size: 12px; } .round { width: 68px; height: 68px; border: 0; border-radius: 50%; display: grid; place-items: center; padding: 0; color: #fff; } .go { background: var(--go); } .end { background: var(--end); } .down { display: grid; transform: rotate(135deg); } .text { border: 0; background: none; color: var(--dim); padding: 8px; }
  .timer { font-size: 18px; font-variant-numeric: tabular-nums; } .route { margin: 4px 0; align-self: center; } .route button { display: inline-flex; gap: 6px; align-items: center; } .route button:disabled { opacity: .45; }
  .tools { display: grid; grid-template-columns: repeat(3, 88px); gap: 18px; margin: 18px 0 6px; } .tools button { border: 0; background: none; padding: 0; display: grid; justify-items: center; gap: 6px; font-size: 13px; } .tools i { width: 64px; height: 64px; border-radius: 50%; background: var(--soft); display: grid; place-items: center; } .tools .on i { background: var(--accent); color: var(--on-accent); } .hint { margin-top: 10px !important; justify-content: center; }
</style>
