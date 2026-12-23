+++
id = "mail"
kind = "agent"
title = "Email receipts"
parent = "pay"
order = 4
summary = "current"
edges = [
  { to = "card", kind = "needs" },
]
+++
## About
Sending a receipt after each order.

## Where it stopped
The template is ready. **Nothing sends yet.**

## What's next
- [x] Write the template
- [ ] Connect it once [Card provider setup](node:card) is finished

## Decisions
- **Plain HTML, no images**, so receipts open in every mail app
- Send when the order ships, to match [Payment decisions](node:paynote)

## Files
- `src/mail/receipt.html`
