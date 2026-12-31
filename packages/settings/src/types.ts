import { z } from "zod"
import {
	DEFAULT_APP_SETTINGS,
	DEFAULT_APPEARANCE_SETTINGS,
	DEFAULT_DAILY_NOTES_SETTINGS,
	DEFAULT_EDITOR_SETTINGS,
	DEFAULT_FILES_SETTINGS,
	DEFAULT_GENERAL_SETTINGS,
	DEFAULT_PLUGINS_SETTINGS,
	DEFAULT_TASKS_SETTINGS,
	DEFAULT_TEMPLATES_SETTINGS,
	DEFAULT_UPDATES_SETTINGS,
} from "./defaults"

export const WORKSPACE_MODES = ["full", "writing"] as const
export type WorkspaceMode = (typeof WORKSPACE_MODES)[number]
const WorkspaceModeSchema = z.enum(WORKSPACE_MODES)

const AppearanceSettingsInputSchema = z.object({
	theme: z.string().default(DEFAULT_APPEARANCE_SETTINGS.theme),
	themeOptions: z.record(z.string(), z.unknown()).default(DEFAULT_APPEARANCE_SETTINGS.themeOptions),
	colorscheme: z.enum(["light", "dark", "system"]).default(DEFAULT_APPEARANCE_SETTINGS.colorscheme),
	accentColor: z.string().default(DEFAULT_APPEARANCE_SETTINGS.accentColor),
	uiFontFamily: z.string().default(DEFAULT_APPEARANCE_SETTINGS.uiFontFamily),
	uiFontSize: z.number().min(10).max(24).default(DEFAULT_APPEARANCE_SETTINGS.uiFontSize),
	nativeWindowEffects: z.boolean().optional(),
	nativeContentSurface: z.boolean().optional(),
	sidebarViewMenu: z.boolean().default(DEFAULT_APPEARANCE_SETTINGS.sidebarViewMenu),
	workspaceMode: WorkspaceModeSchema.default(DEFAULT_APPEARANCE_SETTINGS.workspaceMode),
	editorFontFamily: z.string().default(DEFAULT_APPEARANCE_SETTINGS.editorFontFamily),
	headingFontFamily: z.string().default(DEFAULT_APPEARANCE_SETTINGS.headingFontFamily),
	editorFontSize: z.number().min(10).max(24).default(DEFAULT_APPEARANCE_SETTINGS.editorFontSize),
	lineHeight: z.number().min(1).max(2).default(DEFAULT_APPEARANCE_SETTINGS.lineHeight),
})

export const AppearanceSettingsSchema = AppearanceSettingsInputSchema.transform((settings) => {
	const { nativeContentSurface, nativeWindowEffects, ...appearance } = settings
	return {
		...appearance,
		nativeWindowEffects:
			nativeWindowEffects ??
			nativeContentSurface ??
			DEFAULT_APPEARANCE_SETTINGS.nativeWindowEffects,
	}
})

export const PluginsSettingsSchema = z.object({
	allowCommunity: z.boolean().default(DEFAULT_PLUGINS_SETTINGS.allowCommunity),
})

export const UpdatesSettingsSchema = z.object({
	autoCheck: z.boolean().default(DEFAULT_UPDATES_SETTINGS.autoCheck),
	channel: z.enum(["stable", "beta"]).default(DEFAULT_UPDATES_SETTINGS.channel),
	installOnQuit: z.boolean().default(DEFAULT_UPDATES_SETTINGS.installOnQuit),
})

export const GlobalAppSettingsSchema = z.object({
	appearance: z
		.object({
			nativeWindowEffects: z.boolean().default(DEFAULT_APPEARANCE_SETTINGS.nativeWindowEffects),
			workspaceMode: WorkspaceModeSchema.default(DEFAULT_APPEARANCE_SETTINGS.workspaceMode),
		})
		.default({
			nativeWindowEffects: DEFAULT_APPEARANCE_SETTINGS.nativeWindowEffects,
			workspaceMode: DEFAULT_APPEARANCE_SETTINGS.workspaceMode,
		}),
	plugins: PluginsSettingsSchema.default(DEFAULT_PLUGINS_SETTINGS),
	updates: UpdatesSettingsSchema.default(DEFAULT_UPDATES_SETTINGS),
})

export const EditorSettingsSchema = z.object({
	tabSize: z.number().min(2).max(8).default(DEFAULT_EDITOR_SETTINGS.tabSize),
	useSpaces: z.boolean().default(DEFAULT_EDITOR_SETTINGS.useSpaces),
	textWidth: z.enum(["comfortable", "wide", "full"]).default(DEFAULT_EDITOR_SETTINGS.textWidth),
	wordWrap: z.boolean().default(DEFAULT_EDITOR_SETTINGS.wordWrap),
	folding: z.boolean().default(DEFAULT_EDITOR_SETTINGS.folding),
	showLineNumbers: z.boolean().default(DEFAULT_EDITOR_SETTINGS.showLineNumbers),
	vimMode: z.boolean().default(DEFAULT_EDITOR_SETTINGS.vimMode),
	slashCommands: z.boolean().default(DEFAULT_EDITOR_SETTINGS.slashCommands),
	markdownToolbar: z.boolean().default(DEFAULT_EDITOR_SETTINGS.markdownToolbar),
	autoSave: z.boolean().default(DEFAULT_EDITOR_SETTINGS.autoSave),
	autoSaveInterval: z.number().min(1000).default(DEFAULT_EDITOR_SETTINGS.autoSaveInterval),
	imageStorageLocation: z
		.enum(["root", "same", "custom"])
		.default(DEFAULT_EDITOR_SETTINGS.imageStorageLocation),
	imageStorageCustomPath: z.string().default(DEFAULT_EDITOR_SETTINGS.imageStorageCustomPath),
})

