// /llmx sw: Claude accounts as buttons; a press switches right away.
// Auto-switch on limit stays on either way.

import type { On } from 'claude-code'

import { switchTo } from '../lib/cli'
import { pad, pct, statusText, tone } from '../lib/format'
import { readView, SW } from '../lib/state'

export function registerAccounts(on: On) {
  on('ui.render', { component: 'Pane', requestId: SW }, async ($, e) => {
    const { Box, Text, Button } = $.ui.resolve(e)
    const v = await readView($)
    const accounts = (v.stats?.groups ?? []).filter(g => g.subscription && g.kind !== 'removed')

    return (
      <Box flexDirection="column">
        {v.error ? <Text color="error">llmx: {v.error}</Text> : ''}
        {accounts.length === 0 ? <Text dimColor>No Claude accounts yet: /llmx login claude --profile &lt;name&gt;</Text> : ''}
        {accounts.map((g, i) => {
          const m5 = g.meters.find(m => m.name === '5h')
          const m7 = g.meters.find(m => m.name === '7d')
          return (
            <Button
              key={`acc-${g.account}`}
              plain
              hotkey={i < 9 ? String(i + 1) : undefined}
              onPress={async () => {
                const msg = await switchTo($, g.account)
                $.ui.toast(msg.split('\n')[0] || `active: ${g.account}`)
              }}
            >
              {g.active ? '● ' : '  '}
              {pad(g.account, 18)}
              <Text color={tone(g)}> {statusText(g)}</Text>
              <Text dimColor>
                {m5 ? `  5h ${pct(m5.used)}` : ''}
                {m7 ? `  7d ${pct(m7.used)}` : ''}
              </Text>
            </Button>
          )
        })}
        <Box marginTop={1}>
          <Text dimColor>Enter / 1-9 switch · Esc close · auto-switch on limit stays on</Text>
        </Box>
      </Box>
    )
  })
}
