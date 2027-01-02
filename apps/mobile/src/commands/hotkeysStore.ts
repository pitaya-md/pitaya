import { create } from "zustand"

import { getPlatform } from "@/platform"
import { getVaultFilePath, VAULT_CONFIG_DIR } from "@/utils/paths"

import { parseHotkeyOverrides } from "./hotkeyParser"
import type { HotkeyBinding, HotkeyOverrides } from "./hotkeyTypes"
import type { CommandEntry } from "./types"

interface HotkeysState {
	bindings: HotkeyBinding[]
	overrides: HotkeyOverrides

	syncCommands: (commands: readonly CommandEntry[]) => void
	loadOverrides: (vaultPath: string) => Promise<void>
}

function getHotkeysPath(vaultPath: string): string {
	return getVaultFilePath(vaultPath, `${VAULT_CONFIG_DIR}/hotkeys.json`)
}

function applyOverride(binding: HotkeyBinding, overrides: HotkeyOverrides): HotkeyBinding {
	const override = overrides[binding.id]
	if (!override) return binding
	return {
		...binding,
		keys: override.keys ?? binding.defaultKeys,
		enabled: override.enabled ?? binding.enabled,
	}
}

function toBinding(command: CommandEntry): HotkeyBinding {
	const defaultKeys = command.hotkey?.defaultKeys ?? ""
	return {
		id: command.id,
		label: command.label,
		category: command.category,
		scope: command.hotkey?.scope ?? "global",
		defaultKeys,
		keys: defaultKeys,
		enabled: command.hotkey?.enabled ?? true,
	}
}

function isSameCommandBinding(existing: HotkeyBinding, next: HotkeyBinding): boolean {
	return (
		existing.label === next.label &&
		existing.category === next.category &&
		existing.scope === next.scope &&
		existing.defaultKeys === next.defaultKeys
	)
}

export const useHotkeysStore = create<HotkeysState>((set, get) => ({
	bindings: [],
	overrides: {},

	syncCommands: (commands) => {
		const { bindings, overrides } = get()
		const existingById = new Map(bindings.map((binding) => [binding.id, binding]))
		let changed = commands.length !== bindings.length
		const nextBindings = commands.map((command, index) => {
			const next = toBinding(command)
			const existing = existingById.get(command.id)
			if (existing && isSameCommandBinding(existing, next)) {
				if (bindings[index] !== existing) changed = true
				return existing
			}
			changed = true
			return applyOverride(next, overrides)
		})
		if (changed) set({ bindings: nextBindings })
	},

	loadOverrides: async (vaultPath) => {
		const resetBindings = get().bindings.map((binding) => ({
			...binding,
			keys: binding.defaultKeys,
			enabled: true,
		}))
		try {
			const raw = await getPlatform().fs.readFile(getHotkeysPath(vaultPath))
			const overrides = parseHotkeyOverrides(JSON.parse(raw))
			set({
				bindings: resetBindings.map((binding) => applyOverride(binding, overrides)),
				overrides,
			})
		} catch {
			set({ bindings: resetBindings, overrides: {} })
		}
	},
}))
