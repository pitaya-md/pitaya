/**
 * What the code of a module calls for what JavaScript has no operator for. An i64 is two numbers of
 * 32 bits, because a `BigInt` for each would be many times slower. A function that gives one returns
 * the low half and leaves the high half in `high`.
 */

export class RuntimeError extends Error {
	override name = "RuntimeError"
}

const scratch = new DataView(new ArrayBuffer(8))
const two32 = 4294967296

export const numbers = {
	high: 0,

	trap(reason: string): never {
		throw new RuntimeError(reason)
	},

	/** Gives the low half of a `BigInt` and leaves the high one. */
	split(value: bigint): number {
		numbers.high = Number(BigInt.asIntN(32, value >> 32n))
		return Number(BigInt.asIntN(32, value))
	},

	join(low: number, high: number): bigint {
		return (BigInt(high) << 32n) | BigInt(low >>> 0)
	},

	joinUnsigned(low: number, high: number): bigint {
		return (BigInt(high >>> 0) << 32n) | BigInt(low >>> 0)
	},

	divide(one: number, other: number): number {
		if (other === 0) numbers.trap("divide by zero")
		if (other === -1 && one === -2147483648) numbers.trap("integer overflow")
		return (one / other) | 0
	},

	divideUnsigned(one: number, other: number): number {
		if (other === 0) numbers.trap("divide by zero")
		return ((one >>> 0) / (other >>> 0)) | 0
	},

	rest(one: number, other: number): number {
		if (other === 0) numbers.trap("remainder by zero")
		return (one % other) | 0
	},

	restUnsigned(one: number, other: number): number {
		if (other === 0) numbers.trap("remainder by zero")
		return ((one >>> 0) % (other >>> 0)) | 0
	},

	trailingZeros(value: number): number {
		return value === 0 ? 32 : 31 - Math.clz32(value & -value)
	},

	ones(value: number): number {
		let bits = value - ((value >>> 1) & 0x55555555)
		bits = (bits & 0x33333333) + ((bits >>> 2) & 0x33333333)
		return Math.imul((bits + (bits >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24
	},

	multiply64(low: number, high: number, otherLow: number, otherHigh: number): number {
		const a = low & 0xffff
		const b = low >>> 16
		const c = otherLow & 0xffff
		const d = otherLow >>> 16
		const ad = a * d
		const middle = b * c + ((a * c) >>> 16) + (ad & 0xffff)
		numbers.high =
			(b * d +
				(ad >>> 16) +
				Math.floor(middle / 65536) +
				Math.imul(low, otherHigh) +
				Math.imul(high, otherLow)) |
			0
		return Math.imul(low, otherLow)
	},

	divide64(low: number, high: number, otherLow: number, otherHigh: number): number {
		if ((otherLow | otherHigh) === 0) numbers.trap("divide by zero")
		const [one, other] = [numbers.join(low, high), numbers.join(otherLow, otherHigh)]
		if (other === -1n && one === -(1n << 63n)) numbers.trap("integer overflow")
		return numbers.split(one / other)
	},

	divideUnsigned64(low: number, high: number, otherLow: number, otherHigh: number): number {
		if ((otherLow | otherHigh) === 0) numbers.trap("divide by zero")
		if (high >>> 21 === 0 && otherHigh === 0) {
			const quotient = Math.floor((high * two32 + (low >>> 0)) / (otherLow >>> 0))
			numbers.high = (quotient / two32) | 0
			return quotient | 0
		}
		const one = numbers.joinUnsigned(low, high)
		return numbers.split(one / numbers.joinUnsigned(otherLow, otherHigh))
	},

	rest64(low: number, high: number, otherLow: number, otherHigh: number): number {
		if ((otherLow | otherHigh) === 0) numbers.trap("remainder by zero")
		return numbers.split(numbers.join(low, high) % numbers.join(otherLow, otherHigh))
	},

	restUnsigned64(low: number, high: number, otherLow: number, otherHigh: number): number {
		if ((otherLow | otherHigh) === 0) numbers.trap("remainder by zero")
		if (high >>> 21 === 0 && otherHigh === 0) {
			numbers.high = 0
			return ((high * two32 + (low >>> 0)) % (otherLow >>> 0)) | 0
		}
		const one = numbers.joinUnsigned(low, high)
		return numbers.split(one % numbers.joinUnsigned(otherLow, otherHigh))
	},

	shiftLeft64(low: number, high: number, count: number): number {
		const by = count & 63
		if (by === 0) {
			numbers.high = high
			return low
		}
		if (by >= 32) {
			numbers.high = low << (by - 32)
			return 0
		}
		numbers.high = (high << by) | (low >>> (32 - by))
		return low << by
	},

	shiftRight64(low: number, high: number, count: number): number {
		const by = count & 63
		numbers.high = by >= 32 ? high >> 31 : high >> by
		if (by === 0) return low
		return by >= 32 ? high >> (by - 32) : (low >>> by) | (high << (32 - by))
	},

	shiftRightUnsigned64(low: number, high: number, count: number): number {
		const by = count & 63
		numbers.high = by >= 32 ? 0 : (high >>> by) | 0
		if (by === 0) return low
		return by >= 32 ? (high >>> (by - 32)) | 0 : (low >>> by) | (high << (32 - by))
	},

	turnLeft64(low: number, high: number, count: number): number {
		const by = count & 63
		const isSwapped = by >= 32
		const [first, second] = isSwapped ? [high, low] : [low, high]
		const rest = by & 31
		if (rest === 0) {
			numbers.high = second
			return first
		}
		numbers.high = (second << rest) | (first >>> (32 - rest))
		return (first << rest) | (second >>> (32 - rest))
	},

	leadingZeros64(low: number, high: number): number {
		return high === 0 ? 32 + Math.clz32(low) : Math.clz32(high)
	},

	trailingZeros64(low: number, high: number): number {
		return low === 0 ? 32 + numbers.trailingZeros(high) : numbers.trailingZeros(low)
	},

	float64Of(low: number, high: number): number {
		return high * two32 + (low >>> 0)
	},

	float64OfUnsigned(low: number, high: number): number {
		return (high >>> 0) * two32 + (low >>> 0)
	},

	/** Rounds once: a `float64` between that lost bits keeps an odd last bit instead. */
	float32Of(low: number, high: number): number {
		return Math.fround(numbers.float64Of(numbers.sticky(low, high), high))
	},

	float32OfUnsigned(low: number, high: number): number {
		return Math.fround(numbers.float64OfUnsigned(numbers.sticky(low, high), high))
	},

	sticky(low: number, high: number): number {
		const isExact = high >= -0x200000 && high < 0x200000
		return isExact || (low & 0xfff) === 0 ? low : (low & ~0xfff) | 0x800
	},

	/** Cuts a float to an integer in a range, or traps. */
	whole(value: number, low: number, high: number): number {
		if (Number.isNaN(value)) numbers.trap("invalid conversion to integer")
		const whole = Math.trunc(value)
		if (whole < low || whole > high) numbers.trap("integer overflow")
		return whole | 0
	},

	wholeWithin(value: number, low: number, high: number): number {
		if (Number.isNaN(value)) return 0
		return Math.min(Math.max(Math.trunc(value), low), high) | 0
	},

	whole64(value: number): number {
		if (Number.isNaN(value)) numbers.trap("invalid conversion to integer")
		if (value < -(2 ** 63) || value >= 2 ** 63) numbers.trap("integer overflow")
		return numbers.split(BigInt(Math.trunc(value)))
	},

	wholeUnsigned64(value: number): number {
		if (Number.isNaN(value)) numbers.trap("invalid conversion to integer")
		if (value <= -1 || value >= 2 ** 64) numbers.trap("integer overflow")
		return numbers.split(BigInt(Math.trunc(value)))
	},

	wholeWithin64(value: number): number {
		if (Number.isNaN(value)) return numbers.split(0n)
		if (value >= 2 ** 63) return numbers.split((1n << 63n) - 1n)
		return numbers.split(value < -(2 ** 63) ? -(1n << 63n) : BigInt(Math.trunc(value)))
	},

	wholeWithinUnsigned64(value: number): number {
		if (Number.isNaN(value) || value < 0) return numbers.split(0n)
		return numbers.split(value >= 2 ** 64 ? (1n << 64n) - 1n : BigInt(Math.trunc(value)))
	},

	/** Rounds to the nearest whole number, and halves to the even one. */
	nearest(value: number): number {
		if (!Number.isFinite(value) || Math.abs(value) >= 2 ** 52) return value
		const floor = Math.floor(value)
		const rest = value - floor
		const rounded = rest < 0.5 || (rest === 0.5 && floor % 2 === 0) ? floor : floor + 1
		return rounded === 0 && (value < 0 || Object.is(value, -0)) ? -0 : rounded
	},

	withSign(value: number, sign: number): number {
		const isNegative = sign < 0 || Object.is(sign, -0)
		return isNegative ? -Math.abs(value) : Math.abs(value)
	},

	bitsOfFloat32(value: number): number {
		scratch.setFloat32(0, value)
		return scratch.getInt32(0)
	},

	float32OfBits(bits: number): number {
		scratch.setInt32(0, bits)
		return scratch.getFloat32(0)
	},

	bitsOfFloat64(value: number): number {
		scratch.setFloat64(0, value)
		numbers.high = scratch.getInt32(0)
		return scratch.getInt32(4)
	},

	float64OfBits(low: number, high: number): number {
		scratch.setInt32(0, high)
		scratch.setInt32(4, low)
		return scratch.getFloat64(0)
	},
}

export type Numbers = typeof numbers
