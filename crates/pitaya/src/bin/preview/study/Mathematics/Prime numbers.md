---
tags: [math/numbers]
---
A prime has exactly two divisors: 1 and itself.

> [!question]- Is there a last one?
> No. Multiply all the primes you know and add 1. None of them divides the result, so there is always
> another one. Euclid wrote this down in [[Ancient Greece]].

## Find them

```rust
fn is_prime(n: u64) -> bool {
    n > 1 && (2..).take_while(|d| d * d <= n).all(|d| n % d != 0)
}
```

About $n / \ln n$ of the numbers up to $n$ are prime.
