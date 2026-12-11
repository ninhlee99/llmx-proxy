// /usage while an account pool exists: each Claude account's limits, the
// active one first, laid out like Claude Code's own /usage.

import type { On } from 'claude-code'

import type { Group } from '../../types'
import { bar, clock, meterLabel, meterTone, pct, statusText, tone } from '../lib/format'
import { readView, USAGE } from '../lib/state'

const order = (a: Group, b: Group) => Number(b.active) - Number(a.active) || a.account.localeCompare(b.account)

export function registerUsagePane(on: On) {
  on('ui.render', { component: 'Pane', requestId: USAGE }, async ($, e) => {
    const { Box, Text } = $.ui.resolve(e)
    const v = await readView($)
    const width = Math.max(20, Math.min(60, (e.props.bodyColumns ?? 80) - 20))
    const accounts = (v.stats?.groups ?? []).filter(g => g.subscription && g.kind !== 'removed' && !g.account.startsWith('login-')).sort(order)

    return (
      <Box flexDirection="column">
        {v.error ? <Text color="error">llmx: {v.error}</Text> : ''}
        {accounts.map(g => (
          <Box flexDirection="column" marginBottom={1}>
            <Text>
              <Text bold>{g.account}</Text>
              {g.active ? <Text color="suggestion">  ● active</Text> : ''}
              {g.status !== 'ok' ? <Text color={tone(g)}>  {statusText(g)}</Text> : ''}
            </Text>
            {g.meters.length === 0 ? <Text dimColor>  not used yet: limits show after its first request</Text> : ''}
            {g.meters
              .filter(m => m.source === 'upstream')
              .map(m => (
                <Box flexDirection="column" marginTop={1}>
                  <Text>  {meterLabel(m.name)}</Text>
                  <Text>
                    {'  '}
                    <Text color={meterTone(m.used)}>{bar(m.used, width)}</Text> {pct(m.used)} used
                  </Text>
                  {m.reset ? <Text dimColor>  Resets {clock(m.reset)}</Text> : ''}
                </Box>
              ))}
          </Box>
        ))}
        <Text dimColor>Esc close · /llmx sw to switch · /usage login for the Claude login itself</Text>
      </Box>
    )
  })
}
