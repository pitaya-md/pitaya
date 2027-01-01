"use dom"

import { getPlatform } from "@pitaya/platform"
import { type DOMProps, useDOMImperativeHandle } from "expo/dom"
import { useEffect, useRef } from "react"

import { openLinksOutside } from "@/components/ui/documentLinks"
import type {
	WorkspaceOutboundMessage,
	WorkspaceViewHandle,
} from "@/features/workspace/workspaceProtocol"
import { createWorkspaceRealm } from "@/features/workspace/workspaceRealm"

interface WorkspaceWebViewProps {
	send: (message: WorkspaceOutboundMessage) => Promise<void>
	ref?: Parameters<typeof useDOMImperativeHandle<WorkspaceViewHandle>>[0]
	dom?: DOMProps
}

const realm = createWorkspaceRealm()

/** Runs the plugins. Nobody sees this page, because the screens of a plugin have their own. */
export default function WorkspaceWebView({ send, ref }: WorkspaceWebViewProps) {
	const sendRef = useRef(send)

	useEffect(() => {
		sendRef.current = send
	}, [send])

	useDOMImperativeHandle<WorkspaceViewHandle>(
		ref ?? null,
		() => ({ receive: realm.receive }) as WorkspaceViewHandle,
		[],
	)

	useEffect(
		() => openLinksOutside(document, (url) => getPlatform().app.openExternalUrl(url)),
		[],
	)

	useEffect(
		() =>
			realm.connect((message) => {
				sendRef.current(message).catch((error: unknown) => {
					console.error("[Workspace bridge send failed]", error)
				})
			}),
		[],
	)

	return null
}
