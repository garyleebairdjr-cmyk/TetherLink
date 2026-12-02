<script>
  import { tick } from 'svelte'
  import { app, call, say, openCalls, openChat, loadThreads, deleteMessages, deleteChats, markRead, confirm } from './state.svelte.js'
  import { linkify, sendModes, when, layout, dayLabel, dialable, numberKey, formatPhone } from './lib.js'
  import { byNumber, newContact, people } from './people.svelte.js'
  import Avatar from './Avatar.svelte'
  import Recipients from './Recipients.svelte'
  import Icon from './Icon.svelte'
  let msgs = $state([]), problems = $state([]), limit = $state(100), atEnd = $state(false), draft = $state(''), chosen = $state(null), search = $state(''), unread = $state(false), images = $state({}), to = $state([]), selecting = $state(false), picked = $state({}), menu = $state(null), width = $state(storedWidth())
  let list = $state(), box = $state(), find = $state(), rcpt = $state()
  const composing = $derived(app.view === 'new')
  const shown = $derived(app.threads.filter((t) => (!unread || t.unread > 0) && (t.title + t.snippet).toLowerCase().includes(search.toLowerCase())))
  const modes = $derived(composing ? [to.length > 1 ? { mode: 'sms', label: 'Send as group MMS', note: 'Everyone sees all replies. Carrier rates may apply.' } : { mode: 'sms', label: 'Send as SMS', note: 'Carrier rates may apply.' }] : sendModes(app.current, app.status.routes))
  const mode = $derived(modes.find((m) => m.mode === chosen) ?? modes[0])
  const rows = $derived(layout(msgs))
  const isImage = (m) => /^image\/(jpeg|png|gif|webp)$/.test(m)

  $effect(() => {
    const n = app.goto
    if (!n) return
    app.goto = null
    const t = app.threads.find((t) => !t.group && t.addresses?.length === 1 && numberKey(t.addresses[0]) === numberKey(n))
    if (t) open(t); else { app.view = 'new'; app.current = null; to = [{ name: byNumber(n)?.name ?? '', number: n }] }
  })
  $effect(() => {
    const id = app.gotoThread
    if (id === null) return
    app.gotoThread = null
    const t = app.threads.find((t) => t.id === id)
    if (t) open(t)
  })
  const solo = $derived(app.current && !app.current.group && dialable(app.current.addresses?.[0]) ? app.current.addresses[0] : '')
  const known = $derived(solo ? byNumber(solo) : null)

  export async function loadMsgs(stick = false) {
    if (!app.current) { msgs = []; return }
    const id = app.current.id
    const bottom = list ? list.scrollHeight - list.scrollTop - list.clientHeight < 80 : true
    const r = await call('messages', { thread: id, limit })
    if (!r || app.current?.id !== id) return
    msgs = r.messages; problems = r.problems
    await tick()
    if (list && (stick || bottom)) list.scrollTop = list.scrollHeight
    for (const m of msgs) for (const p of m.parts) if (isImage(p.mime) && images[p.id] === undefined) loadPart(p)
  }
  export async function open(t) {
    menu = null
    if (t.unread > 0) markRead([t.id])
    app.view = 'chats'; app.current = t; limit = 100; atEnd = false; chosen = null; draft = ''; msgs = []
    await loadMsgs(true)
    call('older', { thread: t.id, before: Date.now() + 1000, limit: 60 })
    box?.focus()
  }
  export function event(e) {
    if (e.t === 'messages' || e.t === 'send.result') loadMsgs()
    if (e.t === 'page' && e.thread === app.current?.id) { atEnd = e.end; loadMsgs() }
    if (e.t === 'part') { if (e.error) images[e.part] = null; else for (const m of msgs) for (const p of m.parts) if (p.id === e.part) loadPart(p) }
  }
  function storedWidth() { try { return Math.min(640, Math.max(300, +localStorage.getItem('chatsWidth') || 380)) } catch { return 380 } }
  function resize(e) {
    const x0 = e.clientX, w0 = width
    const move = (ev) => (width = Math.min(640, Math.max(300, w0 + ev.clientX - x0)))
    const up = () => { removeEventListener('pointermove', move); removeEventListener('pointerup', up); try { localStorage.setItem('chatsWidth', String(width)) } catch {} }
    addEventListener('pointermove', move); addEventListener('pointerup', up)
  }
  const count = $derived(Object.keys(picked).length)
  function context(e, t) {
    e.preventDefault()
    const r = e.currentTarget.getBoundingClientRect()
    // From the keyboard there is no pointer position.
    const x = e.clientX || r.left + 40, y = e.clientY || r.top + r.height / 2
    menu = { t, x: Math.min(x, innerWidth - 230), y: Math.min(y, innerHeight - 190) }
    setTimeout(() => document.querySelector('.menu button')?.focus())
  }
  const act = (f) => () => { const t = menu.t; menu = null; f(t) }
  function endSelect() { selecting = false; picked = {} }
  async function removeChats(ids) {
    const n = ids.length
    if (!(await confirm(`Delete ${n === 1 ? 'this chat' : n + ' chats'} from this computer? ${n === 1 ? 'It stays' : 'They stay'} on your phone and in Google Messages. Android lets only the phone's texting app delete messages.`, n === 1 ? 'Delete chat' : `Delete ${n} chats`))) return
    await deleteChats(ids); endSelect()
  }
  export const focusSearch = () => { find?.focus(); find?.select() }
  export function step(by) { const i = shown.findIndex((t) => t.id === app.current?.id) + by; if (shown[i]) open(shown[i]) }
  function older() { limit += 100; call('older', { thread: app.current.id, before: msgs[0]?.date ?? Date.now(), limit: 100 }) }
  async function loadPart(p) { images[p.id] = (await call('part', { id: p.id, mime: p.mime })) ?? '' }
  async function save(p) { const f = await call('save_part', { id: p.id, name: p.name, mime: p.mime }); if (f) say(f === 'wait' ? 'Fetching from phone; press again in a moment' : 'Saved to ' + f) }
  async function send() {
    const text = draft.trim()
    if (!text || !mode || !app.status.via) return
    if (composing) {
      if (!to.length) { say('Add who it is for'); rcpt?.focus(); return }
      // One person you already have a chat with: continue that chat.
      const same = to.length === 1 && app.threads.find((t) => !t.group && t.addresses?.length === 1 && numberKey(t.addresses[0]) === numberKey(to[0].number))
      if ((await call('send', { thread: same?.id ?? 0, addresses: to.map((c) => c.number), text, mode: 'sms' })) !== undefined) { draft = ''; to = []; app.view = 'chats'; if (same) open(same) }
      return
    }
    if ((await call('send', { thread: app.current.id, addresses: app.current.addresses, text, mode: mode.mode })) !== undefined) draft = ''
    loadMsgs(true)
  }
