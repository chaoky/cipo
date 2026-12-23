+++
id = "stock"
kind = "agent"
title = "Stock sync"
parent = "root"
order = 13
edges = [
  { to = "feed", kind = "needs" },
]
+++
Import stock levels from the supplier every hour
