import type { Theme } from "../types"

const systemFontStack = 'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
const codeFontStack = 'Menlo, Monaco, Consolas, "Liberation Mono", "Courier New", monospace'
const monoFontStack =
	'ui-monospace, "SF Mono", "JetBrains Mono", Menlo, Monaco, Consolas, "Liberation Mono", monospace'
const mist = {
	50: "#fbfbfc",
	100: "#f5f5f7",
	150: "#eeeef1",
	200: "#e5e6eb",
	300: "#d2d4dc",
	400: "#b5b8c4",
	500: "#8b8f9d",
	600: "#6a6d7c",
	700: "#4d5060",
	800: "#303342",
	900: "#1f222c",
	950: "#11131a",
}
const stone = {
	50: "#fcfcfb",
	100: "#f6f5f3",
	150: "#eeece9",
	200: "#e8e5e1",
	300: "#dcd8d2",
	400: "#b8b2ab",
	500: "#8a847d",
	600: "#57534e",
	700: "#44403c",
	800: "#1c1917",
	900: "#141210",
	950: "#0c0a09",
}
const slate = {
	50: "#f3f3f3",
	100: "#dcdcdc",
	200: "#b8b8b8",
	300: "#8c8c8c",
	400: "#686868",
	500: "#515151",
	600: "#373737",
	700: "#282828",
	800: "#1e1e1e",
	900: "#101010",
}
const rose = {
	50: "#fff1f2",
	100: "#ffe4e6",
	200: "#fecdd3",
	300: "#fda4af",
	400: "#fb7185",
	500: "#f43f5e",
	600: "#e11d48",
	700: "#be123c",
}
const roseDark = {
	900: "#3a101a",
	800: "#74122f",
	400: "#fb7185",
	300: "#fda4af",
	200: "#fecdd3",
}
const red = {
	100: "#fdeaea",
	400: "#d45e6a",
	600: "#a83848",
	"d-900": "#220a12",
}
const green = {
	100: "#eaf4f0",
	400: "#4a9b7a",
	"d-900": "#0a1e16",
}
const yellow = {
	100: "#f9f4e8",
	400: "#b89b3a",
	"d-900": "#1a1608",
}
const page = "#1a1a19"
const side = "#141413"
const block = "#222120"
const menu = "#232221"
const chip = "#2a2928"
const ink = "#f3f0e9"
const quiet = "#c4bfb5"
const mute = "#a29e95"
const line = "#33312e"
const strongLine = "#5a5650"
const sage = "#87a878"
const paleGreen = "#a9c89a"
const greenGround = "#2d3229"
const wine = "#f0a3b4"
const brightRed = "#e0707b"
const ochre = "#cfae4f"
const codeRed = "#ff7b75"
const codeBlue = "#a2d5fc"
const codeGreen = "#b2ceaa"
const codePurple = "#d6a7fb"
const codeOrange = "#ffa761"

function callout(color: string, ground: string) {
	return { color, backgroundColor: `color-mix(in srgb, ${ground} 12%, ${page})` }
}

