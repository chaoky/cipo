+++
id = "pay"
kind = "agent"
title = "Checkout"
parent = "root"
order = 1
edges = [
  { to = "dev", kind = "needs" },
  { to = "cart", kind = "needs" },
  { to = "card", kind = "needs" },
]
+++
Add card payments to the checkout
