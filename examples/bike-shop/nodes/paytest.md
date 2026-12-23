+++
id = "paytest"
kind = "terminal"
title = "Payment tests"
parent = "pay"
order = 6
edges = [
  { to = "dev", kind = "needs" },
]
+++
sh scripts/test-payments.sh
