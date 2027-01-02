---
tags: [math/calculus, exam]
---
The derivative is the slope of a curve at one point, found with a [[Limits|limit]].

$$
f'(x) = \lim_{h \to 0} \frac{f(x + h) - f(x)}{h}
$$

![[tangent.png|560]]

## Rules

| Rule | Function | Derivative |
| --- | --- | --- |
| Power | $x^n$ | $n x^{n-1}$ |
| Product | $f g$ | $f' g + f g'$ |
| Chain | $f(g(x))$ | $f'(g(x))\, g'(x)$ |
| Exponential | $e^x$ | $e^x$ |

> [!example] Try it
> For $f(x) = x^2$ the slope at $x = 3$ is $f'(3) = 6$.

## Check it with code

```python
def slope(f, x, h=1e-6):
    return (f(x + h) - f(x - h)) / (2 * h)

print(round(slope(lambda x: x**2, 3), 4))  # 6.0
```

- [ ] Exercises 12 to 20
- [ ] Prove the product rule without notes

[[Isaac Newton]] and Leibniz found this independently. See also [[Taylor series]].
