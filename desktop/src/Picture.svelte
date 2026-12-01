<script>
  import { app, call, say, confirm } from './state.svelte.js'
  import { people, openPicture, crop, setPicture, loadLocal } from './people.svelte.js'
  import { numberKey } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  let { contact } = $props()
  let img = $state.raw(null), zoom = $state(1), x = $state(0), y = $state(0), where = $state('phone'), busy = $state(false), over = $state(false), file = $state(), drag = null
  const onPhone = $derived(contact.editable && people.canEdit && app.status.via)
  const local = $derived(contact.phones.some((p) => people.local[numberKey(p.value)]))
  const preview = $derived(img ? 'data:image/jpeg;base64,' + crop(img, { zoom, x, y }, 280) : '')
  async function take(f) {
    if (!f) return
    try { img = await openPicture(f); zoom = 1; x = y = 0; where = onPhone ? 'phone' : 'computer' } catch (e) { say(e.message) }
  }
  async function save() {
    busy = true
    if (await setPicture(contact, crop(img, { zoom, x, y }), where)) { img = null; say(where === 'phone' ? 'Picture saved on your phone' : 'Picture saved on this computer') }
    busy = false
  }
  async function remove(w) {
    if (!(await confirm(w === 'phone' ? `Remove ${contact.name || 'this contact'}’s picture from the phone?` : 'Remove the picture kept on this computer?', 'Remove'))) return
    await setPicture(contact, '', w)
  }
  function move(e) {
    if (!drag) return
    const slack = (n, o) => Math.max(1e-3, ((n - Math.min(n, o) / zoom) / (Math.min(n, o) / zoom)) * 120)
    x = Math.max(-1, Math.min(1, drag.x - (e.clientX - drag.px) / slack(img.naturalWidth, img.naturalHeight)))
    y = Math.max(-1, Math.min(1, drag.y - (e.clientY - drag.py) / slack(img.naturalHeight, img.naturalWidth)))
  }
</script>
<svelte:window onpaste={(e) => { const f = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith('image/')); if (f) { e.preventDefault(); take(f) } }} />
<div class="pic" class:over ondragover={(e) => { e.preventDefault(); over = true }} ondragleave={() => (over = false)} ondrop={(e) => { e.preventDefault(); over = false; take(e.dataTransfer.files[0]) }} role="group" aria-label="Picture">
  <button class="face" title="Choose a picture, or drop or paste one here" aria-label="Choose a picture" onclick={() => file.click()}><Avatar {contact} name={contact.name} size={112} /><span><Icon name="edit" size={18} /></span></button>
  <input type="file" accept="image/*" hidden bind:this={file} onchange={(e) => { take(e.target.files[0]); e.target.value = '' }} />
  {#if contact.photo || local}<div class="rm">
    {#if contact.photo && onPhone}<button class="link" onclick={() => remove('phone')}>Remove from phone</button>{/if}
    {#if local}<button class="link" onclick={() => remove('computer')}>Remove from this computer</button>{/if}</div>{/if}
</div>
{#if img}<div class="veil"><div class="dialog" role="dialog" tabindex="-1" aria-modal="true" aria-label="Adjust picture">
  <h2>Picture for {contact.name || contact.phones[0]?.value}</h2>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="crop" onpointerdown={(e) => { drag = { px: e.clientX, py: e.clientY, x, y }; e.currentTarget.setPointerCapture(e.pointerId) }} onpointermove={move} onpointerup={() => (drag = null)}><img src={preview} alt="Preview" draggable="false" /></div>
  <label class="zoom">Zoom <input type="range" min="1" max="4" step="0.05" bind:value={zoom} /></label>
  <fieldset><legend>Save to</legend>
    <label><input type="radio" bind:group={where} value="phone" disabled={!onPhone} /><span><b>Phone</b><small>{onPhone ? `Also shows on your phone.${contact.account && contact.account !== 'This phone only' ? ` Syncs to ${contact.account}.` : ''}` : !people.canEdit ? 'Allow Edit contacts in the phone app first.' : !app.status.via ? 'Your phone is not connected.' : 'This contact cannot be changed.'}</small></span></label>
    <label><input type="radio" bind:group={where} value="computer" /><span><b>Only this computer</b><small>Not sent to your phone or anywhere else.</small></span></label></fieldset>
  <div class="acts"><button onclick={() => (img = null)}>Cancel</button><button class="primary" disabled={busy} onclick={save}>{busy ? 'Saving…' : 'Save picture'}</button></div>
</div></div>{/if}
<style>
  .pic { display: grid; justify-items: center; gap: 6px; border-radius: 16px; padding: 8px; } .over { outline: 2px dashed var(--accent); background: var(--accent-soft); } .face { border: 0; background: none; padding: 0; position: relative; border-radius: 50%; } .face span:last-child { position: absolute; right: 2px; bottom: 4px; background: var(--accent); color: var(--on-accent); border-radius: 50%; padding: 7px; display: grid; } .rm { display: flex; gap: 12px; font-size: 13px; }
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 5; } .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(400px, 92vw); display: grid; gap: 14px; max-height: 96vh; overflow-y: auto; text-align: left; }
  .crop { justify-self: center; width: 240px; height: 240px; border-radius: 50%; overflow: hidden; cursor: grab; touch-action: none; } .crop img { width: 100%; height: 100%; user-select: none; } .zoom { display: flex; gap: 12px; align-items: center; } .zoom input { padding: 0; accent-color: var(--accent); }
  fieldset { border: 1px solid var(--line); border-radius: 12px; display: grid; gap: 10px; padding: 10px 14px; } fieldset label { display: flex; gap: 10px; align-items: flex-start; } fieldset input { width: auto; margin-top: 4px; accent-color: var(--accent); } fieldset span { display: grid; } small { color: var(--dim); } .acts { display: flex; justify-content: flex-end; gap: 8px; }
</style>
