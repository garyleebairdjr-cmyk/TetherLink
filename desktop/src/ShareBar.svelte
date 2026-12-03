<script>
  // The small window above all others while this computer shares its screen.
  import { invoke } from './backend.js'
  // Only this small window is red; a global style here would reach the main window's bundle too.
  document.body.style.cssText = 'margin:0;background:#c62828;overflow:hidden'
</script>
<div class="bar" role="status" data-tauri-drag-region>
  <span class="dot" aria-hidden="true"></span>
  <span data-tauri-drag-region>You are sharing your screen</span>
  <button onclick={() => invoke('vc_share_stop').catch(() => {})}>Stop sharing</button>
</div>
<style>
  .bar { height: 100vh; background: #c62828; display: flex; align-items: center; justify-content: center; gap: 12px; color: #fff; font: 600 15px system-ui, sans-serif; user-select: none; }
  .dot { width: 10px; height: 10px; border-radius: 50%; background: #fff; }
  button { border: 0; border-radius: 8px; padding: 6px 12px; background: #fff; color: #c62828; font-weight: 700; font-size: 14px; }
  button:focus-visible { outline: 3px solid #ffe08a; }
</style>
