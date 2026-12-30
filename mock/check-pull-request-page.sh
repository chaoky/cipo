#!/usr/bin/env bash
# Checks a pull request's page folder before it's published, for the mistakes that have made demos
# overflow their frame. docs/pull-request-pages.md has the rules.
#
#   mock/check-pull-request-page.sh <page folder>
#
# It checks the files, not how they draw: look at the demo too, as that file says.
set -euo pipefail

page=${1:?the page folder, with index.html and demo/}
repository_root=$(cd "$(dirname "$0")/.." && pwd)
problems=0

main() {
    check_demo_build_is_complete
    check_demo_shell_is_the_one_on_main
    check_page_keeps_the_demo_frame
    show_what_the_demo_was_built_from
    if ((problems > 0)); then
        echo "$problems problem(s): fix them before publishing." >&2
        exit 1
    fi
    echo "The page's files look right. Now look at the demo at a few sizes."
}

problem() {
    echo "Problem: $*" >&2
    problems=$((problems + 1))
}

check_demo_build_is_complete() {
    local file
    for file in index.html cipo_mock.js cipo_mock_bg.wasm; do
        [[ -s $page/demo/$file ]] || problem "demo/$file is missing. Copy the whole mock build into demo/."
    done
}

# demo/index.html makes the window fill its frame. A copy from before PR 21 draws it at a fixed
# 1280 × 800, which overflows any smaller frame: the build is older than main, or not from this branch.
check_demo_shell_is_the_one_on_main() {
    local main_shell
    main_shell=$(git -C "$repository_root" show origin/main:mock/web/index.html 2>/dev/null ||
        cat "$repository_root/mock/web/index.html")
    [[ -f $page/demo/index.html ]] || return 0
    # The checkout's own copy counts too, for a branch that changes it.
    if ! diff -q <(printf '%s\n' "$main_shell") "$page/demo/index.html" >/dev/null &&
        ! diff -q "$repository_root/mock/web/index.html" "$page/demo/index.html" >/dev/null; then
        problem "demo/index.html isn't main's mock/web/index.html. Build the demo from the branch merged with" \
            "current main, or take the mock-demo-pr-<number> build that CI made."
    fi
}

check_page_keeps_the_demo_frame() {
    grep -q 'data-cipo-demo-frame' "$page/index.html" ||
        problem "index.html has no demo frame. Start from mock/pull-request-page/index.html."
    grep -q 'smallestWindowSize' "$page/index.html" ||
        problem "index.html lacks the script that scales the demo in frames smaller than the window's minimum."
    grep -q 'FILL IN' "$page/index.html" && problem "index.html still has FILL IN parts."
    return 0
}

show_what_the_demo_was_built_from() {
    [[ -f $page/demo/label.txt ]] && echo "The demo says it was built from: $(tail -n 1 "$page/demo/label.txt")"
    return 0
}

main
