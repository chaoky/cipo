#!/usr/bin/env bash
# Puts one built mock (mock/dist, from mock/build.sh) on the repository's `gh-pages` branch, in a
# folder of its own, so GitHub Pages serves it at https://<owner>.github.io/<repo>/<folder>/.
# The branch holds nothing but built mocks and the index that lists them.
#
#   mock/publish-to-github-pages.sh publish <folder> <built-mock-dir> <label>
#   mock/publish-to-github-pages.sh remove <folder>
#
# <folder> is `main` or `pr-<number>`. <label> is the line the index shows for it, like the PR's title.
# CI runs this from .github/workflows/mock-demos-on-github-pages.yml; it works the same by hand.
# Two runs can publish at once, so a push that loses the race starts again from the newer branch.
set -euo pipefail

pages_branch=gh-pages
action=${1:?publish or remove}
folder=${2:?the folder on the site, like pr-13}
[[ $folder =~ ^(main|pr-[0-9]+)$ ]] || { echo "The folder must be main or pr-<number>, not $folder" >&2; exit 2; }

main() {
    local repository_root remote_url attempt
    repository_root=$(git rev-parse --show-toplevel)
    remote_url=$(git -C "$repository_root" remote get-url origin)
    for attempt in 1 2 3 4 5; do
        site_checkout=$(mktemp -d)
        check_out_pages_branch "$remote_url" "$site_checkout"
        change_site "$site_checkout" "${@:3}"
        if commit_and_push "$site_checkout"; then
            rm -rf "$site_checkout"
            return
        fi
        echo "Someone else published at the same time; trying again ($attempt of 5)" >&2
        rm -rf "$site_checkout"
        sleep $((attempt * 3))
    done
    echo "Could not publish $folder after 5 tries" >&2
    exit 1
}

# The pages branch as it is now, or a new empty one if it doesn't exist yet.
check_out_pages_branch() {
    local remote_url=$1 site_checkout=$2
    local found=0
    git ls-remote --exit-code --heads "$remote_url" "$pages_branch" >/dev/null || found=$?
    if ((found == 0)); then
        git clone --quiet --depth 1 --branch "$pages_branch" "$remote_url" "$site_checkout"
    elif ((found == 2)); then
        git init --quiet "$site_checkout"
        git -C "$site_checkout" checkout --quiet --orphan "$pages_branch"
        git -C "$site_checkout" remote add origin "$remote_url"
    else
        echo "Could not reach $remote_url to look for $pages_branch" >&2
        exit 1
    fi
}

change_site() {
    local site_checkout=$1
    case $action in
    publish) copy_built_mock_into_site "$site_checkout" "${2:?the built mock folder}" "${3:?a label for the index}" ;;
    remove) rm -rf "${site_checkout:?}/$folder" ;;
    *) echo "Unknown action $action: publish or remove" >&2; exit 2 ;;
    esac
    # No Jekyll: the files are served exactly as they are.
    touch "$site_checkout/.nojekyll"
    write_index_of_published_demos "$site_checkout"
}

copy_built_mock_into_site() {
    local site_checkout=$1 built_mock_dir=$2 label=$3
    [[ -f $built_mock_dir/index.html && -f $built_mock_dir/cipo_mock_bg.wasm ]] ||
        { echo "$built_mock_dir has no built mock: run mock/build.sh first" >&2; exit 2; }
    rm -rf "${site_checkout:?}/$folder"
    mkdir -p "$site_checkout/$folder"
    cp "$built_mock_dir/index.html" "$built_mock_dir/cipo_mock.js" "$built_mock_dir/cipo_mock_bg.wasm" \
        "$site_checkout/$folder/"
    # What the index shows for this folder, and which commit it was built from: BUILT_FROM if set,
    # like "1a2b3c4 with main" for a pull request merged with main, otherwise the checked-out commit.
    printf '%s\n%s\n' "$label" "${BUILT_FROM:-$(git rev-parse --short HEAD)}" >"$site_checkout/$folder/label.txt"
}

# index.html at the site's root: a link to every published mock, main first, then the PRs by number.
write_index_of_published_demos() {
    python3 -I - "$1" <<'PYTHON'
import html, pathlib, re, sys

site = pathlib.Path(sys.argv[1])
def order(folder):
    number = re.fullmatch(r"pr-(\d+)", folder.name)
    return (1, int(number.group(1))) if number else (0, 0)
rows = []
for folder in sorted((f for f in site.iterdir() if (f / "label.txt").is_file()), key=order):
    label, commit = ((folder / "label.txt").read_text().splitlines() + ["", ""])[:2]
    name = "main" if folder.name == "main" else "PR " + folder.name[3:]
    rows.append(
        f'<li><a href="{folder.name}/"><b>{html.escape(name)}</b> {html.escape(label)}</a>'
        f' <span>built from {html.escape(commit)}</span></li>'
    )
(site / "index.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Cipó mock demos</title>
<style>
body{{margin:0;padding:32px;background:#3d0c22;color:#ffdfe5;font:16px/1.5 system-ui,sans-serif}}
a{{color:#ffdfe5}} li{{margin:6px 0}} span{{opacity:.7;font-size:14px}}
</style></head><body>
<h1>Cipó mock demos</h1>
<p>The browser mock of Cipó's window, built from main and from each open pull request. Rex and the agents are made up.</p>
<ul>
{chr(10).join(rows)}
</ul>
</body></html>
""")
PYTHON
}

commit_and_push() {
    local site_checkout=$1
    git -C "$site_checkout" add --all
    if git -C "$site_checkout" diff --cached --quiet; then
        echo "Nothing changed on $pages_branch"
        return 0
    fi
    git -C "$site_checkout" commit --quiet -m "$action $folder"
    git -C "$site_checkout" push --quiet origin "HEAD:$pages_branch"
}

main "$@"
