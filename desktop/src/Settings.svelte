<script>
  import { app, call, saveConfig, loadSettings, loadNet, pair, confirm, refresh, loadThreads, copy, say, btCallsOff } from './state.svelte.js'
  import Toggle from './Toggle.svelte'
  import Firewall from './Firewall.svelte'
  import AutoDismiss from './AutoDismiss.svelte'
  import Patterns from './Patterns.svelte'
  import Backup from './Backup.svelte'
  import BtCalls from './BtCalls.svelte'
  import MicTest from './MicTest.svelte'
  import NetVideo from './NetVideo.svelte'
  let tab = $state('connection'), port = $state('')
  const c = $derived(app.settings?.config)
  const tabs = [['connection', 'Connection'], ['calls', 'Calls'], ['notifications', 'Notifications'], ['general', 'General'], ['backup', 'Backup'], ['keyboard', 'Keyboard'], ['about', 'About']]
  $effect(() => { loadSettings().then(() => (port = String(app.settings?.config.port ?? ''))); loadNet() })
  const set = (k) => (v) => saveConfig({ [k]: v })
  let audio = $state(null)
  const loadAudio = async () => (audio = (await call('audio_devices')) ?? audio)
  let tuning = $state(false), tuned = $state(null)
  async function tune() {
    tuning = true; tuned = null
    const r = await call('echo_tune')
    tuning = false
    if (!r) return
    const level = r.micVolume < r.was ? `Microphone level for calls: ${r.micVolume}% (was ${r.was}%, which the speaker overloaded). ` : 'The microphone level is fine. '
    const left = r.clipped >= 0.001 ? 'The speaker still overloads the microphone; turn the speaker volume down or use headphones.'
      : r.leftover < 3 ? 'Echo is removed well.' : r.leftover < 8 ? `Some echo is left (${r.leftover.toFixed(0)} dB). A lower speaker volume or headphones will help.` : `Much echo is left (${r.leftover.toFixed(0)} dB). Use headphones, or a lower speaker volume.`
    tuned = { ...r, text: level + left }
    loadSettings()
  }
  $effect(() => { if (tab !== 'calls') return; loadAudio(); loadSteps(); const id = setInterval(() => { loadAudio(); loadSteps() }, 1000); return () => clearInterval(id) })
  const REDUCE = [['off', 'Off', 'Leave the microphone open while the other person talks.'], ['normal', 'Normal', 'Quiet the microphone while the other person is talking.'], ['strong', 'Strong', 'Mute the microphone while the other person is talking.']]
  const ANSWER = [['ask', 'Ask every time', 'Show every choice when a call comes in.'], ['computer', 'This computer', 'Answer with the microphone and speakers chosen below.'], ['phone', 'Phone', 'Pick up the phone to talk.'], ['speaker', 'Phone speaker', 'The phone works like a speakerphone.']]
  const NOISE = [['off', 'Off'], ['low', 'Low'], ['high', 'High']]
  const noise = $derived(!c?.noise_suppression ? 'off' : c.noise_level ?? 'low')
  const setNoise = (k) => saveConfig(k === 'off' ? { noise_suppression: false } : { noise_suppression: true, noise_level: k })
  let delay = $state(''), measuring = $state(false), measured = $state('')
  $effect(() => { delay = String(c?.call_delay_ms ?? 40) })
  const delayOk = $derived(/^\d{1,3}$/.test(delay) && +delay <= 250)
  async function findDelay() {
    measuring = true; measured = ''
    const r = await call('measure_call_delay')
    measuring = false
    if (r) { measured = `Sound takes ${r.measured} ms from the speaker to the microphone, so calls now use ${r.best} ms.`; loadSettings() }
  }
  let steps = $state([])
  const loadSteps = async () => (steps = (await call('call_steps')) ?? steps)
  const AUDIO = [['speaker', 'Phone speaker', 'The phone stays where it is and works like a speakerphone.'], ['phone', 'Phone earpiece', 'Pick up the phone to talk.'], ['computer', 'This computer', 'Talk through the microphone and speakers chosen below.']]
  const valid = $derived(/^\d{4,5}$/.test(port) && +port >= 1024 && +port <= 65535)
  async function applyPort() { if (await saveConfig({ port: +port })) say(`Now using port ${port}`); setTimeout(loadNet, 400) }
  async function toggleLink(k, v) { await saveConfig({ [k]: v }); setTimeout(loadNet, 400) }
  async function forget() {
    if (await confirm('Unpair this phone and delete all its messages from this computer? They stay on the phone. Contact pictures kept only on this computer stay here.', 'Unpair and delete')) { await call('forget'); app.current = null; app.threads = []; refresh(); loadThreads() }
  }
  const diagnostics = $derived([`Tether Link ${app.settings?.version} (${app.settings?.os})`, `Connected: ${app.status.via ?? 'no'}`, `Wi-Fi: ${c?.wifi ? 'on' : 'off'}, port ${c?.port}, ${app.net?.listening ? 'listening' : 'not listening'}`, app.net?.error, `Bluetooth: ${c?.bluetooth ? 'on' : 'off'}`, `Firewall: ${app.net?.firewall ? app.net.firewall.product + ', ' + app.net.firewall.state : 'not checked'}`].filter(Boolean).join('\n'))
