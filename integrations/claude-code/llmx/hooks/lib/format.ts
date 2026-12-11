// Number / time / bar formatting shared by both panes (mirrors src/util/fmt.rs).

import type { Group } from '../../types'

export const human = (n: number) =>
  n < 1e3 ? String(n) : n < 1e6 ? `${(n / 1e3).toFixed(1)}k` : n < 1e9 ? `${(n / 1e6).toFixed(2)}M` : `${(n / 1e9).toFixed(2)}B`

export const clock = (ts: number) => {
  const d = new Date(ts * 1000)
  const hm = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  return ts * 1000 - Date.now() > 20 * 3600e3 ? `${d.getMonth() + 1}/${d.getDate()} ${hm}` : hm
}

export const ago = (ts: number) => {
  const s = Math.max(0, Math.floor(Date.now() / 1000 - ts))
  return s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`
}

export const bar = (f: number, w: number) => {
  const n = Math.round(Math.min(1, Math.max(0, f)) * w)
  return '█'.repeat(n) + '░'.repeat(w - n)
}

export const pad = (s: string, n: number) => (s.length > n ? s.slice(0, n - 1) + '…' : s.padEnd(n))
export const lpad = (s: string, n: number) => s.padStart(n)
export const pct = (f: number) => `${Math.round(f * 100)}%`

/** Theme color of an account's status. */
export const tone = (g: Group) => (g.status === 'cooldown' ? 'error' : g.status === 'near' ? 'warning' : 'success')

/** Theme color of a meter. */
export const meterTone = (used: number) => (used >= 0.9 ? 'error' : used >= 0.75 ? 'warning' : 'success')

export const statusText = (g: Group) =>
  g.status === 'cooldown'
    ? `limited until ${g.cooldown_until ? clock(g.cooldown_until) : '?'}${g.reason ? ` · ${g.reason}` : ''}`
    : g.status === 'near'
      ? 'near limit'
      : 'ok'

/** The window names /usage uses, for a meter name ("5h", "7d", "7d_opus"). */
export const meterLabel = (name: string) => {
  const [base, model] = name.split('_')
  const what = base === '5h' ? 'Current session' : base === '7d' ? 'Current week' : name
  return model ? `${what} (${model[0]!.toUpperCase()}${model.slice(1)})` : base === '7d' ? `${what} (all models)` : what
}
