import { useState } from "react"
import { Image, Platform, Pressable, StyleSheet, Text, useWindowDimensions, View } from "react-native"

import { DatabaseCellValue } from "@/features/database/DatabaseCells"
import { coverGradient, galleryCardWidth, shownCells } from "@/features/database/databaseFormat"
import { DatabaseRowMenu } from "@/features/database/DatabaseRowMenu"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { useGalleryPictures } from "@/features/database/useGalleryPictures"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { DatabasePage, DatabaseRow } from "@/platform/databases"

const IS_IOS = Platform.OS === "ios"
const PAGE_PADDING = 16
const GAP = 12

function CardCover({ picture, row }: { picture: string | undefined; row: DatabaseRow }) {
	const { colors } = useMobileColors()
	const [failed, setFailed] = useState<string | null>(null)
	if (picture && picture !== failed) {
		return (
			<Image
				accessibilityIgnoresInvertColors
				fadeDuration={0}
				onError={() => setFailed(picture)}
				resizeMethod="resize"
				resizeMode="cover"
				source={{ uri: picture }}
				style={[styles.cover, { backgroundColor: colors.fill }]}
			/>
		)
	}
	return (
		<View
			style={[
				styles.cover,
				styles.words,
				{ experimental_backgroundImage: coverGradient(row.tint, colors) },
			]}
		>
			<Text numberOfLines={4} style={[styles.coverText, { color: colors.label }]}>
				{row.excerpt}
			</Text>
		</View>
	)
}

function CardBody({ page, row }: { page: DatabasePage; row: DatabaseRow }) {
	const { colors } = useMobileColors()
	return (
		<View style={styles.body}>
			<Text numberOfLines={1} style={[styles.title, { color: colors.label }]}>
				{row.title}
			</Text>
			<Text numberOfLines={2} style={[styles.excerpt, { color: colors.secondaryLabel }]}>
				{row.excerpt}
			</Text>
			<View style={styles.values}>
				{shownCells(page, row).map(({ cell, key }) => (
					<DatabaseCellValue cell={cell} key={key} small />
				))}
			</View>
		</View>
	)
}

export function DatabaseGalleryView({ database }: { database: OpenDatabase }) {
	const { colors } = useMobileColors()
	const { width: windowWidth } = useWindowDimensions()
	const { page } = database
	const pictures = useGalleryPictures(page)
	const width = galleryCardWidth(windowWidth - 2 * PAGE_PADDING, GAP)

	return (
		<View style={styles.grid}>
			{page.rows.map((row) => (
				// The menu of the iPhone puts a view of its own around the card, so the width is out here.
				<View key={row.path} style={{ width }}>
					<DatabaseRowMenu database={database} row={row}>
						{(handlers) => (
							<Pressable
								accessibilityLabel={row.title}
								accessibilityRole="button"
								android_ripple={{ color: colors.hover }}
								onLongPress={handlers.onLongPress}
								onPress={handlers.onPress}
								style={[
									styles.card,
									{
										backgroundColor: colors.elevated,
										borderColor: colors.borderSubtle,
										width,
									},
								]}
							>
								<CardCover picture={pictures.get(row.path)} row={row} />
								<CardBody page={page} row={row} />
							</Pressable>
						)}
					</DatabaseRowMenu>
				</View>
			))}
		</View>
	)
}

const styles = StyleSheet.create({
	body: {
		gap: 6,
		padding: 14,
	},
	card: {
		borderCurve: "continuous",
		borderRadius: 12,
		borderWidth: 1,
		overflow: "hidden",
	},
	cover: {
		height: 112,
		width: "100%",
	},
	coverText: {
		fontSize: 13,
		fontWeight: "500",
		lineHeight: 20,
	},
	excerpt: {
		fontSize: 12,
		height: 36,
		lineHeight: 18,
	},
	grid: {
		flexDirection: "row",
		flexWrap: "wrap",
		gap: GAP,
		paddingHorizontal: PAGE_PADDING,
		paddingVertical: 8,
	},
	title: {
		fontSize: IS_IOS ? 16 : 15,
		fontWeight: "600",
		lineHeight: 20,
	},
	values: {
		alignItems: "center",
		columnGap: 8,
		flexDirection: "row",
		flexWrap: "wrap",
		height: 24,
		overflow: "hidden",
	},
	words: {
		padding: 16,
	},
})
