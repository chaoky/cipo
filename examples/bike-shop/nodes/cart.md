+++
id = "cart"
kind = "agent"
title = "Cart totals bug"
parent = "pay"
order = 2
summary = "current"
+++
## About
Totals were wrong when a discount and a delivery fee applied together.

## Where it stopped
The fix is written and its **tests pass**. Rounding is still off by a penny in one case:

```
2 x 9.99, 15% off
expected 16.98, got 16.99
```

## What's next
- [ ] Choose whether to round each line or the final total
- [ ] Tell [Checkout](node:pay) when it's settled

## Decisions
- **Discount before delivery**, because delivery is never discounted
- Money stays in whole pence. Decimals caused the first bug

## Files
- `src/cart/total.ts`
- `tests/total.test.ts`
