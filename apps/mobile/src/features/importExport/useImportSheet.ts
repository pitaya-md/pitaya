import { useCallback, useMemo, useState } from "react"

import { toast } from "@/features/feedback/useToast"
import {
	pickImportFiles,
	previewFile,
	runFileImport,
	runObsidianImport,
	undoFileImport,
} from "@/features/importExport/importAdapter"
import {
	buildDestinations,
	countPlannedNotes,
	newFolderName,
	planImport,
} from "@/features/importExport/importPlan"
import type {
	ConflictPolicy,
	CsvMode,
	DetectChoice,
	FilePreview,
	ImportDestination,
	ImportResult,
	ObsidianMode,
} from "@/features/importExport/importTypes"
import {
	cancelImport,
	type ImportFile,
	type ImportFolder,
	type ObsidianImport,
	pickImportFolder,
} from "@/platform/imports"
import { useVaultStore } from "@/stores/vaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

interface ImportSheetState {
	files: ImportFile[]
	destinationIndex: number
	conflict: ConflictPolicy
	csvMode: CsvMode
	selectedPath: string | null
	previews: Record<string, FilePreview>
	runResult: ImportResult | null
	folder: ImportFolder | null
	detectChoice: DetectChoice
	obsidianMode: ObsidianMode
	destinationFolder: string
	usesSettings: boolean
	copied: number
	outcome: ObsidianImport | null
	busy: boolean
	run: ObsidianRunStatus
}

export type ObsidianRunStatus = "idle" | "running" | "done" | "stopped"

type Attempt<T> = { ok: true; value: T } | { ok: false; error: string }

const initialState: ImportSheetState = {
	busy: false,
	conflict: "both",
	copied: 0,
	csvMode: "table",
	destinationFolder: "",
	destinationIndex: 0,
	detectChoice: "obs",
	files: [],
	folder: null,
	obsidianMode: "copy",
	outcome: null,
	previews: {},
	run: "idle",
	runResult: null,
	selectedPath: null,
	usesSettings: true,
}

export type FolderPickResult = "obsidian" | "review" | null

async function attempt<T>(task: Promise<T>): Promise<Attempt<T>> {
	try {
		return { ok: true, value: await task }
	} catch (error) {
		return { error: getErrorMessage(error), ok: false }
	}
}

