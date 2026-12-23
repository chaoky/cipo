+++
id = "find"
kind = "agent"
title = "Search ranking"
parent = "root"
order = 19
summary = "current"
edges = [
  { to = "content", kind = "needs" },
]
+++
## About
Why the shop is hard to find in local search.

## Where it stopped
Found missing page titles and opening hours.

## What's next
- [ ] Add page titles
- [ ] Add opening hours
- [ ] Check again in two weeks

## Decisions
- **Local searches first**, because most customers live nearby
- No paid ads until the pages are fixed

## Files
- `src/layout/head.ts`