</script>
<aside style="width:{width}px">
  <div class="top"><h1>Chats</h1><span>
    <button class="icon" aria-label="Select chats" title="Select chats" aria-pressed={selecting} class:sel={selecting} onclick={() => (selecting ? endSelect() : (selecting = true))}><Icon name="check" /></button>
    <button class="icon" aria-label="New chat" title="New chat (Ctrl+N)" onclick={() => { app.view = 'new'; app.current = null; endSelect(); setTimeout(() => rcpt?.focus()) }}><Icon name="edit" /></button></span></div>
  <label class="search"><Icon name="search" size={18} /><input bind:this={find} bind:value={search} placeholder="Search chats" aria-label="Search chats" /></label>
  <div class="seg" role="group"><button class:on={!unread} aria-pressed={!unread} onclick={() => (unread = false)}>All</button><button class:on={unread} aria-pressed={unread} onclick={() => (unread = true)}>Unread</button></div>
  {#if selecting}<div class="selbar"><button class="link" onclick={() => (picked = count === shown.length ? {} : Object.fromEntries(shown.map((t) => [t.id, true])))}>{count === shown.length && count ? 'Select none' : 'Select all'}</button><span class="gap"></span>
    <button disabled={!count} onclick={async () => { await markRead(Object.keys(picked).map(Number)); endSelect() }}>Mark read</button>
    <button class="danger" disabled={!count} onclick={() => removeChats(Object.keys(picked).map(Number))}>Delete {count || ''}</button><button onclick={endSelect}>Cancel</button></div>{/if}
  <div class="threads">
    {#each shown as t (t.id)}
      <button class="thread" class:on={selecting ? picked[t.id] : app.current?.id === t.id} class:unread={t.unread > 0} aria-pressed={selecting ? !!picked[t.id] : undefined} oncontextmenu={(e) => context(e, t)} onclick={() => { if (selecting) { if (picked[t.id]) delete picked[t.id]; else picked[t.id] = true; picked = { ...picked } } else open(t) }}>
        {#if selecting}<span class="box" class:ticked={picked[t.id]} aria-hidden="true"></span>{/if}
        <Avatar name={t.title} number={t.group ? '' : t.addresses?.[0] ?? ''} group={t.group} size={44} />
        <span class="mid"><span class="row"><span class="cut title">{t.title}</span><span class="dim">{when(t.date)}</span></span>
          <span class="row"><span class="cut dim">{t.snippet}</span>{#if t.unread}<span class="badge">{t.unread}</span>{/if}</span></span>
      </button>
    {:else}<p class="dim empty">{search || unread ? 'No matching chats.' : 'Chats appear here once your phone has synced.'}</p>{/each}
  </div>
</aside>
{#if menu}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="shade" onpointerdown={() => (menu = null)} oncontextmenu={(e) => { e.preventDefault(); menu = null }}></div>
  <div class="menu" role="menu" tabindex="-1" style="left:{menu.x}px;top:{menu.y}px" onkeydown={(e) => e.key === 'Escape' && (menu = null)}>
    <button role="menuitem" onclick={act(open)}>Open</button>
    {#if menu.t.unread > 0}<button role="menuitem" onclick={act((t) => markRead([t.id]))}>Mark as read</button>
    {:else}<button role="menuitem" onclick={act((t) => markRead([t.id], false))}>Mark as unread</button>{/if}
    <button role="menuitem" onclick={act((t) => { selecting = true; picked = { [t.id]: true } })}>Select</button>
    <hr /><button role="menuitem" class="danger" onclick={act((t) => removeChats([t.id]))}>Delete chat…</button>
  </div>
{/if}
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="grip" title="Drag to resize" onpointerdown={resize}></div>
<section>
  {#if app.current || composing}
    <header>
      {#if composing}<Recipients bind:this={rcpt} bind:chosen={to} done={() => box?.focus()} />
      {:else}<Avatar name={app.current.title} number={app.current.group ? '' : app.current.addresses?.[0] ?? ''} group={app.current.group} size={36} card /><b class="cut">{app.current.title}</b>
        <button class="icon" aria-label="Delete chat" title="Delete chat from this computer" onclick={() => removeChats([app.current.id])}><Icon name="trash" /></button>
        {#if solo}<button class="icon" aria-label={known ? 'Show contact' : 'Add to contacts'} title={known ? 'Show contact' : 'Add to contacts'} onclick={() => { if (known) { people.selected = known.id; people.edit = null; app.view = 'contacts' } else newContact(solo) }}><Icon name={known ? 'people' : 'plus'} /></button>{/if}
        {#if solo}<button class="icon" aria-label="Call" title="Call" onclick={() => openCalls(app.current.addresses[0], app.current.title)}><Icon name="phone" /></button>{/if}{/if}
    </header>
    <div class="msgs" bind:this={list}>
      {#if !composing}
        {#if !atEnd && msgs.length}<button class="older" onclick={older} disabled={!app.status.via}>Load older messages</button>{/if}
        {#each rows as { m, day, first } (m.kind + m.id)}
          {#if day}<div class="day"><span>{dayLabel(m.date)}</span></div>{/if}
          <div class="line" class:mine={m.out} class:first>
            {#if app.current.group && !m.out}<span class="slot">{#if first}<Avatar name={m.sender} size={32} card />{/if}</span>{/if}
            <div class="msg">
              {#if app.current.group && !m.out && first}<div class="who">{m.sender}</div>{/if}
              {#each m.parts as p (p.id)}
                {#if images[p.id]}<img src={images[p.id]} alt={p.name} />{/if}
                {#if isImage(p.mime) && images[p.id] === undefined}<div class="dim">Loading picture…</div>{/if}
                <button class="link file" onclick={() => save(p)}><Icon name="clip" size={16} /> Save {p.name}</button>
              {/each}
              {#if m.body}<div class="body">{#each linkify(m.body) as s}{#if s.url}<button class="link" onclick={() => call('open_url', { url: s.url })}>{s.url}</button>{:else}{s.text}{/if}{/each}</div>{/if}
              <button class="del" title="Delete from this computer" aria-label="Delete message" onclick={() => deleteMessages([[m.kind, m.id]])}><Icon name="trash" size={15} /></button>
              <div class="meta">{new Date(m.date).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })} · {m.rcs ? 'RCS' : m.kind.toUpperCase()}{m.status ? ' · ' + m.status : ''}</div>
            </div>
          </div>
        {/each}
        {#each problems as p (p.cid)}
          <div class="line mine first"><div class="msg problem"><div class="body">{p.text}</div>
            <div class="meta">{p.state === 'pending' ? 'Sending…' : p.state === 'failed' ? 'Not sent: ' + p.error : 'May or may not have been sent. ' + p.error}
              {#if p.state !== 'pending'}<button class="link" onclick={async () => { draft = p.text; await call('dismiss', { cid: p.cid }); loadMsgs() }}>Edit</button>
              <button class="link" onclick={async () => { await call('dismiss', { cid: p.cid }); loadMsgs() }}>Remove</button>{/if}</div></div></div>
        {/each}
      {/if}
    </div>
    <form onsubmit={(e) => { e.preventDefault(); send() }}>
      <div class="field"><textarea bind:this={box} bind:value={draft} rows="2" placeholder={mode ? 'Message' : 'Replying here works once a new notification for this chat is on your phone'} disabled={!mode}
        onkeydown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); send() } }}></textarea>
        <button class="primary" disabled={!mode || !draft.trim() || !app.status.via}><Icon name="send" size={18} /> {mode?.label ?? 'Cannot send'}</button></div>
      <div class="how">
        {#if modes.length > 1}<div class="seg">{#each modes as m}<button type="button" class:on={mode === m} aria-pressed={mode === m} onclick={() => (chosen = m.mode)}>{m.label}</button>{/each}</div>{/if}
        <span class="dim">{!app.status.via ? 'Your phone is not connected.' : mode?.note ?? 'This RCS chat can only be answered in Google Messages, and its phone notification is gone (read or dismissed on the phone).'}</span>
        {#if !mode && app.current && app.status.via}<span class="ways">
          <button type="button" onclick={() => { call('open_on_phone', { thread: app.current.id }); say('Tap the notification on your phone to open this chat') }}>Open on phone</button>
          {#if app.current.members?.length === 1}<button type="button" title="A separate SMS chat, not this RCS chat" onclick={() => openChat(app.current.members[0])}>Text {byNumber(app.current.members[0])?.name || formatPhone(app.current.members[0])} by SMS</button>{/if}
        </span>{/if}
      </div>
    </form>
  {:else}<div class="blank"><Icon name="chat" size={44} /><p>Choose a chat to read and reply</p></div>{/if}
</section>
<style>
  aside { flex: none; border-right: 1px solid var(--line); background: var(--panel); display: flex; flex-direction: column; gap: 12px; padding: 20px 14px 0; min-height: 0; }
  .top { display: flex; justify-content: space-between; align-items: center; padding-left: 6px; } .threads { flex: 1; overflow-y: auto; overflow-x: hidden; overscroll-behavior: contain; scrollbar-gutter: stable; margin: 0 -6px; padding-bottom: 12px; } .top span { display: flex; } .sel { color: var(--accent) !important; background: var(--accent-soft) !important; }
  .shade { position: fixed; inset: 0; z-index: 5; } .menu { position: fixed; z-index: 6; min-width: 210px; background: var(--panel); border: 1px solid var(--line); border-radius: 12px; box-shadow: 0 10px 30px #0004; padding: 6px; display: grid; } .menu button { border: 0; background: none; text-align: left; padding: 8px 12px; border-radius: 8px; } .menu button:hover, .menu button:focus-visible { background: var(--accent-soft); } .menu hr { border: 0; border-top: 1px solid var(--line); margin: 4px 0; }
  .grip { width: 6px; margin-left: -3px; cursor: col-resize; flex: none; position: relative; z-index: 1; } .grip:hover { background: var(--accent-soft); }
  .selbar { display: flex; gap: 8px; align-items: center; } .gap { flex: 1; } .box { flex: none; width: 20px; height: 20px; border: 2px solid var(--track); border-radius: 6px; } .box.ticked { background: var(--accent); border-color: var(--accent); }
  .msg { position: relative; } .del { position: absolute; top: 4px; right: -34px; border: 0; background: var(--panel); color: var(--dim); border-radius: 50%; padding: 6px; display: none; } .mine .del { right: auto; left: -34px; } .line:hover .del, .del:focus-visible { display: grid; } .del:hover { color: var(--end); } .empty { padding: 8px; }
  .thread { display: flex; gap: 12px; align-items: center; width: 100%; min-width: 0; border: 0; border-radius: 12px; background: none; text-align: left; padding: 9px 10px; } .thread:hover { background: var(--soft); } .thread.on { background: var(--accent-soft); } .mid { flex: 1; min-width: 0; display: grid; gap: 1px; } .row { display: flex; justify-content: space-between; gap: 8px; align-items: center; } .row > .dim:last-child { flex: none; } .title { font-weight: 500; } .unread .title { font-weight: 700; }
  section { flex: 1; display: flex; flex-direction: column; min-width: 0; min-height: 0; } header { display: flex; align-items: center; gap: 12px; min-height: 64px; padding: 10px 20px; border-bottom: 1px solid var(--line); background: var(--panel); } header b { flex: 1; }
  .msgs { flex: 1; overflow-y: auto; padding: 16px 20px; display: flex; flex-direction: column; gap: 3px; } .older { align-self: center; } .day { text-align: center; margin: 14px 0 8px; } .day span { font-size: 12px; color: var(--dim); background: var(--soft); border-radius: 99px; padding: 3px 12px; }
  .line { display: flex; gap: 8px; align-items: flex-start; } .line.first { margin-top: 8px; } .line.mine { justify-content: flex-end; } .slot { width: 32px; flex: none; } .msg { max-width: min(70%, 620px); background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 8px 13px; } .mine .msg { background: var(--accent); border-color: var(--accent); color: var(--on-accent); } .mine .link { color: inherit; } .mine .meta { color: inherit; opacity: .78; } .mine .problem { background: var(--warn-soft); border-color: var(--warn); color: var(--ink); } .problem .meta { color: var(--warn) !important; opacity: 1 !important; } .msg img { max-width: 100%; max-height: 320px; display: block; border-radius: 10px; } .file { display: inline-flex; gap: 6px; align-items: center; } .body { white-space: pre-wrap; overflow-wrap: anywhere; } .who { font-size: 13px; font-weight: 600; color: var(--accent); } .meta { font-size: 11.5px; color: var(--dim); }
  form { border-top: 1px solid var(--line); padding: 12px 20px; background: var(--panel); display: grid; gap: 8px; } .field { display: flex; gap: 10px; align-items: stretch; } .field textarea { resize: none; flex: 1; min-width: 0; } .field .primary { display: inline-flex; gap: 8px; align-items: center; } .how { display: flex; gap: 12px; align-items: center; min-height: 20px; flex-wrap: wrap; } .ways { display: flex; gap: 8px; }
  .blank { margin: auto; display: grid; justify-items: center; color: var(--dim); }
</style>
