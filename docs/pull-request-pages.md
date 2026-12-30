# Pull request pages

Every pull request gets one page (a claude.ai artifact), which is where Leo reviews it from. The pull request's
own description stays a short overview and links the page.

## What's on the page, top to bottom

1. A title and one or two sentences on what changes for the person using Cipó, with a link to the pull request.
2. **The demo**: the browser mock with the change, in a frame of its own.
   - It loads with the page. No cover, blur or "click to start".
   - It spans the full width of the page's column, and nothing else shares its row: no text, pictures or
     buttons beside it.
3. **Try it**: the steps that show the change, below the demo, one click or key to a line.
4. **Why it looks and behaves this way**: the design decisions, from the point of view of the person using it.
5. **Technical overview**, at the bottom and short: the key decisions in the code, and other ways to get a similar
   result with why this one was picked.

Pictures from `mock/shot.sh` can go below Try it, for when the demo doesn't start. They never sit beside it.

## Making it

1. **Start from `mock/pull-request-page/`.** Its demo frame and the script under it keep the window inside the
   page at every width: the window can't be laid out below 560 × 320 (`min-width` and `min-height` in
   `AppWindow.slint`), so in a smaller frame the script lays it out at that size and scales it down. Change the
   page's words and look, not that frame.
2. **Build the demo from the branch merged with current main**, never from the branch alone or an old build.
   Main's `mock/web/index.html` is what makes the window fill its frame and follow resizes; an older copy draws
   it at a fixed 1280 × 800, which is what overflowed the pages of PR 13 and PR 16. Either:
   - merge main into a local copy of the branch, run `mock/build.sh` and copy all of `mock/dist` into `demo/`, or
   - take the build that CI made, where your network can download GitHub's artifacts: the newest
     `mock-demo-pr-<number>` from `gh api "repos/chaoky/cipo/actions/artifacts?name=mock-demo-pr-<number>"`,
     unzipped into `demo/`. It's built from the merge with main, the same as the demo on GitHub Pages, and its
     `label.txt` says which commit. If main has moved since, run the "Mock demos, build" workflow again first.
3. **Keep the UI inside the window at small sizes.** Anything the change adds, such as a panel, a menu or a
   dialog, has to fit in a 560 × 320 window. When its content is taller or wider than the space it gets, it
   scrolls inside itself; it is never cut off at the window's edge or drawn past it.
4. **Run `mock/check-pull-request-page.sh <page folder>`.** It catches a demo older than main, a missing file, a
   page without the demo frame and leftover `FILL IN` parts.

## Looking at it before calling it done

The checks above are about files. Also look at the demo drawn, at a few sizes:

- **Pictures without a browser:** `CIPO_MOCK_SHOT_WINDOW_SIZE=560x320 mock/shot.sh shots-560x320`, and the same
  at `900x560` and the default 1280 × 800. The folder is inside `mock/`. Check that what the change adds is
  whole and inside the window in each. Add a step to `src/bin/shot.rs` if none shows the change.
- **In a browser:** the demo on GitHub Pages, `https://chaoky.github.io/cipo/pr-<number>/`, is the same build. Look
  at it at about 560, 900 and 1400 pixels wide. Where a browser can open the page itself, look at that too.

If you couldn't see it drawn, at any size, say so plainly in the report and on the page, and say which checks did run.

## When it's ready for review

Report the page's link and the pull request's link together, so Leo can review from the chat.
