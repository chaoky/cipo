+++
kind = "agent"
title = "Checkout"
edges = [
  { to = "cart", kind = "branches" },
  { to = "card", kind = "branches" },
  { to = "mail", kind = "branches" },
  { to = "paynote", kind = "branches" },
  { to = "paytest", kind = "branches" },
  { to = "dev", kind = "depends on" },
  { to = "cart", kind = "depends on" },
  { to = "card", kind = "depends on" },
]
+++