export const inkTheme: Theme = {
	name: "ink",
	displayName: "Ink (Dark)",
	isDark: true,
	tokens: {
		primitive: {
			stone,
			mist,
			ink: slate,
			amber: rose,
			amberDark: roseDark,
			red,
			green,
			yellow,
		},
		semantic: {
			bg: {
				primary: page,
				secondary: side,
				tertiary: chip,
				elevated: menu,
				hover: "#2c2b2a",
				active: "#373533",
				selected: "#2c2c2a",
				code: block,
				tag: chip,
			},
			selection: {
				background: "rgba(239, 71, 111, 0.24)",
				searchMatch: "rgba(239, 71, 111, 0.22)",
				searchMatchActive: "rgba(239, 71, 111, 0.42)",
			},
			text: {
				primary: ink,
				secondary: quiet,
				muted: mute,
				disabled: "#6d6962",
				placeholder: "#8a867d",
				onAccent: side,
				caret: "#ef476f",
			},
			accent: {
				default: sage,
				hover: "#97b688",
				active: paleGreen,
				subtle: greenGround,
				border: "#4f6645",
				text: paleGreen,
			},
			link: {
				default: wine,
				hover: "#f8c5d0",
				broken: mute,
			},
			border: {
				default: line,
				subtle: "rgba(240, 236, 226, 0.1)",
				strong: strongLine,
				focus: sage,
			},
			syntax: {
				keyword: codeRed,
				string: codeBlue,
				comment: mute,
				number: codeGreen,
				function: ink,
				type: codePurple,
				operator: codeRed,
				property: codeOrange,
				heading: ink,
				meta: codeOrange,
			},
		},
		fonts: {
			ui: systemFontStack,
			editor: systemFontStack,
			mono: monoFontStack,
		},
		typography: {
			ui: {
				fontWeight: "500",
				lineHeight: "17px",
			},
			editor: {
				fontWeight: "400",
				lineHeight: "27px",
			},
		},
		status: {
			error: brightRed,
			errorBg: "#2d1b1d",
			errorForeground: wine,
			errorBorder: brightRed,
			errorOnSolid: side,
			success: sage,
			successBg: greenGround,
			successForeground: paleGreen,
			successBorder: sage,
			successOnSolid: side,
			warning: ochre,
			warningBg: "#2a2412",
			warningForeground: "#e2c66f",
			warningBorder: ochre,
			warningOnSolid: side,
		},
		component: {
			btnPrimaryBg: ink,
			btnPrimaryText: page,
			btnPrimaryHover: "#dedad1",
			inputBg: "#292927",
			inputBorder: "transparent",
			inputFocusRing: sage,
			menuBg: menu,
			menuBorder: "rgba(240, 236, 226, 0.1)",
			menuShadow: "0 10px 15px rgba(0,0,0,0.35), 0 4px 6px rgba(0,0,0,0.24)",
			menuHover: "#2c2c2a",
			modalBg: menu,
			modalBorder: "rgba(240, 236, 226, 0.1)",
			modalShadow: "0 20px 25px rgba(0,0,0,0.4)",
			tooltipBg: ink,
			tooltipText: page,
			sidebarBg: side,
			sidebarBorder: "rgba(240, 236, 226, 0.1)",
			sidebarGuide: line,
			settingsGroupBg: block,
			settingsGroupBorder: "transparent",
			settingsGroupDivider: "rgba(240, 236, 226, 0.09)",
			tabBg: side,
			tabActiveBg: page,
			tabAccent: sage,
			statusbarBg: page,
			statusbarBorder: "rgba(240, 236, 226, 0.1)",
			scrollbarThumb: line,
			scrollbarHover: strongLine,
			shadowRaised:
				"inset 0 0 0 1px rgba(255,255,255,0.07), 0 1px 2px rgba(0,0,0,0.4), 0 3px 8px -3px rgba(0,0,0,0.4)",
			shadowFloating: "0 10px 15px rgba(0,0,0,0.35)",
			shadowOverlay: "0 20px 25px rgba(0,0,0,0.4)",
			shadowFloatingPill:
				"inset 0 0 0 1px rgba(255,255,255,0.08), 0 10px 24px -8px rgba(0,0,0,0.6)",
			shadowPrimary: "none",
		},
		controls: {
			surfaceRaised: chip,
			surfaceRaisedHover: "#333230",
			hairline: "rgba(240, 236, 226, 0.1)",
			fillQuiet: "rgba(240, 236, 226, 0.05)",
			fillQuietStrong: "rgba(240, 236, 226, 0.1)",
			fillSelected: "rgba(240, 236, 226, 0.085)",
		},
		tag: {
			bg: chip,
			activeBg: greenGround,
			text: quiet,
			activeText: paleGreen,
			fontSize: "0.75rem",
			fontWeight: "500",
			borderRadius: "10px",
			padding: "2px 8px",
		},
		heading: {
			fontWeight: "600",
			inlineTitleMarginBottom: "1rem",
			h1FontSize: "1.4em",
			h2FontSize: "1.22em",
			h3FontSize: "1.08em",
			h4FontSize: "1em",
			h5FontSize: "0.9em",
			h6FontSize: "0.9em",
			h1Color: ink,
			h2Color: ink,
			h3Color: ink,
			h4Color: mute,
			h5Color: ink,
			h6Color: mute,
		},
		markdown: {
			contentWidth: "720px",
			contentGutter: "40px",
			blockRadius: "6px",
			blockSpacing: "1em",
			codeFontFamily: codeFontStack,
			codeFontSize: "14px",
			inlineCodeColor: ink,
			linkMarkColor: "transparent",
			highlightColor: "rgba(239, 71, 111, 0.28)",
			codePaddingInline: "16px",
			codePaddingBlock: "8px",
			calloutPaddingBlock: "12px",
			calloutPaddingInlineStart: "24px",
			calloutPaddingInlineEnd: "12px",
			callouts: {
				note: callout("#82b4f8", "#589af5"),
				abstract: callout("#66d3ce", "#3cc8c4"),
				info: callout("#82b4f8", "#589af5"),
				todo: callout("#82b4f8", "#589af5"),
				tip: callout("#66d3ce", "#3cc8c4"),
				success: callout("#7cd193", "#56c470"),
				question: callout("#f0b070", "#ec9842"),
				warning: callout("#f0b070", "#ec9842"),
				failure: callout("#fa9294", "#f86064"),
				danger: callout("#fa9294", "#f86064"),
				bug: callout("#fa9294", "#f86064"),
				example: callout("#bca4fa", "#a484fa"),
				quote: callout("#b8b3a8", "#beb8ac"),
			},
		},
		sizing: {
			radius: "0.625rem",
			uiFontSize: "14px",
			editorFontSize: "16px",
			editorLineHeight: "27px",
			editorParagraphSpacing: "1em",
		},
		colorScheme: "dark",
	},
}
