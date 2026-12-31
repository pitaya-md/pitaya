import type { ViewStyle } from "react-native"

import type { MobileColorScheme } from "@/theme/colors"

interface GlassStyles {
	control: ViewStyle
	/** For the header, which cuts everything outside its buttons. */
	header: ViewStyle
	menu: ViewStyle
	segment: ViewStyle
}

export const GLASS: Record<MobileColorScheme, GlassStyles> = {
	dark: {
		control: {
			backgroundColor: "#333130",
			boxShadow:
				"inset 0 1px 0 rgba(255, 255, 255, 0.14), 0 0 0 1px rgba(240, 236, 226, 0.11), 0 8px 24px -4px rgba(0, 0, 0, 0.65)",
			experimental_backgroundImage: "linear-gradient(#393735, #2d2c2a)",
		},
		header: {
			backgroundColor: "#333130",
			boxShadow:
				"inset 0 1px 0 rgba(255, 255, 255, 0.14), 0 0 0 1px rgba(240, 236, 226, 0.11), 0 1px 3px rgba(0, 0, 0, 0.5)",
			experimental_backgroundImage: "linear-gradient(#393735, #2d2c2a)",
		},
		menu: {
			backgroundColor: "#2f2e2c",
			boxShadow:
				"inset 0 1px 0 rgba(255, 255, 255, 0.12), 0 0 0 1px rgba(240, 236, 226, 0.11), 0 18px 48px -8px rgba(0, 0, 0, 0.8)",
			experimental_backgroundImage: "linear-gradient(#353331, #2b2a28)",
		},
		segment: {
			backgroundColor: "#403e3b",
			boxShadow: "inset 0 1px 0 rgba(255, 255, 255, 0.1), 0 2px 6px rgba(0, 0, 0, 0.35)",
		},
	},
	light: {
		control: {
			backgroundColor: "#fefdfb",
			boxShadow:
				"0 0 0 1px rgba(51, 48, 44, 0.09), 0 1px 2px rgba(51, 48, 44, 0.08), 0 8px 24px -4px rgba(51, 48, 44, 0.18)",
			experimental_backgroundImage: "linear-gradient(#ffffff, #fbf9f5)",
		},
		header: {
			backgroundColor: "#fefdfb",
			boxShadow: "0 0 0 1px rgba(51, 48, 44, 0.09), 0 1px 3px rgba(51, 48, 44, 0.1)",
			experimental_backgroundImage: "linear-gradient(#ffffff, #fbf9f5)",
		},
		menu: {
			backgroundColor: "#fefdfb",
			boxShadow: "0 0 0 1px rgba(51, 48, 44, 0.09), 0 18px 48px -8px rgba(51, 48, 44, 0.3)",
			experimental_backgroundImage: "linear-gradient(#ffffff, #fbf9f5)",
		},
		segment: {
			backgroundColor: "#ffffff",
			boxShadow: "0 0 0 1px rgba(51, 48, 44, 0.06), 0 2px 6px rgba(51, 48, 44, 0.12)",
		},
	},
}
