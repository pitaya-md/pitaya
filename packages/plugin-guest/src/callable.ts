type Constructor = abstract new (...args: never[]) => object

/**
 * Lets a class run without `new`. Classes compiled to ES5 call their base as `Base.apply(this)`,
 * and some built-in constructors allow it by specification.
 */
export function callable<Class extends Constructor>(type: Class): Class {
	return new Proxy(type, {
		apply(target, receiver: object | undefined, args) {
			const derived = receiver?.constructor
			const isSubclass = typeof derived === "function" && receiver instanceof target
			return Reflect.construct(target, args, isSubclass ? derived : target)
		},
	})
}
