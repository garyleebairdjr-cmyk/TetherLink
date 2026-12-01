<script>
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { onMount, tick } from 'svelte'
  import { linkify, sendModes, when, speakerButton, dialable, findPeople, callKind } from './lib.js'

  let status = $state({ peer: null, via: null, routes: [], notifs: [], call: {} })
  let threads = $state([])
  let current = $state(null)
  let msgs = $state([])
  let problems = $state([])
  let limit = $state(100)
  let atEnd = $state(false)
  let draft = $state('')
  let chosen = $state(null)
  let search = $state('')
  let view = $state('chats')
  let pairing = $state(null)
  let code = $state(null)
  let toast = $state('')
  let images = $state({})
  let replies = $state({})
  let newTo = $state('')
  let recent = $state([])
  let people = $state([])
  let callsNote = $state('')
  let callsLoaded = $state(false)
  let callTab = $state('recent')
  let callFind = $state('')
  let number = $state('')
  let pickedName = $state('')
  let dialing = $state(false)
  let list, box, find, dialBox

  const shown = $derived(threads.filter((t) => (t.title + t.snippet).toLowerCase().includes(search.toLowerCase())))
  const modes = $derived(view === 'new' ? [{ mode: 'sms', label: 'Send as SMS', note: 'Carrier rates may apply.' }] : sendModes(current, status.routes))
  const mode = $derived(modes.find((m) => m.mode === chosen) ?? modes[0])
  const speaker = $derived(speakerButton(status.call))
  const callRows = $derived(findPeople(callTab === 'recent' ? recent : people, callFind))
  const canDial = $derived(dialable(number) && status.via && !dialing && (status.call?.state ?? 'idle') === 'idle')
  const ringing = $derived(status.call?.state === 'ringing' || status.call?.state === 'active')

  const call = (c, a) => invoke(c, a).catch((e) => say(String(e)))
  let sayTimer
  function say(t) { toast = t; clearTimeout(sayTimer); sayTimer = setTimeout(() => (toast = ''), 6000) }

  async function refresh() { status = (await call('status')) ?? status }
  async function loadThreads() {
    threads = (await call('threads')) ?? []
    if (current) current = threads.find((t) => t.id === current.id) ?? null
  }
  async function loadMsgs(stick = false) {
    if (!current) { msgs = []; return }
    const id = current.id
    const bottom = list ? list.scrollHeight - list.scrollTop - list.clientHeight < 80 : true
    const r = await call('messages', { thread: id, limit })
    if (!r || current?.id !== id) return
    msgs = r.messages
    problems = r.problems
    await tick()
    if (list && (stick || bottom)) list.scrollTop = list.scrollHeight
    for (const m of msgs) for (const p of m.parts) if (isImage(p.mime) && images[p.id] === undefined) loadPart(p)
  }
  async function open(t) {
    view = 'chats'; current = t; limit = 100; atEnd = false; chosen = null; draft = ''
    await loadMsgs(true)
    call('older', { thread: t.id, before: Date.now() + 1000, limit: 60 })
    box?.focus()
  }
  function older() {
    limit += 100
    call('older', { thread: current.id, before: msgs[0]?.date ?? Date.now(), limit: 100 })
  }
  const isImage = (m) => /^image\/(jpeg|png|gif|webp)$/.test(m)
  async function loadPart(p) { images[p.id] = (await call('part', { id: p.id, mime: p.mime })) ?? '' }

  async function send() {
    const text = draft.trim()
    if (!text || !mode || !status.via) return
    if (view === 'new') {
      const to = newTo.split(',').map((s) => s.trim()).filter(Boolean)
      if (!to.length) return
      if ((await call('send', { thread: 0, addresses: to, text, mode: 'sms' })) !== undefined) { draft = ''; view = 'chats' }
      return
    }
    if ((await call('send', { thread: current.id, addresses: current.addresses, text, mode: mode.mode })) !== undefined) draft = ''
    loadMsgs(true)
  }
  async function replyNotif(n) {
    const text = (replies[n.key] ?? '').trim()
    if (text && (await call('notif_reply', { key: n.key, text })) !== undefined) replies[n.key] = ''
  }
  function openCalls() { view = 'calls'; if (status.via) call('calls_get', { contacts: true }) }
  function pick(r) { number = r.number; pickedName = r.name; dialBox?.focus() }
  function press(d) { number += d; pickedName = ''; dialBox?.focus() }
  let dialTimer
  async function dial() {
    const n = dialable(number)
    if (!n || !canDial) return
    dialing = true
    clearTimeout(dialTimer); dialTimer = setTimeout(() => (dialing = false), 8000)
    if ((await call('dial', { number: n })) === undefined) dialing = false
  }
  async function pair() { code = null; pairing = await call('pair_open') }
  async function forget() {
    if (confirm('Unpair this phone and delete all its messages from this computer?')) { await call('forget'); current = null; threads = []; refresh() }
  }

  function keys(e) {
    if (e.ctrlKey && e.key === 'k') { e.preventDefault(); find?.focus(); find?.select() }
    else if (e.ctrlKey && e.key === 'n') { e.preventDefault(); view = 'new'; current = null }
    else if (e.ctrlKey && e.key === 'd') { e.preventDefault(); openCalls() }
    else if (e.altKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault()
      const i = shown.findIndex((t) => t.id === current?.id) + (e.key === 'ArrowDown' ? 1 : -1)
      if (shown[i]) open(shown[i])
    } else if (e.key === 'Escape' && view !== 'chats') view = 'chats'
  }

  onMount(() => {
    refresh(); loadThreads()
    const off = listen('hub', ({ payload: e }) => {
      if (['status', 'routes', 'notif.posted', 'notif.removed', 'call'].includes(e.t)) refresh()
      if (e.t === 'threads' || e.t === 'status') loadThreads()
      if (e.t === 'messages' || e.t === 'send.result') loadMsgs()
      if (e.t === 'page' && e.thread === current?.id) { atEnd = e.end; loadMsgs() }
      if (e.t === 'part') { if (e.error) images[e.part] = null; else for (const m of msgs) for (const p of m.parts) if (p.id === e.part) loadPart(p) }
      if (e.t === 'send.result' && e.state === 'failed') say('Not sent: ' + e.error)
      if (e.t === 'call.result') {
        if (e.action === 'dial') { dialing = false; if (e.ok) say('Calling on your phone') }
        if (!e.ok) say(e.error)
      }
      if (e.t === 'calls') { recent = e.calls; if (e.contacts) people = e.contacts; callsNote = e.error; callsLoaded = true }
      // The call log is written shortly after a call ends.
      if (e.t === 'call' && e.state === 'idle' && view === 'calls') setTimeout(() => status.via && call('calls_get', { contacts: false }), 2000)
      if (e.t === 'status' && view === 'calls') refresh().then(() => status.via && call('calls_get', { contacts: true }))
      if (e.t === 'pair.code') code = e
      if (e.t === 'pair.ended') { code = null; pairing = null; say('Pairing was cancelled') }
      if (e.t === 'paired') { code = null; pairing = null; refresh(); say('Paired with ' + e.name) }
      if (e.t === 'open') { const t = threads.find((t) => t.id === e.thread); if (t) open(t); else view = 'notifs' }
    })
    return () => off.then((f) => f())
  })
