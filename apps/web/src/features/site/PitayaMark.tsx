const markSrcSet = [64, 128, 192]
	.map((width) => `/brand/pitaya-mark-${width}.webp ${width}w`)
	.join(", ")

export function PitayaMark({ className, size = 30 }: { className?: string; size?: number }) {
	return (
		<img
			className={["block", className].filter(Boolean).join(" ")}
			src="/brand/pitaya-mark-128.webp"
			srcSet={markSrcSet}
			sizes={`${size}px`}
			width={size}
			height={size}
			decoding="async"
			alt=""
		/>
	)
}
