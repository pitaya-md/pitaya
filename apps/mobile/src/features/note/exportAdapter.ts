import { noteCache } from "@pitaya/core"
import { getNoteTitle } from "@pitaya/platform/utils"
import { Directory, File, Paths } from "expo-file-system"
import * as Print from "expo-print"
import * as Sharing from "expo-sharing"

import { portableName } from "@/platform/imports"
import { exportNoteText } from "@/platform/noteExport"

export type ExportFormat = "html" | "pdf" | "csv"

export const exportFormatLabels: Record<ExportFormat, string> = {
	csv: "CSV",
	html: "HTML",
	pdf: "PDF",
}

export const exportFormatDescriptions: Record<ExportFormat, string> = {
	csv: "Its first table, or its properties as one row.",
	html: "A web page with its pictures in it.",
	pdf: "A print-ready copy of the note.",
}

const MIME_TYPES: Record<ExportFormat, { mimeType: string; UTI: string }> = {
	csv: { mimeType: "text/csv", UTI: "public.comma-separated-values-text" },
	html: { mimeType: "text/html", UTI: "public.html" },
	pdf: { mimeType: "application/pdf", UTI: "com.adobe.pdf" },
}

function exportFile(title: string, format: ExportFormat): File {
	const directory = new Directory(Paths.cache, "exports")
	directory.create({ idempotent: true, intermediates: true })
	const file = new File(directory, `${portableName(title)}.${format}`)
	if (file.exists) file.delete()
	return file
}

async function writeExport(filePath: string, format: ExportFormat): Promise<File> {
	const text = await noteCache.read(filePath)
	const exported = await exportNoteText(filePath, text, format === "csv" ? "csv" : "html")
	const target = exportFile(getNoteTitle(filePath), format)
	if (format !== "pdf") {
		await target.write(exported)
		return target
	}
	const printed = await Print.printToFileAsync({ html: exported })
	await new File(printed.uri).move(target)
	return target
}

export async function exportNote(filePath: string, format: ExportFormat): Promise<boolean> {
	if (!(await Sharing.isAvailableAsync()))
		throw new Error("Sharing is not available on this device")
	const file = await writeExport(filePath, format)
	await Sharing.shareAsync(file.uri, {
		...MIME_TYPES[format],
		dialogTitle: `Export ${getNoteTitle(filePath)}`,
	})
	return true
}
