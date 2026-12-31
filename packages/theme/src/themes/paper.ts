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
	50: "#f2f4f7",
	100: "#d7dbe2",
	200: "#9da4b0",
	300: "#69717f",
	400: "#424a57",
	500: "#2f3541",
	600: "#252a34",
	700: "#1a1f28",
	800: "#11151b",
	900: "#090b10",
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
const page = "#fffefc"
const side = "#f5f3ef"
const block = "#f6f4f0"
const chip = "#efede9"
const ink = "#24221f"
const quiet = "#5d5852"
const mute = "#6b665e"
const line = "#e3dfd7"
const strongLine = "#b9b2a6"
const sage = "#5e7e50"
const darkGreen = "#4f6e42"
const greenGround = "#edf1e8"
const wine = "#a93a58"
const ochre = "#b98a2f"
const codeRed = "#b4232f"
const codeBlue = "#1f578f"
const codeGreen = "#3c6b30"
const codePurple = "#7440be"
const codeOrange = "#8f4300"

function callout(color: string, ground: string) {
	return { color, backgroundColor: `color-mix(in srgb, ${ground} 9%, ${page})` }
}

export const paperTheme: Theme = {
	name: "paper",
	displayName: "Paper (Light)",
	isDark: false,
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
				elevated: page,
				hover: "#edebe7",
				active: "#e5e3df",
				selected: "#f0eeec",
				code: block,
				tag: chip,
			},
			selection: {
				background: "rgba(239, 71, 111, 0.16)",
				searchMatch: "rgba(239, 71, 111, 0.14)",
				searchMatchActive: "rgba(239, 71, 111, 0.3)",
			},
			text: {
				primary: ink,
				secondary: quiet,
				muted: mute,
				disabled: "#a8a297",
				placeholder: "#8b857b",
				onAccent: page,
				caret: "#ef476f",
			},
			accent: {
				default: sage,
				hover: "#526f46",
				active: "#45613a",
				subtle: greenGround,
				border: "#c9d8c0",
				text: darkGreen,
			},
			link: {
				default: wine,
				hover: "#8a2c46",
				broken: mute,
			},
			border: {
				default: line,
				subtle: "rgba(51, 48, 44, 0.1)",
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
			error: wine,
			errorBg: "#fbedf0",
			errorForeground: wine,
			errorBorder: wine,
			errorOnSolid: page,
			success: sage,
			successBg: greenGround,
			successForeground: darkGreen,
			successBorder: sage,
			successOnSolid: page,
			warning: ochre,
			warningBg: "#f8f1e1",
			warningForeground: "#7a5a12",
			warningBorder: ochre,
			warningOnSolid: ink,
		},
		component: {
			btnPrimaryBg: ink,
			btnPrimaryText: page,
			btnPrimaryHover: "#3b3834",
			inputBg: "#f3f2f0",
			inputBorder: "transparent",
			inputFocusRing: sage,
			menuBg: page,
			menuBorder: "rgba(51, 48, 44, 0.1)",
			menuShadow: "0 10px 15px rgba(17,19,26,0.08), 0 4px 6px rgba(17,19,26,0.05)",
			menuHover: "#f0eeec",
			modalBg: page,
			modalBorder: "rgba(51, 48, 44, 0.1)",
			modalShadow: "0 20px 25px rgba(17,19,26,0.08), 0 10px 10px rgba(17,19,26,0.04)",
			tooltipBg: ink,
			tooltipText: page,
			sidebarBg: side,
			sidebarBorder: "rgba(51, 48, 44, 0.1)",
			sidebarGuide: line,
			settingsGroupBg: block,
			settingsGroupBorder: "transparent",
			settingsGroupDivider: "rgba(51, 48, 44, 0.09)",
			tabBg: side,
			tabActiveBg: page,
			tabAccent: sage,
			statusbarBg: page,
			statusbarBorder: "rgba(51, 48, 44, 0.1)",
			scrollbarThumb: line,
			scrollbarHover: strongLine,
			shadowRaised:
				"0 0 0 1px rgba(28,25,23,0.06), 0 1px 2px rgba(28,25,23,0.07), 0 3px 8px -3px rgba(28,25,23,0.08)",
			shadowFloating: "0 10px 15px rgba(17,19,26,0.08), 0 4px 6px rgba(17,19,26,0.05)",
			shadowOverlay: "0 20px 25px rgba(17,19,26,0.08), 0 10px 10px rgba(17,19,26,0.04)",
			shadowFloatingPill:
				"0 0 0 1px rgba(28,25,23,0.05), 0 2px 4px rgba(28,25,23,0.05), 0 10px 24px -8px rgba(28,25,23,0.18)",
			shadowPrimary: "none",
		},
		controls: {
			surfaceRaised: page,
			surfaceRaisedHover: "#f8f6f2",
			hairline: "rgba(51, 48, 44, 0.1)",
			fillQuiet: "rgba(51, 48, 44, 0.045)",
			fillQuietStrong: "rgba(51, 48, 44, 0.085)",
			fillSelected: "rgba(51, 48, 44, 0.075)",
		},
		tag: {
			bg: chip,
			activeBg: greenGround,
			text: quiet,
			activeText: darkGreen,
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
			highlightColor: "rgba(239, 71, 111, 0.16)",
			codePaddingInline: "16px",
			codePaddingBlock: "8px",
			calloutPaddingBlock: "12px",
			calloutPaddingInlineStart: "24px",
			calloutPaddingInlineEnd: "12px",
			callouts: {
				note: callout("#275ea8", "#2f6fc4"),
				abstract: callout("#0c6f6d", "#00a09e"),
				info: callout("#275ea8", "#2f6fc4"),
				todo: callout("#275ea8", "#2f6fc4"),
				tip: callout("#0c6f6d", "#00a09e"),
				success: callout("#2b733c", "#34964a"),
				question: callout("#955005", "#e27c12"),
				warning: callout("#955005", "#e27c12"),
				failure: callout("#b32c3c", "#de3c48"),
				danger: callout("#b32c3c", "#de3c48"),
				bug: callout("#b32c3c", "#de3c48"),
				example: callout("#6547be", "#7a58dc"),
				quote: callout("#625d56", "#6e685e"),
			},
		},
		sizing: {
			radius: "0.625rem",
			uiFontSize: "14px",
			editorFontSize: "16px",
			editorLineHeight: "27px",
			editorParagraphSpacing: "1em",
		},
		colorScheme: "light",
	},
}
