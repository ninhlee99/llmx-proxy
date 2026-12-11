// Session state the panes draw from (survives a plugin reload).
// Every read and write of it goes through this file.

import { atom, read, update } from 'claude-code'
import type { EngineInterface } from 'claude-code'

import type { View } from '../../types'

export const WINDOWS = ['5h', '1d', '7d', '30d', 'all'] as const

// Pane ids.
export const DASH = 'llmx-dash'
export const SW = 'llmx-sw'
export const USAGE = 'llmx-usage'

const view = atom({ plugin: 'llmx', key: 'view' } as const, { stats: null, error: null, window: '5h' } as View, {
  shape: 'view-2',
})

export function readView($: EngineInterface): Promise<View> {
  return read($, view)
}

export async function patchView($: EngineInterface, patch: Partial<View>): Promise<void> {
  await update($, view, v => ({ ...v, ...patch }))
}

export function isWindow(w: string | undefined): w is (typeof WINDOWS)[number] {
  return !!w && (WINDOWS as readonly string[]).includes(w)
}
