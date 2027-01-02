import { Component, type ErrorInfo, type ReactNode, useEffect, useState } from "react"
import { ActivityIndicator } from "react-native"

import { PluginViewCrash, PluginViewDescriptor } from "@/features/plugins/PluginViewNodes"
import { forgetShown, usePlugins } from "@/features/plugins/pluginsStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import { actInPluginView, hidePluginView, showPluginView } from "@/platform/plugins"

let nextPlace = 1

function reportFailure(error: unknown): void {
	console.error("[Plugin view]", error)
}

class PluginViewErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
	state: { error: Error | null } = { error: null }

	static getDerivedStateFromError(error: Error) {
		return { error }
	}

	componentDidCatch(error: Error, info: ErrorInfo) {
		console.error("[Plugin view]", error, info.componentStack)
	}

	render() {
		if (!this.state.error) return this.props.children
		return <PluginViewCrash message={this.state.error.message} />
	}
}

/** What the plugin shows in a place that it or the app opened. */
export function ShownPluginView({ plugin, shown }: { plugin: string; shown: string }) {
	const content = usePlugins((store) => store.shown[shown])
	const { colors } = useMobileColors()

	if (!content || content.status === "loading") return <ActivityIndicator color={colors.tint} />
	if (content.status === "failed") return <PluginViewCrash message={content.message} />
	return (
		<PluginViewErrorBoundary>
			<PluginViewDescriptor
				descriptor={content.descriptor}
				dispatch={(action, payload) =>
					void actInPluginView(plugin, shown, action, payload).catch(reportFailure)
				}
			/>
		</PluginViewErrorBoundary>
	)
}

/** Opens a view of a plugin for as long as this is on the screen. */
export function PluginView({ plugin, view }: { plugin: string; view: string }) {
	const [shown] = useState(() => `place-${nextPlace++}`)

	useEffect(() => {
		showPluginView(plugin, shown, view).catch(reportFailure)
		return () => {
			hidePluginView(plugin, shown).catch(reportFailure)
			forgetShown(shown)
		}
	}, [plugin, shown, view])

	return <ShownPluginView plugin={plugin} shown={shown} />
}
