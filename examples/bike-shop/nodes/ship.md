+++
id = "ship"
kind = "terminal"
title = "Deploy"
parent = "root"
order = 17
edges = [
  { to = "paytest", kind = "needs" },
]
+++
sh scripts/deploy.sh