</script>

<svelte:window onkeydown={keys} />

{#if ringing}
  <div class="call" role="alert">
    <b>{status.call.state === 'ringing' ? 'Incoming call' : 'Call in progress on your phone'}</b>
    <span>{status.call.name || status.call.number || 'Unknown number'}</span>
    <span class="gap"></span>
    {#if status.call.state === 'ringing'}
      <button class="primary" onclick={() => call('call_action', { action: 'answer' })}>Answer on phone</button>
      <button onclick={() => call('call_action', { action: 'mute' })}>Silence</button>
    {:else if speaker}
      <button onclick={() => call('call_action', { action: speaker.action })}>{speaker.label}</button>
    {/if}
    <button onclick={() => call('call_action', { action: 'decline' })}>{status.call.state === 'ringing' ? 'Decline' : 'Hang up'}</button>
  </div>
{/if}

<main>
  <aside>
    <header>
      <b>{status.peer ?? 'Tether Link'}</b>
      <span class="dim">{status.via ? (status.via === 'bluetooth' ? 'Connected by Bluetooth' : 'Connected') : status.peer ? 'Not connected' : ''}</span>
    </header>
    <nav>
      <button class:on={view === 'chats'} onclick={() => (view = 'chats')}>Chats</button>
      <button class:on={view === 'calls'} onclick={openCalls}>Calls</button>
      <button class:on={view === 'notifs'} onclick={() => (view = 'notifs')}>Notifications{status.notifs.length ? ` (${status.notifs.length})` : ''}</button>
      <button class:on={view === 'settings'} onclick={() => (view = 'settings')}>Settings</button>
    </nav>
    <div class="find"><input bind:this={find} bind:value={search} placeholder="Search chats (Ctrl+K)" aria-label="Search chats" /></div>
    <div class="threads">
      {#each shown as t (t.id)}
        <button class="thread" class:on={current?.id === t.id} class:unread={t.unread > 0} onclick={() => open(t)}>
          <span class="row"><span class="title">{t.title}</span><span class="dim">{when(t.date)}</span></span>
          <span class="row"><span class="snip">{t.snippet}</span>{#if t.unread}<span class="badge">{t.unread}</span>{/if}</span>
        </button>
      {/each}
    </div>
  </aside>

  <section>
    {#if !status.peer || pairing}
      <div class="center">
        {#if code}
          <h2>Does {code.name} show this code?</h2>
          <p class="code">{code.code.slice(0, 3)} {code.code.slice(3)}</p>
          <div><button class="primary" onclick={() => call('pair_answer', { yes: true })}>They match</button>
            <button onclick={() => call('pair_answer', { yes: false })}>No, cancel</button></div>
        {:else if pairing}
          <h2>Scan this with Tether Link on your phone</h2>
          <img class="qr" src={pairing.qr} alt="Pairing code" />
          <p class="dim">Valid for two minutes, once. No camera? Enter this address on your phone:<br />{pairing.addrs.join(' or ')}</p>
          <div><button onclick={pair}>New code</button> <button onclick={() => { pairing = null; call('pair_close') }}>Cancel</button></div>
        {:else}
          <h2>Connect your phone</h2>
          <p>Install Tether Link on your Android phone, join the same Wi-Fi, then pair.</p>
          <div><button class="primary" onclick={pair}>Pair phone</button></div>
        {/if}
      </div>
    {:else if view === 'settings'}
      <div class="pad">
        <h2>Settings</h2>
        <p>Paired with <b>{status.peer}</b>.</p>
        <p class="dim">Messages are kept on this computer in a file only your user account can read. The file is not encrypted on disk.</p>
        <p><button onclick={pair}>Pair a different phone</button> <button onclick={forget}>Unpair and delete messages</button></p>
        <h3>Keyboard</h3>
        <p class="dim">Ctrl+K search · Ctrl+N new SMS · Ctrl+D calls · Alt+↑/↓ previous or next chat · Enter send · Shift+Enter new line · Esc back</p>
      </div>
    {:else if view === 'calls'}
      <div class="calls">
        <div class="people">
          <div class="tabs">
            <button class:on={callTab === 'recent'} aria-pressed={callTab === 'recent'} onclick={() => (callTab = 'recent')}>Recent</button>
            <button class:on={callTab === 'contacts'} aria-pressed={callTab === 'contacts'} onclick={() => (callTab = 'contacts')}>Contacts</button>
          </div>
          <input bind:value={callFind} placeholder="Search name or number" aria-label="Search calls and contacts" />
          {#if callsNote}<p class="warn">{callsNote}</p>{/if}
          <div class="scroll rows">
            {#each callRows as r, i (callTab + i)}
              <button class="person" class:on={r.number && r.number === number} disabled={!dialable(r.number)} onclick={() => pick(r)}>
                <span class="row"><span class="title">{r.name || r.number || 'Private number'}</span>{#if r.date}<span class="dim">{when(r.date)}</span>{/if}</span>
                <span class="row"><span class="snip" class:warn={r.type === 'missed'}>{r.type ? callKind(r) : r.label}</span><span class="dim">{r.name ? r.number : ''}</span></span>
              </button>
            {:else}<p class="dim">{!status.via ? 'Phone is not connected.' : !callsLoaded ? 'Loading from your phone…' : callFind ? 'No matches.' : callsNote ? '' : callTab === 'recent' ? 'No recent calls.' : 'No contacts with a phone number.'}</p>{/each}
          </div>
        </div>
        <form class="pad2" onsubmit={(e) => { e.preventDefault(); dial() }}>
          <input class="num" bind:this={dialBox} bind:value={number} oninput={() => (pickedName = '')} placeholder="Number" inputmode="tel" aria-label="Number to call" />
          <div class="dim picked">{pickedName}</div>
          <div class="keys">
            {#each ['1', '2', '3', '4', '5', '6', '7', '8', '9', '+', '0'] as d}<button type="button" onclick={() => press(d)}>{d}</button>{/each}
            <button type="button" aria-label="Delete last digit" onclick={() => { number = number.slice(0, -1); pickedName = '' }}>⌫</button>
          </div>
          <button class="primary" disabled={!canDial}>{dialing ? 'Calling…' : 'Call'}</button>
          <p class="dim">The call is made by your phone, and you talk on the phone.</p>
        </form>
      </div>
    {:else if view === 'notifs'}
      <div class="pad scroll">
        <h2>Phone notifications</h2>
        {#each [...status.notifs].sort((a, b) => b.time - a.time) as n (n.key)}
          <article>
            <div class="row"><b>{n.app}</b><span class="dim">{when(n.time)}</span></div>
            <div>{n.title}</div><div class="body">{n.text}</div>
            <div class="row">
              {#if n.reply}
                <input bind:value={replies[n.key]} placeholder="Reply" onkeydown={(e) => e.key === 'Enter' && replyNotif(n)} />
                <button onclick={() => replyNotif(n)}>Reply</button>
              {/if}
              <button onclick={() => call('notif_dismiss', { key: n.key })}>Dismiss</button>
            </div>
          </article>
        {:else}<p class="dim">Nothing right now.</p>{/each}
      </div>
    {:else if current || view === 'new'}
      {#if view === 'new'}
        <div class="head"><input bind:value={newTo} placeholder="Phone numbers, separated by commas" aria-label="To" /></div>
        <div class="msgs"></div>
      {:else}
        <div class="head"><b>{current.title}</b></div>
        <div class="msgs" bind:this={list}>
          {#if !atEnd && msgs.length}<button class="older" onclick={older} disabled={!status.via}>Load older messages</button>{/if}
          {#each msgs as m (m.kind + m.id)}
            <div class="msg" class:mine={m.out}>
              {#if current.group && !m.out}<div class="who">{m.sender}</div>{/if}
              {#each m.parts as p (p.id)}
                {#if images[p.id]}<img src={images[p.id]} alt={p.name} />{/if}
                {#if isImage(p.mime) && images[p.id] === undefined}<div class="dim">Loading picture…</div>{/if}
                <button class="link" onclick={async () => { const f = await call('save_part', { id: p.id, name: p.name, mime: p.mime }); if (f) say(f === 'wait' ? 'Fetching from phone; press again in a moment' : 'Saved to ' + f) }}>Save {p.name}</button>
              {/each}
              {#if m.body}<div class="body">{#each linkify(m.body) as s}{#if s.url}<button class="link" onclick={() => call('open_url', { url: s.url })}>{s.url}</button>{:else}{s.text}{/if}{/each}</div>{/if}
              <div class="meta">{when(m.date)} · {m.rcs ? 'RCS' : m.kind.toUpperCase()}{m.status ? ' · ' + m.status : ''}</div>
            </div>
          {/each}
          {#each problems as p (p.cid)}
            <div class="msg mine problem">
              <div class="body">{p.text}</div>
              <div class="meta">{p.state === 'pending' ? 'Sending…' : p.state === 'failed' ? 'Not sent: ' + p.error : 'May or may not have been sent. ' + p.error}
                {#if p.state !== 'pending'}<button class="link" onclick={async () => { draft = p.text; await call('dismiss', { cid: p.cid }); loadMsgs() }}>Edit</button>
                <button class="link" onclick={async () => { await call('dismiss', { cid: p.cid }); loadMsgs() }}>Remove</button>{/if}</div>
            </div>
          {/each}
        </div>
      {/if}
      <form class="compose" onsubmit={(e) => { e.preventDefault(); send() }}>
        <textarea bind:this={box} bind:value={draft} rows="2" placeholder={mode ? 'Message' : 'You can reply here after the next message arrives'} disabled={!mode}
          onkeydown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); send() } }}></textarea>
        <div class="how">
          {#if modes.length > 1}
            {#each modes as m}<label><input type="radio" name="mode" checked={mode === m} onchange={() => (chosen = m.mode)} /> {m.label}</label>{/each}
          {/if}
          <span class="dim">{!status.via ? 'Phone is not connected.' : mode?.note ?? 'Only Google Messages can send to this chat, and it has no notification to reply to.'}</span>
          <span class="gap"></span>
          <button class="primary" disabled={!mode || !draft.trim() || !status.via}>{mode?.label ?? 'Cannot send'}</button>
        </div>
      </form>
    {:else}
      <div class="center dim">Choose a chat</div>
    {/if}
  </section>
</main>
{#if toast}<div class="toast" role="status">{toast}</div>{/if}

<style>
  main { display: grid; grid-template-columns: 300px 1fr; grid-template-rows: minmax(0, 1fr); flex: 1; min-height: 0; }
  aside { border-right: 1px solid var(--line); background: var(--panel); display: flex; flex-direction: column; min-height: 0; }
  header { padding: 14px 16px 6px; display: flex; flex-direction: column; }
  nav { display: flex; gap: 2px; padding: 4px 12px; }
  nav button { border: 0; padding: 4px 6px; color: var(--dim); }
  nav button.on { color: var(--ink); box-shadow: inset 0 -2px var(--accent); border-radius: 0; }
  .find { padding: 8px 12px; }
  .threads { overflow-y: auto; flex: 1; }
  .thread { display: block; width: 100%; border: 0; border-radius: 0; text-align: left; padding: 10px 16px; }
  .thread.on { background: var(--bg); }
  .row { display: flex; justify-content: space-between; gap: 8px; align-items: center; }
  .title, .snip { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .unread .title { font-weight: 700; }
  .snip, .dim { color: var(--dim); font-size: 13px; }
  .dim { white-space: normal; }
  .row > .dim { flex: none; }
  .badge { background: var(--accent); color: var(--on-accent); border-radius: 9px; padding: 0 7px; font-size: 12px; }
  section { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .head { padding: 14px 20px; border-bottom: 1px solid var(--line); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .msgs { flex: 1; overflow-y: auto; padding: 16px 20px; display: flex; flex-direction: column; gap: 8px; }
  .msg { max-width: 70%; align-self: flex-start; background: var(--panel); border: 1px solid var(--line); border-radius: 10px; padding: 8px 12px; }
  .msg.mine { align-self: flex-end; background: var(--mine); }
  .problem .meta { color: var(--warn); }
  .msg img { max-width: 100%; max-height: 320px; display: block; border-radius: 6px; }
  .body { white-space: pre-wrap; overflow-wrap: anywhere; }
  .who { font-size: 13px; font-weight: 600; color: var(--accent); }
  .meta { font-size: 12px; color: var(--dim); }
  .older { align-self: center; }
  .compose { border-top: 1px solid var(--line); padding: 12px 20px; background: var(--panel); }
  .compose textarea { resize: none; display: block; }
  .how { display: flex; gap: 12px; align-items: center; margin-top: 8px; }
  .how label { font-size: 13px; } .how input { width: auto; }
  .gap { flex: 1; }
  .center { margin: auto; text-align: center; padding: 24px; max-width: 460px; }
  .qr { width: 280px; height: 280px; background: #fff; padding: 8px; border-radius: 8px; }
  .code { font-size: 44px; letter-spacing: 4px; font-variant-numeric: tabular-nums; margin: 8px 0 20px; }
  .pad { padding: 20px 28px; max-width: 720px; } .scroll { overflow-y: auto; }
  article { border-bottom: 1px solid var(--line); padding: 12px 0; display: grid; gap: 4px; }
  .calls { display: grid; grid-template-columns: minmax(0, 1fr) 260px; flex: 1; min-height: 0; }
  .people { display: flex; flex-direction: column; gap: 10px; padding: 16px 20px 0; min-height: 0; }
  .tabs { display: flex; gap: 4px; }
  .tabs button { border: 0; background: none; color: var(--dim); } .tabs button.on { color: var(--ink); box-shadow: inset 0 -2px var(--accent); border-radius: 0; }
  .rows { flex: 1; min-height: 0; margin: 0 -8px; }
  .person { display: block; width: 100%; border: 0; border-radius: 6px; background: none; text-align: left; padding: 8px; }
  .person.on { background: var(--mine); }
  .warn { color: var(--warn); }
  .pad2 { border-left: 1px solid var(--line); background: var(--panel); padding: 16px 20px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
  .num { font-size: 20px; text-align: center; font-variant-numeric: tabular-nums; }
  .picked { min-height: 20px; text-align: center; overflow-wrap: anywhere; }
  .keys { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; } .keys button { font-size: 20px; padding: 10px 0; }
  .call { display: flex; gap: 12px; align-items: center; padding: 10px 20px; background: var(--accent); color: var(--on-accent); }
  .call button { color: var(--ink); background: var(--panel); border-color: transparent; }
  .toast { position: fixed; bottom: 20px; left: 50%; transform: translateX(-50%); background: var(--ink); color: var(--bg); padding: 8px 16px; border-radius: 8px; }
</style>