export const FilesSettingsSchema = z.object({
	excludePatterns: z.array(z.string()).default([...DEFAULT_FILES_SETTINGS.excludePatterns]),
	hideHiddenFiles: z.boolean().default(DEFAULT_FILES_SETTINGS.hideHiddenFiles),
})

export const DailyNotesSettingsSchema = z.object({
	folder: z.string().default(DEFAULT_DAILY_NOTES_SETTINGS.folder),
	format: z.string().min(1).default(DEFAULT_DAILY_NOTES_SETTINGS.format),
	templateId: z.string().default(DEFAULT_DAILY_NOTES_SETTINGS.templateId),
})

export const TemplatesSettingsSchema = z.object({
	showTeam: z.boolean().default(DEFAULT_TEMPLATES_SETTINGS.showTeam),
	editorHintDismissed: z.boolean().default(DEFAULT_TEMPLATES_SETTINGS.editorHintDismissed),
})

export const GeneralSettingsSchema = z.object({
	autoOpenLastVault: z.boolean().default(DEFAULT_GENERAL_SETTINGS.autoOpenLastVault),
})

const ClockTimeSchema = z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/)

export const TasksSettingsSchema = z.object({
	remindersEnabled: z.boolean().default(DEFAULT_TASKS_SETTINGS.remindersEnabled),
	defaultReminder: z.enum(["at", "5", "15", "60"]).default(DEFAULT_TASKS_SETTINGS.defaultReminder),
	untimedReminderTime: ClockTimeSchema.default(DEFAULT_TASKS_SETTINGS.untimedReminderTime),
	digestEnabled: z.boolean().default(DEFAULT_TASKS_SETTINGS.digestEnabled),
	digestTime: ClockTimeSchema.default(DEFAULT_TASKS_SETTINGS.digestTime),
	mentionsEnabled: z.boolean().default(DEFAULT_TASKS_SETTINGS.mentionsEnabled),
	quietHoursEnabled: z.boolean().default(DEFAULT_TASKS_SETTINGS.quietHoursEnabled),
	quietHoursStart: ClockTimeSchema.default(DEFAULT_TASKS_SETTINGS.quietHoursStart),
	quietHoursEnd: ClockTimeSchema.default(DEFAULT_TASKS_SETTINGS.quietHoursEnd),
	sound: z.boolean().default(DEFAULT_TASKS_SETTINGS.sound),
})

export const AppSettingsSchema = z.object({
	general: GeneralSettingsSchema.default(DEFAULT_APP_SETTINGS.general),
	appearance: AppearanceSettingsSchema.default(DEFAULT_APP_SETTINGS.appearance),
	editor: EditorSettingsSchema.default(DEFAULT_APP_SETTINGS.editor),
	files: FilesSettingsSchema.default({
		excludePatterns: [...DEFAULT_APP_SETTINGS.files.excludePatterns],
		hideHiddenFiles: DEFAULT_APP_SETTINGS.files.hideHiddenFiles,
	}),
	dailyNotes: DailyNotesSettingsSchema.default(DEFAULT_APP_SETTINGS.dailyNotes),
	templates: TemplatesSettingsSchema.default(DEFAULT_APP_SETTINGS.templates),
	plugins: PluginsSettingsSchema.default(DEFAULT_APP_SETTINGS.plugins),
	tasks: TasksSettingsSchema.default(DEFAULT_APP_SETTINGS.tasks),
	updates: UpdatesSettingsSchema.default(DEFAULT_APP_SETTINGS.updates),
})

/** Reads settings that people and other versions wrote. A value that a key cannot have counts as absent. */
export function parseStoredSettings<Schema extends z.ZodTypeAny>(
	schema: Schema,
	stored: unknown,
): z.output<Schema> {
	const result = schema.safeParse(stored)
	if (result.success) return result.data
	const invalid = new Set(result.error.issues.map(({ path }) => path.slice(0, 2).join(".")))
	if (invalid.has("")) return schema.parse({})
	const usable = Object.entries(stored as Record<string, Record<string, unknown>>)
		.filter(([section]) => !invalid.has(section))
		.map(([section, values]) => {
			const entries = Object.entries(values).filter(([key]) => !invalid.has(`${section}.${key}`))
			return [section, Object.fromEntries(entries)]
		})
	return schema.parse(Object.fromEntries(usable))
}

export type AppearanceSettings = z.infer<typeof AppearanceSettingsSchema>
export type GeneralSettings = z.infer<typeof GeneralSettingsSchema>
export type EditorSettings = z.infer<typeof EditorSettingsSchema>
export type FilesSettings = z.infer<typeof FilesSettingsSchema>
export type DailyNotesSettings = z.infer<typeof DailyNotesSettingsSchema>
export type TemplatesSettings = z.infer<typeof TemplatesSettingsSchema>
export type PluginsSettings = z.infer<typeof PluginsSettingsSchema>
export type TasksSettings = z.infer<typeof TasksSettingsSchema>
export type UpdatesSettings = z.infer<typeof UpdatesSettingsSchema>
export type AppSettings = z.infer<typeof AppSettingsSchema>
export type GlobalAppSettings = z.infer<typeof GlobalAppSettingsSchema>

export interface SettingsChangeEvent {
	section: keyof AppSettings
	key: string
	oldValue: unknown
	newValue: unknown
}
