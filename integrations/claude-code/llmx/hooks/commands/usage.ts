// /usage: Claude Code asks the login it holds, not the proxy, so with an
// account pool it would describe the wrong account. While a pool exists,
// /usage shows the pool accounts (active first) from the limits Anthropic
// returned to llmx for each. `/usage login` runs the original command.

import type { On } from 'claude-code'

import { refresh } from '../lib/cli'
import { readView, USAGE } from '../lib/state'
import { openPane } from './llmx'

export function registerUsage(on: On, open: Set<string>) {
  on('command.run', { command: 'usage' }, async ($, e, next) => {
    if (e.args.trim() === 'login') return next({ ...e, args: '' })
    await refresh($)
    const pool = ((await readView($)).stats?.groups ?? []).filter(g => g.subscription && g.kind !== 'removed' && !g.account.startsWith('login-'))
    if (pool.length === 0) return next(e)
    if (await openPane($, USAGE, 'Usage · llmx accounts', open)) {
      return { text: 'Usage of the llmx accounts (Esc closes; /usage login for the Claude login).', isTextDisplayOnly: true as const }
    }
    return next(e)
  }).catch(($, e, next) => (next.called ? undefined : next(e)))
}
