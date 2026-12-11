// llmx plugin for Claude Code: one command, /llmx.
//   commands/llmx.ts      /llmx subcommands (same words as the CLI)
//   commands/args.ts      argument splitting, redaction, terminal handover
//   panes/dashboard.tsx   /llmx dash
//   panes/accounts.tsx    /llmx sw
//   commands/usage.ts     /usage shows the pool accounts (/usage login = original)
//   panes/usage.tsx       that view
//   lib/cli.ts            calls to the llmx binary
//   lib/state.ts          state the panes draw
//   lib/format.ts         formatting helpers

import type { Register } from 'claude-code'

import { registerCommand, spec } from './commands/llmx'
import { registerUsage } from './commands/usage'
import { locate, refresh } from './lib/cli'
import { registerAccounts } from './panes/accounts'
import { registerDashboard } from './panes/dashboard'
import { registerUsagePane } from './panes/usage'

// Panes currently open: refreshed every few seconds while any is.
const open = new Set<string>()

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await locate($)
    await $.command.register(spec)
    $.clock.every(4000, () => {
      if (open.size > 0) void refresh($)
    })
    return next(e)
  })

  on('ui.close', async ($, e, next) => {
    open.delete(e.id)
    return next(e)
  }).catch(($, e, next) => (next.called ? undefined : next(e)))

  registerCommand(on, open)
  registerDashboard(on)
  registerAccounts(on)
  registerUsage(on, open)
  registerUsagePane(on)
}
