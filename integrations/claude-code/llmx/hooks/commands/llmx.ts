// /llmx <subcommand>: the same words as the llmx CLI in a terminal.
//   /llmx [stats] [5h|1d|7d|30d|all] limits + usage pane (Esc closes)
//   /llmx sw                         pick a Claude account (Esc closes)
//   /llmx sw <profile> | next        switch now, mid-session
//   /llmx sw <tool> <profile>        codex / gemini / agy / opencode / cursor
//   /llmx login <tool> <profile> [--snapshot | --current-as <name>]
//   /llmx api <preset> --api-key <key> | --endpoint <url> --provider <name> --api-key <key>
//   anything else is passed to the CLI as is.

import type { EngineInterface, On } from 'claude-code'

import { refresh, run, runInTerminal, switchTo } from '../lib/cli'
import { STATS, isWindow, patchView, SW } from '../lib/state'
import { missing, needsTerminal, redact, split } from './args'

export const NAME = 'llmx'

const HELP = [
  '/llmx [stats] [5h|1d|7d|30d|all]   limits + usage per account / API key / model',
  '/llmx sw [<profile>|next]           switch Claude account now',
  '/llmx sw <tool> <profile>           switch codex / gemini / agy / opencode / cursor',
  '/llmx login <tool> <profile>       sign a profile in (again, if it exists)',
  '  … --snapshot                       save the login in place as <name>, no sign-in',
  '  … --current-as <old>               name the login in place before signing in',
  '/llmx logout <tool> <profile>       remove a profile',
  '/llmx api <preset> --api-key <key>  add an API key (--api-key - asks, hidden)',
  '/llmx profiles · threshold · route show · --help',
].join('\n')

export const spec = {
  name: NAME,
  description: 'llmx: stats (limits + usage), sw (switch account), login, api, profiles',
  argumentHint: 'stats | sw <profile> | login <tool> <profile> | api …',
  immediate: true as const,
}

/**
 * Opens a pane that takes the whole window (full screen), no dimmed backdrop,
 * Esc closes it. False where no surface places panes.
 */
export async function openPane($: EngineInterface, id: string, title: string, open: Set<string>) {
  const r = await $.ui.open({ id, title, focus: true, closeOnEscape: true, placement: 'full', backgroundColor: 'transparent' })
  if (r.isPlaced) open.add(id)
  return r.isPlaced
}

/** Output for the person only: never sent to the model (keys, account names). */
const say = (text: string) => ({ text, isTextDisplayOnly: true as const })

/** No output row: a pane says it all. */
const QUIET = {}

export function registerCommand(on: On, open: Set<string>) {
  on('command.run', { command: NAME }, async ($, e) => {
    const args = split(e.args)
    const [sub, ...rest] = args

    if (sub === 'help') return say(HELP)

    // Panes open at once, mid-turn too, and leave nothing in the transcript:
    // the numbers load behind them (stats: last known first, then live limits).
    if (!sub || sub === 'stats') {
      const w = rest[0]
      if (isWindow(w)) await patchView($, { window: w })
      if (await openPane($, STATS, 'llmx · stats', open)) {
        void refresh($).then(() => refresh($, { probe: true }))
        return QUIET
      }
      return say((await run($, ['stats', '--plain', ...rest])).text)
    }

    if (sub === 'sw' && rest.length === 0) {
      if (await openPane($, SW, 'llmx · switch account', open)) {
        void refresh($)
        return QUIET
      }
      return say((await run($, ['profiles'])).text)
    }

    const [only] = rest
    if (sub === 'sw' && rest.length === 1 && only) return say(await switchTo($, only))

    const problem = missing(args)
    if (problem) return say(problem)

    if (needsTerminal(args)) {
      const ok = await runInTerminal($, args).catch(() => null)
      await refresh($)
      if (ok === null) return say(`This needs a terminal. Run it there: llmx ${redact(args)}`)
      return say(ok ? `llmx ${redact(args)}: done.` : `llmx ${redact(args)}: did not finish.`)
    }

    const r = await run($, args)
    await refresh($)
    return say(r.text || (r.ok ? 'done' : 'failed'))
  }).catch(($, e, next) => (next.called ? undefined : say(`llmx failed here; run it in a terminal: llmx ${redact(split(e.args))}`)))
}
