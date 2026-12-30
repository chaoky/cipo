#!/usr/bin/env bash
# Puts together the GitHub Pages site of mock demos in <site-dir>: the newest build of main and of
# every open pull request, each from the artifact that .github/workflows/mock-demos-build.yml
# uploaded, in a folder of its own (main/, pr-13/, …), and an index that links them.
#
#   GH_TOKEN=… GITHUB_REPOSITORY=owner/repo mock/collect-demos-into-pages-site.sh <site-dir>
#
# .github/workflows/mock-demos-deploy.yml runs this and deploys the folder. Nothing is kept in git:
# a closed pull request's demo is gone at the next deploy, because only open ones are collected.
set -euo pipefail

site=${1:?the folder to put the site in}
repository=${GITHUB_REPOSITORY:?owner/repo}

main() {
    local repository_id folder
    repository_id=$(gh api "repos/$repository" --jq .id)
    mkdir -p "$site"
    for folder in main $(open_pull_request_folders); do
        copy_newest_demo_build "$folder" "$repository_id" || echo "No build of $folder yet: left out"
    done
    write_index_of_demos
}

open_pull_request_folders() {
    gh api "repos/$repository/pulls?state=open&per_page=100" --jq '.[] | "pr-\(.number)"'
}

# The newest unexpired artifact named mock-demo-<folder> from a run in this repository itself.
# A pull request from a fork runs its own copy of the build workflow, so an artifact of its run
# could carry any name; this repository's runs come only from people who can push to it.
copy_newest_demo_build() {
    local folder=$1 repository_id=$2 artifact_id scratch
    artifact_id=$(gh api "repos/$repository/actions/artifacts?name=mock-demo-$folder&per_page=50" --jq \
        "[.artifacts[] | select(.expired | not) | select(.workflow_run.head_repository_id == $repository_id)]
         | sort_by(.created_at) | last | .id // empty")
    [[ -n $artifact_id ]] || return 1
    scratch=$(mktemp -d)
    # Called from an `||`, where bash ignores `set -e`: a build that can't be fetched stops the
    # deploy, so the site that's up stays up rather than losing that demo.
    gh api "repos/$repository/actions/artifacts/$artifact_id/zip" >"$scratch/demo.zip" ||
        { echo "Could not download artifact $artifact_id for $folder" >&2; exit 1; }
    mkdir -p "$site/$folder"
    unzip -q -o "$scratch/demo.zip" -d "$site/$folder" ||
        { echo "Could not unpack artifact $artifact_id for $folder" >&2; exit 1; }
    rm -rf "$scratch"
    echo "$folder: artifact $artifact_id"
}

# index.html at the site's root: a link to every demo, main first, then the pull requests by number.
# Each build's label.txt holds its title and the commit it was built from.
write_index_of_demos() {
    python3 -I - "$site" <<'PYTHON'
import html, pathlib, re, sys

site = pathlib.Path(sys.argv[1])
def order(folder):
    number = re.fullmatch(r"pr-(\d+)", folder.name)
    return (1, int(number.group(1))) if number else (0, 0)
rows = []
for folder in sorted((f for f in site.iterdir() if (f / "label.txt").is_file()), key=order):
    label, built_from = ((folder / "label.txt").read_text().splitlines() + ["", ""])[:2]
    name = "main" if folder.name == "main" else "PR " + folder.name[3:]
    rows.append(
        f'<li><a href="{folder.name}/"><b>{html.escape(name)}</b> {html.escape(label)}</a>'
        f' <span>built from {html.escape(built_from)}</span></li>'
    )
(site / "index.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Cipó mock demos</title>
<style>
body{{margin:0;padding:32px;background:#3d0c22;color:#ffdfe5;font:16px/1.5 system-ui,sans-serif}}
a{{color:#ffdfe5}} li{{margin:6px 0}} span{{opacity:.7;font-size:14px}}
</style></head><body>
<h1>Cipó mock demos</h1>
<p>The browser mock of Cipó's window, built from main and from each open pull request merged with main. Rex and the agents are made up.</p>
<ul>
{chr(10).join(rows)}
</ul>
</body></html>
""")
PYTHON
}

main "$@"