export function useImportSheet() {
	const vault = useVaultStore((state) => state.vault)
	const vaultFiles = useVaultStore((state) => state.files)
	const [state, setState] = useState<ImportSheetState>(initialState)

	const patch = useCallback((next: Partial<ImportSheetState>) => {
		setState((current) => ({ ...current, ...next }))
	}, [])

	const vaultPath = vault?.path ?? ""
	const vaultName = vault?.name ?? "this vault"

	const destinations = useMemo<ImportDestination[]>(
		() => buildDestinations(vaultPath, vaultFiles),
		[vaultFiles, vaultPath],
	)
	const destination = destinations[Math.min(state.destinationIndex, destinations.length - 1)]

	const plans = useMemo(
		() =>
			planImport({
				conflict: state.conflict,
				csvMode: state.csvMode,
				destination,
				files: state.files,
				vaultFiles,
				vaultPath,
			}),
		[destination, state.conflict, state.csvMode, state.files, vaultFiles, vaultPath],
	)
	const plannedNotes = countPlannedNotes(plans)
	const importable = plans.filter((plan) => !plan.isSkipped).length

	const selectedPlan = plans.find((plan) => plan.file.path === state.selectedPath) ?? plans[0]
	const selectedPreview = selectedPlan ? state.previews[selectedPlan.file.path] : undefined

	const loadPreview = useCallback(async (file: ImportFile) => {
		const preview = await previewFile(file)
		setState((current) => ({
			...current,
			previews: { ...current.previews, [file.path]: preview },
		}))
	}, [])

	const chooseFiles = useCallback(async (): Promise<boolean> => {
		patch({ busy: true })
		const result = await attempt(pickImportFiles())
		if (!result.ok) {
			patch({ busy: false })
			toast(result.error)
			return false
		}
		if (result.value.length === 0) {
			patch({ busy: false })
			return false
		}
		const picked = result.value
		setState((current) => {
			const known = new Set(current.files.map((file) => file.path))
			const files = [...current.files, ...picked.filter((file) => !known.has(file.path))]
			return { ...current, busy: false, files }
		})
		return true
	}, [patch])

	const chooseFolder = useCallback(async (): Promise<FolderPickResult> => {
		patch({ busy: true })
		const result = await attempt(pickImportFolder())
		if (!result.ok) {
			patch({ busy: false })
			toast(result.error)
			return null
		}
		const folder = result.value
		if (!folder) {
			patch({ busy: false })
			return null
		}
		if (folder.isObsidian) {
			patch({
				busy: false,
				destinationFolder: newFolderName(folder.name, vaultPath, vaultFiles),
				detectChoice: "obs",
				folder,
				obsidianMode: "copy",
			})
			return "obsidian"
		}
		if (folder.files.length === 0) {
			patch({ busy: false, folder })
			toast(`No CSV, HTML or PDF files in ${folder.name}.`)
			return null
		}
		patch({ busy: false, files: folder.files, folder })
		return "review"
	}, [patch, vaultFiles, vaultPath])

	const changeFolder = useCallback(async () => {
		patch({ busy: true })
		const result = await attempt(pickImportFolder())
		if (!result.ok) toast(result.error)
		const folder = result.ok ? result.value : null
		if (!folder) return patch({ busy: false })
		const destinationFolder = newFolderName(folder.name, vaultPath, vaultFiles)
		patch({ busy: false, destinationFolder, folder })
	}, [patch, vaultFiles, vaultPath])

	const openPreview = useCallback(
		(file: ImportFile) => {
			patch({ selectedPath: file.path })
			if (!state.previews[file.path]) void loadPreview(file)
		},
		[loadPreview, patch, state.previews],
	)

	const runImport = useCallback(async (): Promise<boolean> => {
		if (!vault || importable === 0 || state.busy) return false
		patch({ busy: true })
		const result = await attempt(runFileImport(plans, destination))
		if (!result.ok) {
			patch({ busy: false })
			toast(result.error)
			return false
		}
		patch({ busy: false, runResult: result.value })
		return true
	}, [destination, importable, patch, plans, state.busy, vault])

	const undoImport = useCallback(async (): Promise<boolean> => {
		if (!state.runResult || state.busy) return false
		patch({ busy: true })
		const result = await attempt(undoFileImport(state.runResult))
		if (!result.ok) {
			patch({ busy: false })
			toast(result.error)
			return false
		}
		const left = result.value
		if (left.length > 0) {
			patch({ busy: false, runResult: { ...state.runResult, createdPaths: left } })
			toast(`${left.length} of the imported files could not be deleted.`)
			return false
		}
		patch({ busy: false, runResult: null })
		toast("Import undone")
		return true
	}, [patch, state.busy, state.runResult])

	const takeFolderFiles = useCallback(() => {
		if (state.folder) patch({ files: state.folder.files })
	}, [patch, state.folder])

	const runObsidian = useCallback(async (): Promise<boolean> => {
		const { destinationFolder, folder, obsidianMode, usesSettings } = state
		if (!folder || state.busy) return false
		patch({ busy: true, copied: 0, outcome: null, run: "running" })
		const result = await attempt(
			runObsidianImport(
				folder,
				obsidianMode,
				{ folder: destinationFolder.trim(), usesSettings },
				(copied) =>
					setState((current) => (current.copied === copied ? current : { ...current, copied })),
			),
		)
		if (!result.ok || !result.value) {
			patch({ busy: false, run: "stopped" })
			toast(result.ok ? "Import cancelled" : result.error)
			return false
		}
		patch({ busy: false, outcome: result.value, run: "done" })
		return true
	}, [patch, state])

	return {
		actions: {
			cancelRun: cancelImport,
			changeFolder,
			chooseFiles,
			chooseFolder,
			openPreview,
			runImport,
			runObsidian,
			setConflict: (conflict: ConflictPolicy) => patch({ conflict }),
			setCsvMode: (csvMode: CsvMode) => patch({ csvMode }),
			setDestinationFolder: (destinationFolder: string) => patch({ destinationFolder }),
			setDestinationIndex: (destinationIndex: number) => patch({ destinationIndex }),
			setDetectChoice: (detectChoice: DetectChoice) =>
				patch({ detectChoice, obsidianMode: detectChoice === "open" ? "open" : "copy" }),
			setUsesSettings: (usesSettings: boolean) => patch({ usesSettings }),
			takeFolderFiles,
			undoImport,
		},
		derived: {
			destination,
			destinations,
			importable,
			plannedNotes,
			plans,
			selectedPlan,
			selectedPreview,
			vaultName,
			vaultPath,
		},
		state,
	}
}

export type ImportSheetController = ReturnType<typeof useImportSheet>
