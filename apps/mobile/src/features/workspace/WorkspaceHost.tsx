import type { DOMProps } from "expo/dom"
import { useEffect, useRef } from "react"
import { Platform, StyleSheet, View } from "react-native"

import { WORKSPACE_FRAME_ID, workspaceChannel } from "@/features/workspace/workspaceChannel"
import type { WorkspaceViewHandle } from "@/features/workspace/workspaceProtocol"
import WorkspaceWebView from "@/features/workspace/WorkspaceWebView"

const domProps: DOMProps = {
	containerStyle: { flex: 1 },
	scrollEnabled: false,
	useExpoDOMWebView: Platform.OS === "android",
}

/** The page that runs the plugins, out of sight and of reach. */
export function WorkspaceHost() {
	const viewRef = useRef<WorkspaceViewHandle>(null)
	useEffect(() => workspaceChannel.attach(viewRef), [])
	return (
		<View
			accessibilityElementsHidden
			collapsable={false}
			importantForAccessibility="no-hide-descendants"
			nativeID={WORKSPACE_FRAME_ID}
			pointerEvents="none"
			style={styles.page}
		>
			<WorkspaceWebView dom={domProps} ref={viewRef} send={workspaceChannel.receive} />
		</View>
	)
}

const styles = StyleSheet.create({
	page: {
		height: 1,
		opacity: 0,
		position: "absolute",
		width: 1,
	},
})
