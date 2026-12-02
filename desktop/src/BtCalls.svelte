<script>
  import { btSettingsOnPhone } from './state.svelte.js'
</script>
<div class="bt" role="status">
  <p><b>Bluetooth calls are not turned on.</b> Calls will use the phone, not this computer's microphone and speakers. On the phone, turn on Calls for this computer in its Bluetooth settings.</p>
  <button onclick={btSettingsOnPhone}>Open Bluetooth settings on phone</button>
</div>
<style>
  .bt { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; background: var(--warn-soft); border: 1px solid var(--warn); border-radius: 12px; padding: 10px 14px; }
  p { flex: 1; min-width: 220px; margin: 0; color: var(--ink); font-size: 14px; } b { color: var(--warn); }
  button { white-space: nowrap; }
</style>
