import {
	COLLAB_MAX_FRAME_BYTES,
	decodeServerFrame,
	deriveCollabKey,
	encodeClientFrame,
	encodeCompactMessage,
	openCollabPayload,
	parseControlMessage,
	sealCollabPayload,
} from "@pitaya/collab/wire"
import type {
	CollabAvailability,
	CollabChannelEvent,
	CollabCloseReason,
	CollabFrameOp,
	CollabPeer,
	ServerCapabilities,
} from "@pitaya/platform"
import {
	type ApiClient,
	absoluteUrl,
	collabSocketUrl,
	createCollabTicket,
	SyncError,
} from "@pitaya/sync-api"

export interface CollabChannelOwner {
	id: number
	isDestroyed(): boolean
	emit(channelId: string, event: CollabChannelEvent): void
}

export interface CollabTransportDeps {
	serverUrl: () => string
	isSignedIn: (serverUrl: string) => Promise<boolean>
	/** In base64. `null` when this device cannot open the vault. */
	loadVaultKey: (vaultId: string) => Promise<string | null>
	decodeVek: (encoded: string) => Uint8Array
	getCapabilities: (serverUrl: string) => Promise<ServerCapabilities>
	client: () => Promise<ApiClient>
}

export function createCollabTransport({
	serverUrl: getServerUrl,
	isSignedIn,
	loadVaultKey,
	decodeVek,
	getCapabilities,
	client,
}: CollabTransportDeps) {
	const CAPABILITY_TTL_MS = 5 * 60_000
	const CLOSE_TOO_LARGE = 1009
	const CLOSE_NETWORK = 1006

	const CLOSE_REASONS: Record<number, CollabCloseReason> = {
		1000: "normal",
		1001: "server-shutdown",
		1008: "room-full",
		1013: "buffer-full",
		4402: "subscription",
		4403: "access-changed",
		4408: "too-slow",
		4429: "too-slow",
	}

	const HTTP_CLOSE_REASONS: Record<number, CollabCloseReason> = {
		401: "unauthorized",
		402: "subscription",
		403: "forbidden",
	}

	interface CollabChannelState {
		id: string
		owner: CollabChannelOwner
		ownerId: number
		vaultId: string
		serverUrl: string
		key: Uint8Array
		socket: WebSocket | null
		closed: boolean
		decryptFailureLogged: boolean
	}

	const channels = new Map<string, CollabChannelState>()
	const collabKeys = new Map<string, { encoded: string; key: Uint8Array }>()
	const collabFeature = new Map<string, { enabled: boolean; checkedAt: number }>()

	function emit(channel: CollabChannelState, event: CollabChannelEvent): void {
		if (channel.closed || channel.owner.isDestroyed()) return
		channel.owner.emit(channel.id, event)
	}

	function finish(channel: CollabChannelState, code: number, reason: CollabCloseReason): void {
		if (channel.closed) return
		emit(channel, { type: "closed", code, reason })
		dispose(channel)
	}

	function dispose(channel: CollabChannelState): void {
		channel.closed = true
		if (channels.get(channel.id) === channel) channels.delete(channel.id)
		const socket = channel.socket
		channel.socket = null
		if (socket && socket.readyState < WebSocket.CLOSING) socket.close(1000)
	}

	function closeOwnerChannels(ownerId: number): void {
		for (const channel of [...channels.values()]) {
			if (channel.ownerId === ownerId) dispose(channel)
		}
	}

	function ownedChannel(channelId: string, ownerId: number | undefined): CollabChannelState | null {
		const channel = channels.get(channelId)
		return channel && channel.ownerId === ownerId ? channel : null
	}

	async function collabKey(vaultId: string): Promise<Uint8Array | null> {
		const encoded = await loadVaultKey(vaultId)
		if (!encoded) {
			collabKeys.delete(vaultId)
			return null
		}
		const cached = collabKeys.get(vaultId)
		if (cached?.encoded === encoded) return cached.key
		const key = deriveCollabKey(decodeVek(encoded))
		collabKeys.set(vaultId, { encoded, key })
		return key
	}

	async function collabEnabled(serverUrl: string): Promise<boolean> {
		const cached = collabFeature.get(serverUrl)
		if (cached && Date.now() - cached.checkedAt < CAPABILITY_TTL_MS) return cached.enabled
		try {
			const capabilities = await getCapabilities(serverUrl)
			collabFeature.set(serverUrl, { enabled: capabilities.features.collab, checkedAt: Date.now() })
			return capabilities.features.collab
		} catch {
			return cached?.enabled ?? true
		}
	}

	function ticketFailureReason(error: unknown): CollabCloseReason {
		return error instanceof SyncError && error.status !== null
			? (HTTP_CLOSE_REASONS[error.status] ?? "network")
			: "network"
	}

	function sendFrame(channel: CollabChannelState, frame: Uint8Array<ArrayBuffer> | string): void {
		const socket = channel.socket
		if (!socket || socket.readyState !== WebSocket.OPEN) return
		socket.send(frame)
	}

	function withServerAvatar(peer: CollabPeer, serverUrl: string): CollabPeer {
		return { ...peer, avatarUrl: absoluteUrl(serverUrl, peer.avatarUrl) }
	}

	function withAbsoluteAvatars<T extends CollabChannelEvent>(event: T, serverUrl: string): T {
		if (event.type === "peer-joined")
			return { ...event, peer: withServerAvatar(event.peer, serverUrl) }
		if (event.type !== "welcome") return event
		const { welcome } = event
		return {
			...event,
			welcome: {
				...welcome,
				self: withServerAvatar(welcome.self, serverUrl),
				peers: welcome.peers.map((peer) => withServerAvatar(peer, serverUrl)),
			},
		}
	}

	function handleMessage(channel: CollabChannelState, data: unknown): void {
		if (typeof data === "string") {
			const message = parseControlMessage(data)
			if (!message || message.type === "ping") return
			emit(channel, withAbsoluteAvatars(message, channel.serverUrl))
			return
		}
		if (!(data instanceof ArrayBuffer)) return
		const frame = decodeServerFrame(new Uint8Array(data))
		if (!frame) return
		try {
			const payload = openCollabPayload(channel.key, channel.vaultId, frame.payload)
			emit(channel, { type: "frame", op: frame.op, sender: frame.sender, payload })
		} catch {
			if (channel.decryptFailureLogged) return
			channel.decryptFailureLogged = true
			console.warn(`[collab] dropped undecryptable frames on vault ${channel.vaultId}`)
		}
	}

	function connect(channel: CollabChannelState, url: string): void {
		let socket: WebSocket
		try {
			socket = new WebSocket(url)
		} catch {
			finish(channel, CLOSE_NETWORK, "network")
			return
		}
		socket.binaryType = "arraybuffer"
		channel.socket = socket
		socket.addEventListener("message", (event) => {
			if (channel.socket === socket) handleMessage(channel, event.data)
		})
		socket.addEventListener("close", (event) => {
			if (channel.socket !== socket) return
			channel.socket = null
			finish(channel, event.code, CLOSE_REASONS[event.code] ?? "network")
		})
	}

	return {
		closeOwnerChannels,
		availability: async (vaultId: string): Promise<CollabAvailability> => {
			const serverUrl = getServerUrl()
			if (!serverUrl || !(await isSignedIn(serverUrl))) return "signed-out"
			if (!(await collabEnabled(serverUrl))) return "feature-disabled"
			return (await loadVaultKey(vaultId)) ? "ready" : "locked"
		},
		open: async (
			channelId: string,
			vaultId: string,
			roomPath: string,
			owner: CollabChannelOwner,
		): Promise<void> => {
			if (channels.has(channelId)) throw new Error("Collaboration channel already open")
			const key = await collabKey(vaultId)
			if (!key) throw new Error("Unlock this vault before collaborating")
			const channel: CollabChannelState = {
				id: channelId,
				owner,
				ownerId: owner.id,
				vaultId,
				serverUrl: "",
				key,
				socket: null,
				closed: false,
				decryptFailureLogged: false,
			}
			channels.set(channelId, channel)
			let url: string
			try {
				const api = await client()
				channel.serverUrl = api.serverUrl
				const { ticket } = await createCollabTicket(api, vaultId, roomPath)
				url = collabSocketUrl(api.serverUrl, vaultId, roomPath, ticket)
			} catch (error) {
				finish(channel, CLOSE_NETWORK, ticketFailureReason(error))
				return
			}
			if (!channel.closed) connect(channel, url)
		},
		send: async (
			channelId: string,
			ownerId: number | undefined,
			op: CollabFrameOp,
			payload: Uint8Array,
		): Promise<void> => {
			const channel = ownedChannel(channelId, ownerId)
			if (!channel) return
			const frame = encodeClientFrame(op, sealCollabPayload(channel.key, channel.vaultId, payload))
			if (frame.length > COLLAB_MAX_FRAME_BYTES) {
				finish(channel, CLOSE_TOO_LARGE, "too-large")
				return
			}
			sendFrame(channel, frame)
		},
		compact: async (
			channelId: string,
			ownerId: number | undefined,
			state: Uint8Array,
			upTo: number,
		): Promise<void> => {
			const channel = ownedChannel(channelId, ownerId)
			if (!channel) return
			const message = encodeCompactMessage(
				sealCollabPayload(channel.key, channel.vaultId, state),
				upTo,
			)
			if (message.length > COLLAB_MAX_FRAME_BYTES) {
				console.warn(`[collab] skipped oversized compaction on vault ${channel.vaultId}`)
				return
			}
			sendFrame(channel, message)
		},
		close: async (channelId: string, ownerId: number | undefined): Promise<void> => {
			const channel = ownedChannel(channelId, ownerId)
			if (channel) dispose(channel)
		},
	}
}

export type CollabTransport = ReturnType<typeof createCollabTransport>
