import { DEFAULT_APPEARANCE_SETTINGS, useSettingsStore } from "@pitaya/settings"
import { Platform } from "react-native"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { openSettings } from "@/features/navigation/routes"
import {
	COLOR_SCHEME_OPTIONS,
	selectedThemeFamily,
	themeFamilyOptions,
} from "@/features/settings/appearanceOptions"
import { SettingsPicker, SettingsSlider } from "@/features/settings/SettingsControls"
import type { SettingsOption } from "@/features/settings/settingsControlTypes"
import { updateSetting } from "@/features/settings/settingsPages"
import { useThemeFamilies, useThemeProblem } from "@/hooks/useThemeFamilies"

const CUSTOM_ACCENT = "custom"
const TEXT_SIZE_FOOTER =
	Platform.OS === "ios"
		? "Interface text follows the text size in iOS Settings."
		: "Interface text follows the font size in Android Settings."

interface AccentSwatch {
	label: string
	color: string
}

/** The accents that the desktop offers. */
const SWATCHES: AccentSwatch[] = [
	{ label: "Default", color: DEFAULT_APPEARANCE_SETTINGS.accentColor },
	{ label: "Pink", color: "#ef476f" },
	{ label: "Amber", color: "#dda23b" },
	{ label: "Blue", color: "#6f98bc" },
	{ label: "Lilac", color: "#a98bc4" },
]

export function AppearanceSettingsScreen() {
	const appearance = useSettingsStore((state) => state.settings.appearance)
	const families = useThemeFamilies()
	const themeProblem = useThemeProblem()
	const accent =
		SWATCHES.find((swatch) => swatch.color.toLowerCase() === appearance.accentColor.toLowerCase())
			?.label ?? CUSTOM_ACCENT
	const accentOptions: SettingsOption<string>[] = [
		...SWATCHES.map((swatch) => ({ label: swatch.label, value: swatch.label })),
		...(accent === CUSTOM_ACCENT ? [{ label: "Custom", value: CUSTOM_ACCENT }] : []),
	]

	return (
		<NativeForm>
			<FormSection footer={themeProblem} title="Theme">
				<SettingsPicker
					onChange={(value) => updateSetting("appearance", "theme", value)}
					options={themeFamilyOptions(families)}
					title="Theme"
					value={selectedThemeFamily(families, appearance.theme)}
				/>
				<SettingsPicker
					onChange={(value) => updateSetting("appearance", "colorscheme", value)}
					options={COLOR_SCHEME_OPTIONS}
					segmented
					title="Color scheme"
					value={appearance.colorscheme}
				/>
				<FormRow
					onPress={() => openSettings("marketplace", { tab: "themes" })}
					tint
					title="Browse themes"
				/>
			</FormSection>
			<FormSection footer={TEXT_SIZE_FOOTER} title="Interface">
				<SettingsPicker
					onChange={(label) => {
						const swatch = SWATCHES.find((item) => item.label === label)
						if (swatch) updateSetting("appearance", "accentColor", swatch.color)
					}}
					options={accentOptions}
					title="Accent color"
					value={accent}
				/>
				<FormRow title="Font" value={appearance.uiFontFamily} />
			</FormSection>
			<FormSection title="Editor">
				<FormRow title="Font" value={appearance.editorFontFamily} />
				<SettingsSlider
					max={24}
					min={12}
					onChange={(value) => updateSetting("appearance", "editorFontSize", value)}
					title="Font size"
					value={appearance.editorFontSize}
					valueLabel={`${appearance.editorFontSize} px`}
				/>
			</FormSection>
		</NativeForm>
	)
}
