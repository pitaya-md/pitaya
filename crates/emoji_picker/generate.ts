import { writeFileSync } from "node:fs"
import { join } from "node:path"

interface Annotation {
	default?: string[]
}

const UNICODE = "18.0.0"
const CLDR = "49.0.0"
const NAMES = `https://www.unicode.org/Public/${UNICODE}/emoji/emoji-test.txt`
const KEYWORDS = `https://raw.githubusercontent.com/unicode-org/cldr-json/${CLDR}/cldr-json/cldr-annotations-full/annotations/en/annotations.json`
const DERIVED_KEYWORDS = `https://raw.githubusercontent.com/unicode-org/cldr-json/${CLDR}/cldr-json/cldr-annotations-derived-full/annotationsDerived/en/annotations.json`
const SKIN_TONE = /[\u{1F3FB}-\u{1F3FF}]/u
const PRESENTATION = /\uFE0F/g
const PIECES = "Component"
const LINE = /^[0-9A-F ]+; fully-qualified\s+# (\S+) E(\d+\.\d+) (.+)$/
const FIRST_GROUPS = ["Smileys & Emotion", "People & Body"]

async function download(url: string): Promise<Response> {
	const response = await fetch(url)
	if (!response.ok) throw new Error(`${url}: ${response.status}`)
	return response
}

function plain(text: string): string {
	return text.normalize("NFD").replace(/\p{M}/gu, "")
}

const [names, keywords, derived] = await Promise.all([
	download(NAMES).then((response) => response.text()),
	download(KEYWORDS).then((response) => response.json()),
	download(DERIVED_KEYWORDS).then((response) => response.json()),
])
const known: Record<string, Annotation> = {
	...derived.annotationsDerived.annotations,
	...keywords.annotations.annotations,
}

const lines: string[] = []
for (const line of names.split("\n")) {
	const group = line.match(/^# group: (.+)$/)?.[1]
	if (group && group !== FIRST_GROUPS[1] && group !== PIECES) {
		lines.push(`# ${group === FIRST_GROUPS[0] ? "Smileys & People" : group}`)
	}
	const [, emoji, version, name] = line.match(LINE) ?? []
	if (!emoji || !version || !name || SKIN_TONE.test(emoji)) continue
	const words = known[emoji.replace(PRESENTATION, "")]?.default ?? []
	const more = new Set(plain(words.join(" ")).toLowerCase().split(/\s+/))
	if (plain(name) !== name) more.add(plain(name))
	for (const word of name.toLowerCase().split(" ")) more.delete(word)
	lines.push([emoji, version, name, [...more].join(" ")].join("\t"))
}
writeFileSync(join(import.meta.dir, "assets/emoji.txt"), `${lines.join("\n")}\n`)
