import type { EditorConfig } from "@pitaya/editor/types"

export interface MobileEditorConfig extends EditorConfig {
	readOnly: boolean
	livePreview: boolean
	slashCommands: boolean
}
