import moment from "moment"
import { callable } from "../callable"
import type { HostClient } from "../client"
import { obsidianExports } from "../generated/names"
import type { PlatformInfo } from "../host"
import { nameApi, partialModule } from "../missing"
import { decodeBase64, decodeHex, encodeBase64, encodeHex } from "../web/binary"
import type { Blob } from "../web/blob"
import { App, RenderContext, SecretStorage } from "./app"
import { Component, Events } from "./component"
import * as controls from "./controls"
import { Editor } from "./editor"
import { FileManager } from "./files"
import * as frontmatter from "./frontmatter"
import { livePreviewField } from "./hidden-view"
import { addIcon, getIcon, getIconIds, removeIcon, setIcon, setTooltip } from "./icons"
import { Keymap, Scope, setCommandKey } from "./keymap"
import * as markdown from "./markdown"
import * as metadata from "./metadata"
import { createNetwork } from "./network"
import { getLinkpath, normalizePath, parseLinktext } from "./paths"
import { Plugin } from "./plugin"
import * as popups from "./popups"
import * as search from "./search"
import { SecretComponent } from "./secrets"
import * as settings from "./settings"
import * as suggest from "./suggest"
import { debounce, Tasks } from "./timing"
import * as vault from "./vault"
import * as views from "./views"
import * as workspace from "./workspace"

function compareVersions(left: string, right: string): number {
	const parse = (version: string) =>
		version.split(".").map((part) => Number.parseInt(part, 10) || 0)
	const [first, second] = [parse(left), parse(right)]
	for (let index = 0; index < Math.max(first.length, second.length); index++) {
		const difference = (first[index] ?? 0) - (second[index] ?? 0)
		if (difference !== 0) return difference
	}
	return 0
}

function createPlatform({ os, formFactor }: PlatformInfo) {
	const isMobile = formFactor !== "desktop"
	return {
		isDesktop: !isMobile,
		isMobile,
		isDesktopApp: !isMobile,
		isMobileApp: isMobile,
		isIosApp: os === "ios",
		isAndroidApp: os === "android",
		isPhone: formFactor === "phone",
		isTablet: formFactor === "tablet",
		isMacOS: os === "macos",
		isWin: os === "windows",
		isLinux: os === "linux",
		isSafari: false,
		resourcePathPrefix: "app://pitaya.local/vault/",
	}
}

export function createObsidianModule(client: HostClient, platform: PlatformInfo): object {
	setCommandKey(platform.os === "macos" || platform.os === "ios")
	const { setContent: _setContent, displayTooltip, ...componentClasses } = controls
	const { setCurrentApp: _setApp, currentApp: _app, ...rendering } = markdown
	const { frontmatterText: _text, ...frontmatterHelpers } = frontmatter
	const { MetadataCache, ...metadataHelpers } = metadata
	const classes: Record<string, unknown> = {
		...componentClasses,
		...vault,
		...settings,
		...popups,
		...suggest,
		...views,
		...workspace,
		...rendering,
		App,
		Component,
		Editor,
		Events,
		FileManager,
		Keymap,
		MetadataCache,
		Plugin,
		RenderContext,
		Scope,
		SecretComponent,
		SecretStorage,
		Tasks,
	}
	for (const [name, value] of Object.entries(classes)) {
		if (typeof value !== "function" || !value.prototype) continue
		nameApi(value.prototype, name)
		classes[name] = callable(value as Parameters<typeof callable>[0])
	}
	const known = new Set(obsidianExports)
	const members: Record<string, unknown> = {
		...classes,
		...frontmatterHelpers,
		...metadataHelpers,
		...search,
		...createNetwork(client),
		addIcon,
		apiVersion: platform.obsidianVersion,
		arrayBufferToBase64: encodeBase64,
		arrayBufferToHex: encodeHex,
		base64ToArrayBuffer: decodeBase64,
		debounce,
		displayTooltip,
		getBlobArrayBuffer: (blob: Blob) => blob.arrayBuffer(),
		getIcon,
		getIconIds,
		getLanguage: () => platform.language,
		getLinkpath,
		hexToArrayBuffer: decodeHex,
		moment,
		normalizePath,
		parseLinktext,
		Platform: createPlatform(platform),
		removeIcon,
		requireApiVersion: (version: string) => compareVersions(platform.obsidianVersion, version) >= 0,
		setIcon,
		setTooltip,
	}
	const extra = Object.keys(members).filter((name) => !known.has(name))
	for (const name of extra) delete members[name]
	Object.defineProperty(members, "editorLivePreviewField", {
		get: livePreviewField,
		enumerable: true,
	})
	return partialModule("obsidian", members)
}
