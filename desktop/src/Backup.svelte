<script>
  import { invoke } from '@tauri-apps/api/core'
  import { call, say, loadSettings, confirm } from './state.svelte.js'
  import { when } from './lib.js'
  let format = $state('json'), withPatterns = $state(true), pw = $state(''), pw2 = $state('')
  let pick = $state(), pending = $state(null), askPw = $state(''), result = $state(null), copies = $state([])
  const loadCopies = async () => (copies = (await call('backups_list')) ?? copies)
  $effect(() => { loadCopies() })
  const FORMATS = [
    ['json', 'Backup file (.json)', 'Everything, readable by any version of Tether Link. Not encrypted.'],
    ['encrypted', 'Encrypted backup (.json)', 'The same, locked with a password (AES-256). Without the password it cannot be opened.'],
    ['csv', 'Spreadsheet (.csv)', 'Settings and auto-dismiss rules, one per row. Can be edited and imported again.'],
  ]
  const pwProblem = $derived(format !== 'encrypted' ? '' : pw.length < 8 ? 'Use at least 8 characters.' : pw !== pw2 ? 'The passwords do not match.' : '')
  async function exportNow() {
    const f = await call('settings_export', { format, password: format === 'encrypted' ? pw : '', patterns: withPatterns && format !== 'csv' })
    if (!f) return
    pw = pw2 = ''
    say('Saved to ' + f, () => call('show_file', { path: f }), 'Show')
  }
  async function importText(text, password = '') {
    let r
    try { r = await invoke('settings_import', { content: text, password }) } catch (e) {
      if (String(e) === 'password') { pending = text; askPw = ''; return }
      say(String(e)); return
    }
    pending = null
    await loadSettings(); loadCopies()
    const notes = []
    if (r.newer) notes.push('It was made by a newer version of Tether Link; anything this version does not know was left out.')
    if (r.skipped.length) notes.push(`Not used: ${r.skipped.join(', ')}.`)
    if (r.rulesSkipped) notes.push(`${r.rulesSkipped} auto-dismiss rule${r.rulesSkipped > 1 ? 's' : ''} could not be used.`)
    if (r.portKept) notes.push(`Port ${r.portKept} is taken on this computer, so the current port stays.`)
    if (r.patterns) notes.push('Learned patterns were restored.')
    result = { ok: true, text: `Settings imported, with ${r.rules} auto-dismiss rule${r.rules === 1 ? '' : 's'}. ` + notes.join(' ') }
  }
  async function chosen(file) {
    if (!file) return
    if (file.size > 8 * 1024 * 1024) { say('This file is too large to be a settings backup'); return }
    if (await confirm(`Import settings from ${file.name}? Your current settings are kept as an automatic copy first, so you can go back.`, 'Import')) importText(await file.text())
  }
  async function restore(c) {
    if (await confirm(`Go back to the settings from ${new Date(c.at).toLocaleString()}? Your current settings are kept as an automatic copy first.`, 'Restore')) {
      const r = await call('backup_restore', { name: c.name })
      if (r) { await loadSettings(); loadCopies(); result = { ok: true, text: 'Settings restored.' } }
    }
  }
</script>
<div class="card"><h2>Export settings</h2>
  <div class="radios">{#each FORMATS as [k, t, n]}<label><input type="radio" name="fmt" checked={format === k} onchange={() => (format = k)} /><span><b>{t}</b><small>{n}</small></span></label>{/each}</div>
  {#if format !== 'csv'}<label class="check"><input type="checkbox" bind:checked={withPatterns} /> Include learned notification patterns (app names and counts)</label>{/if}
  {#if format === 'encrypted'}
    <div class="pw"><input type="password" bind:value={pw} placeholder="Password" aria-label="Password" autocomplete="new-password" /><input type="password" bind:value={pw2} placeholder="Password again" aria-label="Password again" autocomplete="new-password" /></div>
    {#if pw && pwProblem}<p class="warn">{pwProblem}</p>{/if}
    <p class="dim">There is no way to recover a forgotten password.</p>
  {:else}<p class="dim">Plain files can be read by anyone who gets them. Choose Encrypted backup to keep them private.</p>{/if}
  <div class="acts"><button class="primary" disabled={!!pwProblem} onclick={exportNow}>Save to Downloads</button></div>
</div>
<div class="card"><h2>Import settings</h2>
  <p class="dim">Reads a backup or CSV from this or any other version of Tether Link, encrypted or not, and also a plain config.json. Settings it does not know are skipped. Microphone and speaker choices stay as they are on this computer.</p>
  <div class="acts"><button onclick={() => pick.click()}>Choose a file…</button><input type="file" accept=".json,.csv,application/json,text/csv" hidden bind:this={pick} onchange={(e) => { chosen(e.target.files[0]); e.target.value = '' }} /></div>
  {#if pending !== null}
    <form class="pw" onsubmit={(e) => { e.preventDefault(); importText(pending, askPw) }}><input type="password" bind:value={askPw} placeholder="This backup's password" aria-label="Backup password" autocomplete="current-password" /><button class="primary" disabled={!askPw}>Unlock and import</button><button type="button" onclick={() => (pending = null)}>Cancel</button></form>
  {/if}
  {#if result}<p class={result.ok ? 'ok' : 'warn'}>{result.text}</p>{/if}
</div>
<div class="card"><h2>Automatic copies</h2>
  <p class="dim">Each day you change a setting, a copy is kept on this computer, for the last ten such days. Not encrypted, like the settings themselves.</p>
  {#each copies as c (c.name)}<div class="row"><span>{new Date(c.at).toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' })} <span class="dim">{when(c.at)}</span></span><button onclick={() => restore(c)}>Restore</button></div>
  {:else}<p class="dim">None yet.</p>{/each}
</div>
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; } .card p { margin: 0; } .acts { display: flex; gap: 8px; flex-wrap: wrap; }
  .radios { display: grid; gap: 10px; } .radios label { display: flex; gap: 10px; align-items: flex-start; } .radios input, .check input { width: auto; margin-top: 4px; accent-color: var(--accent); } .radios span { display: grid; } .radios small { color: var(--dim); font-size: 13.5px; }
  .check { display: flex; gap: 8px; align-items: center; } .pw { display: flex; gap: 8px; flex-wrap: wrap; } .pw input { flex: 1; min-width: 180px; } .warn { color: var(--warn); } .ok { color: var(--go-ink); }
  .row { display: flex; justify-content: space-between; align-items: center; padding: 2px 0; }
</style>