</script>
<div class="page"><h1>Settings</h1>
  <div class="seg" role="group">{#each tabs as [k, t]}<button class:on={tab === k} aria-pressed={tab === k} onclick={() => (tab = k)}>{t}</button>{/each}</div>
  {#if c}
    {#if tab === 'connection'}
      <div class="card"><h2>Phone</h2>
        <p>{#if app.status.peer}<b>{app.status.peer}</b>, {app.status.via ? (app.status.via === 'bluetooth' ? 'connected by Bluetooth' : 'connected by Wi-Fi') : 'not connected'}{:else}No phone is paired.{/if}</p>
        <div class="acts"><button onclick={() => pair()}>{app.status.peer ? 'Set up again or another phone…' : 'Connect a phone…'}</button>{#if app.status.peer}<button class="danger" onclick={forget}>Unpair and delete messages</button>{/if}</div></div>
      <div class="card"><h2>Wi-Fi</h2>
        <Toggle label="Connect over Wi-Fi" note="Fastest. Uses one port on this computer." on={c.wifi} change={(v) => toggleLink('wifi', v)} />
        {#if c.wifi}
          <div class="row"><label for="port"><b>Port</b><small>Your phone follows a change on its own if it is connected now. Otherwise it looks for this computer again on the same Wi-Fi.</small></label>
            <span class="acts"><input id="port" bind:value={port} inputmode="numeric" maxlength="5" aria-invalid={!valid} /><button class="primary" disabled={!valid || +port === c.port} onclick={applyPort}>Apply</button></span></div>
          {#if !valid}<p class="warn">Enter a number between 1024 and 65535.</p>{/if}
          {#if app.net?.wifiName}<p class="dim">This computer is on {app.net.wifiName}.</p>{/if}
          {#if app.net?.addrs.length}<p class="dim">Address: {app.net.addrs.join(', ')}</p>{/if}
          <Firewall />
        {/if}</div>
      <div class="card"><h2>Bluetooth</h2>
        <Toggle label="Connect over Bluetooth" note={app.settings.bluetoothSupported ? 'Off unless you turn it on. Used when Wi-Fi is not available. Needs no port or firewall change.' : 'Not available on this system yet.'} on={c.bluetooth} disabled={!app.settings.bluetoothSupported} change={(v) => toggleLink('bluetooth', v)} />
        {#if c.bluetooth && app.settings.bluetoothSupported}
          <div class="acts"><button onclick={() => pair('btready')}>Set up Bluetooth…</button></div>
        {/if}</div>
      <NetVideo />
    {:else if tab === 'calls'}
      <div class="card"><h2>When a call comes in</h2>
        <div class="radios" role="radiogroup" aria-label="Answer with">{#each ANSWER as [k, t, n]}<label><input type="radio" name="answerwith" checked={(c.answer_with ?? 'ask') === k} onchange={() => saveConfig({ answer_with: k })} /><span><b>{t}</b><small>{n}</small></span></label>{/each}</div>
        <p class="dim">The incoming-call screen always offers every choice; this one is highlighted. Choices that cannot work right now are greyed out with the reason.</p></div>
      <div class="card"><h2>When I call from this computer, use</h2>
        <div class="radios">{#each AUDIO as [k, t, n]}<label><input type="radio" name="callaudio" checked={c.call_audio === k} onchange={() => saveConfig({ call_audio: k })} /><span><b>{t}</b><small>{n}</small></span></label>{/each}</div>
        <p class="dim">You can switch during any call. Calls you answer on the phone itself are not changed.</p></div>
      <div class="card"><h2>This computer’s microphone and speakers</h2>
        {#if audio?.unsupported}<p class="dim">Not available on this system yet.</p>{:else if audio}
          <label class="field">Microphone<select value={c.call_mic} onchange={(e) => saveConfig({ call_mic: e.target.value })}><option value="">System default</option>{#each audio.mics as d}<option value={d.name}>{d.label}</option>{/each}</select></label>
          <MicTest busy={audio.active} />
          <label class="field">Speaker<span class="acts"><select value={c.call_speaker} onchange={(e) => saveConfig({ call_speaker: e.target.value })}><option value="">System default</option>{#each audio.speakers as d}<option value={d.name}>{d.label}</option>{/each}</select><button onclick={() => call('audio_test')}>Test</button></span></label>
          <div class="row"><span class="lbl"><b>Noise suppression</b><small>Reduces background noise such as typing, fans and traffic. High adds a neural noise filter (RNNoise), about 11 ms slower.</small></span>
            <span class="seg" role="radiogroup" aria-label="Noise suppression">{#each NOISE as [k, t]}<button role="radio" class:on={noise === k} aria-checked={noise === k} onclick={() => setNoise(k)}>{t}</button>{/each}</span></div>
          <Toggle label="Mic ducking" note="Lowers the microphone while the caller talks and you do not, fading in and out. Speakers only." on={c.mic_ducking ?? true} change={set('mic_ducking')} />
          <Toggle label="Even out my voice level" note="Automatic gain: raises a quiet voice and lowers a loud one, so the caller hears you at an even level. It adjusts only while you talk." on={!!c.auto_gain} change={set('auto_gain')} />
          <div class="row"><label for="delay" class="lbl"><b>Speaker delay</b><small>Plays the caller this much later, so the microphone is lowered before their voice reaches it. 0 to 250 ms; more is safer but adds delay to the call.</small></label>
            <span class="acts"><input id="delay" bind:value={delay} inputmode="numeric" maxlength="3" aria-invalid={!delayOk} /><span class="dim">ms</span><button class="primary" disabled={!delayOk || +delay === c.call_delay_ms} onclick={() => saveConfig({ call_delay_ms: +delay })}>Apply</button><button disabled={measuring || audio.active} title={audio.active ? 'Not during a call' : ''} onclick={findDelay}>{measuring ? 'Listening…' : 'Find best delay'}</button></span></div>
          {#if !delayOk}<p class="warn">Enter a number from 0 to 250.</p>{/if}
          {#if measured}<p class="ok">{measured}</p>{/if}
          <p><b>Echo reduction</b></p>
          <div class="radios" role="radiogroup" aria-label="Reduce echo">{#each REDUCE as [k, t, n]}<label><input type="radio" name="echoreduce" checked={(c.echo_reduce ?? 'normal') === k} onchange={() => saveConfig({ echo_reduce: k })} /><span><b>{t}</b><small>{n}</small></span></label>{/each}</div>
          <p class="dim">Used with speakers. Headphones skip it. Changes apply from the next call.</p>
          {#if btCallsOff()}<BtCalls />{:else}<p class={audio.phone ? 'ok' : 'dim'}>{audio.phone ? 'Your phone can send calls to this computer.' : 'One-time setup: pair the phone with this computer by Bluetooth, then on the phone open Settings, Bluetooth, tap the gear next to this computer and turn on Calls. Wi-Fi alone cannot carry call audio.'}</p>{/if}
          <div class="echo"><div><b>Echo test</b><small>If callers hear themselves. Plays a hiss for 5 to 25 seconds; keep the room quiet. Finds a microphone level that the speaker does not overload, which echo cancelling needs, and uses it during calls only.</small></div>
            <button disabled={tuning} onclick={tune}>{tuning ? 'Testing…' : 'Run echo test'}</button></div>
          {#if tuned}<p class={tuned.leftover < 3 && tuned.clipped < 0.001 ? 'ok' : 'warn'}>{tuned.text}</p>{:else if c.call_mic_volume}<p class="dim">Calls use microphone level {c.call_mic_volume}%, set by the echo test.</p>{/if}
          <p class="dim">Headphones skip echo cancelling and Reduce echo. On speakers, the microphone is lowered and the speaker is capped for the call, then both are put back.</p>
          {#if audio.chain}<p class="dim">{audio.chain}</p>{/if}
        {:else}<p class="dim">Checking…</p>{/if}</div>
      <div class="card"><h2>Video calls</h2>
        <p class="dim">Calls with your video contacts, directly between your devices. They use the microphone, speaker, noise and echo settings above.</p>
        <Toggle label="Turn on the camera when a video call starts" on={c.video_start_camera ?? true} change={set('video_start_camera')} />
        <div class="row"><span class="lbl"><b>Largest picture to send</b><small>Less uses less of your connection and computer.</small></span>
          <span class="seg" role="radiogroup" aria-label="Largest picture">{#each [[360, '360p'], [540, '540p'], [720, '720p'], [1080, '1080p']] as [k, t]}<button role="radio" class:on={(c.video_max_res ?? 720) === k} aria-checked={(c.video_max_res ?? 720) === k} onclick={() => saveConfig({ video_max_res: k })}>{t}</button>{/each}</span></div>
        <div class="row"><span class="lbl"><b>Most camera pictures per second</b><small>Fewer uses less of your connection.</small></span>
          <span class="seg" role="radiogroup" aria-label="Most camera pictures per second">{#each [15, 24, 30] as k}<button role="radio" class:on={(c.video_max_fps ?? 30) === k} aria-checked={(c.video_max_fps ?? 30) === k} onclick={() => saveConfig({ video_max_fps: k })}>{k}</button>{/each}</span></div>
        <Toggle label="Data saver" note="For metered or slow connections: your camera at most 360p and 15 pictures a second, a shared screen at 5 pictures a second. What you receive depends on the other side's setting." on={c.video_data_saver ?? false} change={set('video_data_saver')} />
        <Toggle label="Pause my camera when the connection is too slow" note="Sound always goes first. When there is not enough room for pictures as well, your camera pauses and the call carries on with sound; it is tried again every 20 seconds." on={c.video_audio_fallback ?? true} change={set('video_audio_fallback')} />
        <p class="dim">The picture size and rate follow your connection during the call. A shared screen keeps its sharpness and sends fewer pictures per second when the connection is tight, so text stays readable.</p>
        <h3>Screen sharing</h3>
        <div class="row"><span class="lbl"><b>Pictures per second</b><small>Fewer keeps text sharper on a slow connection. 15 suits documents and slides.</small></span>
          <span class="seg" role="radiogroup" aria-label="Screen sharing pictures per second">{#each [5, 10, 15, 30] as k}<button role="radio" class:on={(c.share_fps ?? 15) === k} aria-checked={(c.share_fps ?? 15) === k} onclick={() => saveConfig({ share_fps: k })}>{k}</button>{/each}</span></div>
        <div class="row"><span class="lbl"><b>Largest shared picture</b><small>A bigger screen is scaled down to this.</small></span>
          <span class="seg" role="radiogroup" aria-label="Largest shared picture">{#each [[720, '720p'], [1080, '1080p'], [1440, '1440p']] as [k, t]}<button role="radio" class:on={(c.share_max_res ?? 1080) === k} aria-checked={(c.share_max_res ?? 1080) === k} onclick={() => saveConfig({ share_max_res: k })}>{t}</button>{/each}</span></div>
        <Toggle label="Show the mouse pointer in the share" note="Whether this is honoured depends on the system's screen-sharing service." on={c.share_cursor ?? true} change={set('share_cursor')} />
        <Toggle label="Note ignored callers in the log" note="When someone who is not your contact tries to call, nothing rings. With this on, the system log says “unknown caller, ignored”, without who it was." on={c.log_unknown_callers ?? true} change={set('log_unknown_callers')} />
        <p class="dim">Calls are always encrypted end to end. In group calls through a group-call server, each picture and sound is also encrypted with the call's own key before it leaves this computer, so the server cannot see or hear the call; that cannot be turned off.</p>
        <p class="dim">Other devices reach this computer for calls on TCP port {c.peer_port ?? 47111}, and the call itself uses UDP ports {c.ice_port_min ?? 47200} to {c.ice_port_max ?? 47299}. If a firewall blocks them, calls cannot connect.</p></div>
      <div class="card"><h2>Recent call steps</h2>
        <p class="dim">What happened on recent calls, for when one does not go as expected. Times only, never numbers.</p>
        {#if steps.length}<pre>{steps.join('\n')}</pre>{:else}<p class="dim">No calls since Tether Link started.</p>{/if}</div>
    {:else if tab === 'notifications'}
      <div class="card"><h2>Show on this computer</h2>
        <Toggle label="Pop-ups from Tether Link" note="Off: Tether Link shows no system notifications at all (messages, calls, phone apps, video calls). Its own window still shows everything, and calls still ring there." on={c.popups ?? true} change={set('popups')} />
        {#if c.popups ?? true}<Toggle label="Messages" on={c.notify_messages} change={set('notify_messages')} /><Toggle label="Incoming calls" on={c.notify_calls} change={set('notify_calls')} /><Toggle label="Other apps on the phone" on={c.notify_apps} change={set('notify_apps')} />
        <Toggle label="Mute sounds" note="Notifications still appear. This computer does not play a sound for them." on={c.mute_sounds} change={set('mute_sounds')} />
        <Toggle label="Hide message text" note="Show who it is from, but not what it says." on={c.hide_content} change={set('hide_content')} />{/if}</div>
      <AutoDismiss />
      <Patterns />
    {:else if tab === 'backup'}
      <Backup />
    {:else if tab === 'general'}
      <div class="card"><h2>Appearance</h2><div class="seg" role="group">{#each [['system', 'Match system'], ['light', 'Light'], ['dark', 'Dark']] as [k, t]}<button class:on={c.theme === k} aria-pressed={c.theme === k} onclick={() => saveConfig({ theme: k })}>{t}</button>{/each}</div></div>
      <div class="card"><h2>Startup and window</h2>
        {#if app.settings.autostartSupported}<Toggle label="Start when I sign in" on={app.settings.autostart} change={async (v) => { await call('autostart_set', { on: v }); await loadSettings() }} />{/if}
        <Toggle label="Start hidden in the tray" on={c.start_hidden} change={set('start_hidden')} /><Toggle label="Keep running when the window is closed" note="Otherwise closing the window quits Tether Link." on={c.close_to_tray} change={set('close_to_tray')} />
        <div class="acts"><button onclick={() => call('quit')}>Quit Tether Link</button></div>
        <p class="dim">Stops Tether Link on this computer until you open it again. Also Ctrl+Q.</p></div>
    {:else if tab === 'keyboard'}
      <div class="card"><h2>Keyboard shortcuts</h2><dl>{#each [['Ctrl+K', 'Search chats'], ['Ctrl+N', 'New SMS'], ['Ctrl+D', 'Calls'], ['Alt+↑ / Alt+↓', 'Previous or next chat'], ['Enter', 'Send, or call in the dialer'], ['Shift+Enter', 'New line'], ['Esc', 'Back to chats'], ['Ctrl+Q', 'Quit Tether Link']] as [k, t]}<dt><kbd>{k}</kbd></dt><dd>{t}</dd>{/each}</dl></div>
    {:else}
      <div class="card"><h2>Tether Link {app.settings.version}</h2><p>Free software under GPL-3.0. No account, no cloud, no tracking.</p>
        <p class="dim">Your phone and computer talk directly to each other, encrypted. Messages are kept on this computer in a file only your user account can read; the file itself is not encrypted.</p>
        <h3>Diagnostics</h3><pre>{diagnostics}</pre><div class="acts"><button onclick={() => copy(diagnostics)}>Copy diagnostics</button></div></div>
    {/if}
  {/if}
</div>
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; justify-items: stretch; } .card p { margin: 0; } .acts { display: flex; gap: 8px; flex-wrap: wrap; } .row { display: flex; justify-content: space-between; gap: 20px; align-items: center; padding: 4px 0 8px; } .row label, .row .lbl { display: grid; } .row .lbl small { color: var(--dim); font-size: 13px; } #delay { width: 64px; } .row b { font-weight: 500; } .row small { color: var(--dim); font-size: 13px; } .row .acts { flex-wrap: nowrap; } #port { width: 92px; } .warn { color: var(--warn); } .seg { justify-self: start; }
  .echo { display: flex; gap: 16px; align-items: center; justify-content: space-between; padding: 6px 0; } .echo div { display: grid; } .echo small { color: var(--dim); font-size: 13px; } .warn { color: var(--warn); }
  .radios { display: grid; gap: 10px; } .radios label { display: flex; gap: 10px; align-items: flex-start; } .radios input { width: auto; margin-top: 4px; accent-color: var(--accent); } .radios span { display: grid; } .radios small, .field { color: var(--dim); font-size: 13.5px; } .field { display: grid; gap: 4px; } .field select { color: var(--ink); } .field .acts { flex-wrap: nowrap; } .ok { color: var(--go-ink); }
  dl { display: grid; grid-template-columns: 150px 1fr; gap: 10px; margin: 0; align-items: center; } dd { margin: 0; } kbd { font: 12px monospace; background: var(--soft); border: 1px solid var(--line); border-radius: 6px; padding: 3px 7px; } pre { margin: 0; background: var(--soft); border-radius: 10px; padding: 12px; white-space: pre-wrap; font-size: 12.5px; }
</style>
