<script>
  import { tick } from 'svelte'
  import { app, call, say, openCalls, loadThreads } from './state.svelte.js'
  import { linkify, sendModes, when, layout, dayLabel, dialable, numberKey } from './lib.js'
  import { byNumber, newContact, people } from './people.svelte.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  let msgs = $state([]), problems = $state([]), limit = $state(100), atEnd = $state(false), draft = $state(''), chosen = $state(null), search = $state(''), unread = $state(false), images = $state({}), newTo = $state('')
  let list = $state(), box = $state(), find = $state()
  const composing = $derived(app.view === 'new')
  const shown = $derived(app.threads.filter((t) => (!unread || t.unread > 0) && (t.title + t.snippet).toLowerCase().includes(search.toLowerCase())))
  const modes = $derived(composing ? [{ mode: 'sms', label: 'Send as SMS', note: 'Carrier rates may apply.' }] : sendModes(app.current, app.status.routes))
  const mode = $derived(modes.find((m) => m.mode === chosen) ?? modes[0])
  const rows = $derived(layout(msgs))
  const isImage = (m) => /^image\/(jpeg|png|gif|webp)$/.test(m)

  $effect(() => {
    const n = app.goto
    if (!n) return
    app.goto = null
    const t = app.threads.find((t) => !t.group && t.addresses?.length === 1 && numberKey(t.addresses[0]) === numberKey(n))
    if (t) open(t); else { app.view = 'new'; app.current = null; newTo = n }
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
  export const focusSearch = () => { find?.focus(); find?.select() }
  export function step(by) { const i = shown.findIndex((t) => t.id === app.current?.id) + by; if (shown[i]) open(shown[i]) }
  function older() { limit += 100; call('older', { thread: app.current.id, before: msgs[0]?.date ?? Date.now(), limit: 100 }) }
  async function loadPart(p) { images[p.id] = (await call('part', { id: p.id, mime: p.mime })) ?? '' }
  async function save(p) { const f = await call('save_part', { id: p.id, name: p.name, mime: p.mime }); if (f) say(f === 'wait' ? 'Fetching from phone; press again in a moment' : 'Saved to ' + f) }
  async function send() {
    const text = draft.trim()
    if (!text || !mode || !app.status.via) return
    if (composing) {
      const to = newTo.split(',').map((s) => s.trim()).filter(Boolean)
      if (!to.length) return
      if ((await call('send', { thread: 0, addresses: to, text, mode: 'sms' })) !== undefined) { draft = ''; newTo = ''; app.view = 'chats' }
      return
    }
    if ((await call('send', { thread: app.current.id, addresses: app.current.addresses, text, mode: mode.mode })) !== undefined) draft = ''
    loadMsgs(true)
  }
</script>
<aside>
  <div class="top"><h1>Chats</h1><button class="icon" aria-label="New SMS" title="New SMS (Ctrl+N)" onclick={() => { app.view = 'new'; app.current = null }}><Icon name="edit" /></button></div>
  <label class="search"><Icon name="search" size={18} /><input bind:this={find} bind:value={search} placeholder="Search chats" aria-label="Search chats" /></label>
  <div class="seg" role="group"><button class:on={!unread} aria-pressed={!unread} onclick={() => (unread = false)}>All</button><button class:on={unread} aria-pressed={unread} onclick={() => (unread = true)}>Unread</button></div>
  <div class="threads">
    {#each shown as t (t.id)}
      <button class="thread" class:on={app.current?.id === t.id} class:unread={t.unread > 0} onclick={() => open(t)}>
        <Avatar name={t.title} number={t.group ? '' : t.addresses?.[0] ?? ''} group={t.group} size={44} />
        <span class="mid"><span class="row"><span class="cut title">{t.title}</span><span class="dim">{when(t.date)}</span></span>
          <span class="row"><span class="cut dim">{t.snippet}</span>{#if t.unread}<span class="badge">{t.unread}</span>{/if}</span></span>
      </button>
    {:else}<p class="dim empty">{search || unread ? 'No matching chats.' : 'Chats appear here once your phone has synced.'}</p>{/each}
  </div>
</aside>
<section>
  {#if app.current || composing}
    <header>
      {#if composing}<input bind:value={newTo} placeholder="Phone numbers, separated by commas" aria-label="To" />
      {:else}<Avatar name={app.current.title} number={app.current.group ? '' : app.current.addresses?.[0] ?? ''} group={app.current.group} size={36} /><b class="cut">{app.current.title}</b>
        {#if solo}<button class="icon" aria-label={known ? 'Show contact' : 'Add to contacts'} title={known ? 'Show contact' : 'Add to contacts'} onclick={() => { if (known) { people.selected = known.id; people.edit = null; app.view = 'contacts' } else newContact(solo) }}><Icon name={known ? 'people' : 'plus'} /></button>{/if}
        {#if solo}<button class="icon" aria-label="Call" title="Call" onclick={() => openCalls(app.current.addresses[0], app.current.title)}><Icon name="phone" /></button>{/if}{/if}
    </header>
    <div class="msgs" bind:this={list}>
      {#if !composing}
        {#if !atEnd && msgs.length}<button class="older" onclick={older} disabled={!app.status.via}>Load older messages</button>{/if}
        {#each rows as { m, day, first } (m.kind + m.id)}
          {#if day}<div class="day"><span>{dayLabel(m.date)}</span></div>{/if}
          <div class="line" class:mine={m.out} class:first>
            {#if app.current.group && !m.out}<span class="slot">{#if first}<Avatar name={m.sender} size={32} />{/if}</span>{/if}
            <div class="msg">
              {#if app.current.group && !m.out && first}<div class="who">{m.sender}</div>{/if}
              {#each m.parts as p (p.id)}
                {#if images[p.id]}<img src={images[p.id]} alt={p.name} />{/if}
                {#if isImage(p.mime) && images[p.id] === undefined}<div class="dim">Loading picture…</div>{/if}
                <button class="link file" onclick={() => save(p)}><Icon name="clip" size={16} /> Save {p.name}</button>
              {/each}
              {#if m.body}<div class="body">{#each linkify(m.body) as s}{#if s.url}<button class="link" onclick={() => call('open_url', { url: s.url })}>{s.url}</button>{:else}{s.text}{/if}{/each}</div>{/if}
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
      <div class="field"><textarea bind:this={box} bind:value={draft} rows="2" placeholder={mode ? 'Message' : 'You can reply here after the next message arrives'} disabled={!mode}
        onkeydown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); send() } }}></textarea>
        <button class="primary" disabled={!mode || !draft.trim() || !app.status.via}><Icon name="send" size={18} /> {mode?.label ?? 'Cannot send'}</button></div>
      <div class="how">
        {#if modes.length > 1}<div class="seg">{#each modes as m}<button type="button" class:on={mode === m} aria-pressed={mode === m} onclick={() => (chosen = m.mode)}>{m.label}</button>{/each}</div>{/if}
        <span class="dim">{!app.status.via ? 'Your phone is not connected.' : mode?.note ?? 'Only Google Messages can send to this chat, and it has no notification to reply to.'}</span>
      </div>
    </form>
  {:else}<div class="blank"><Icon name="chat" size={44} /><p>Choose a chat to read and reply</p></div>{/if}
</section>
<style>
  aside { width: 320px; flex: none; border-right: 1px solid var(--line); background: var(--panel); display: flex; flex-direction: column; gap: 12px; padding: 20px 14px 0; min-height: 0; }
  .top { display: flex; justify-content: space-between; align-items: center; padding-left: 6px; } .threads { flex: 1; overflow-y: auto; margin: 0 -6px; padding-bottom: 12px; } .empty { padding: 8px; }
  .thread { display: flex; gap: 12px; align-items: center; width: 100%; border: 0; border-radius: 12px; background: none; text-align: left; padding: 9px 10px; } .thread:hover { background: var(--soft); } .thread.on { background: var(--accent-soft); } .mid { flex: 1; min-width: 0; display: grid; gap: 1px; } .row { display: flex; justify-content: space-between; gap: 8px; align-items: center; } .row > .dim:last-child { flex: none; } .title { font-weight: 500; } .unread .title { font-weight: 700; }
  section { flex: 1; display: flex; flex-direction: column; min-width: 0; min-height: 0; } header { display: flex; align-items: center; gap: 12px; min-height: 64px; padding: 10px 20px; border-bottom: 1px solid var(--line); background: var(--panel); } header b { flex: 1; }
  .msgs { flex: 1; overflow-y: auto; padding: 16px 20px; display: flex; flex-direction: column; gap: 3px; } .older { align-self: center; } .day { text-align: center; margin: 14px 0 8px; } .day span { font-size: 12px; color: var(--dim); background: var(--soft); border-radius: 99px; padding: 3px 12px; }
  .line { display: flex; gap: 8px; align-items: flex-start; } .line.first { margin-top: 8px; } .line.mine { justify-content: flex-end; } .slot { width: 32px; flex: none; } .msg { max-width: min(70%, 620px); background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 8px 13px; } .mine .msg { background: var(--accent); border-color: var(--accent); color: var(--on-accent); } .mine .link { color: inherit; } .mine .meta { color: inherit; opacity: .78; } .mine .problem { background: var(--warn-soft); border-color: var(--warn); color: var(--ink); } .problem .meta { color: var(--warn) !important; opacity: 1 !important; } .msg img { max-width: 100%; max-height: 320px; display: block; border-radius: 10px; } .file { display: inline-flex; gap: 6px; align-items: center; } .body { white-space: pre-wrap; overflow-wrap: anywhere; } .who { font-size: 13px; font-weight: 600; color: var(--accent); } .meta { font-size: 11.5px; color: var(--dim); }
  form { border-top: 1px solid var(--line); padding: 12px 20px; background: var(--panel); display: grid; gap: 8px; } .field { display: flex; gap: 10px; align-items: stretch; } .field textarea { resize: none; flex: 1; min-width: 0; } .field .primary { display: inline-flex; gap: 8px; align-items: center; } .how { display: flex; gap: 12px; align-items: center; min-height: 20px; }
  .blank { margin: auto; display: grid; justify-items: center; color: var(--dim); }
</style>
