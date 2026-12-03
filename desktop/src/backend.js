// The one place the interface talks to the app. In demo mode (a browser with no app behind it,
// `?demo` in the address, or the app started with --demo) every call goes to a fake phone instead.
const inTauri = typeof window !== 'undefined' && !!window.__TAURI_INTERNALS__
export const demo = typeof window !== 'undefined' && (!inTauri || window.__TETHERLINK_DEMO__ === true || new URLSearchParams(location.search).has('demo'))
const real = () => import('@tauri-apps/api/core')
const fake = () => import('./demo/demo.js')
// Options (such as headers for raw-byte commands) pass through; demo mode ignores them.
export async function invoke(cmd, args, options) {
  return demo ? (await fake()).invoke(cmd, args) : (await real()).invoke(cmd, args, options)
}
export async function listen(name, fn) {
  return demo ? (await fake()).listen(name, fn) : (await import('@tauri-apps/api/event')).listen(name, fn)
}
