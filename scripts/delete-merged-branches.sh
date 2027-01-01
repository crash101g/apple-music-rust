#!/usr/bin/env bash
# Deletes the branches of this repository whose work is already in main.
#
# A branch is deleted only if no open pull request uses it and either
#   - its last commit is in main, and it was used: it had a pull request, or
#     its work came into main through a merge; or
#   - a pull request into main was merged (squash or rebase) from that very commit.
# A branch just created from main, or with commits main doesn't have, is kept.
#
# Needs a full clone, `gh` with a token in GH_TOKEN, and GITHUB_REPOSITORY.
# DRY_RUN=true only lists what would be deleted.
set -euo pipefail

repo=${GITHUB_REPOSITORY:?}
owner=${repo%%/*}

pulls() { gh api -X GET "repos/$repo/pulls" -f per_page=100 "$@"; }

git fetch --quiet --prune origin
# The commits main itself went through: a branch pointing at one of them has nothing of its own.
trunk=$(git rev-list --first-parent origin/main)

git for-each-ref refs/remotes/origin --format='%(refname:lstrip=3) %(objectname)' |
while read -r branch sha; do
    case $branch in HEAD | main) continue ;; esac

    open_from=$(pulls -f state=open -f head="$owner:$branch" --jq length)
    open_into=$(pulls -f state=open -f base="$branch" --jq length)
    if [ "$open_from" != 0 ] || [ "$open_into" != 0 ]; then
        echo "keep    $branch (open pull request)"
        continue
    fi

    closed=$(pulls -f state=closed -f head="$owner:$branch" \
        --jq '.[] | "\(.head.sha) \(.base.ref) \(.merged_at != null)"')

    if git merge-base --is-ancestor "$sha" origin/main; then
        if [ -z "$closed" ] && grep -qx "$sha" <<<"$trunk"; then
            echo "keep    $branch (no commits of its own yet)"
            continue
        fi
    elif ! grep -qx "$sha main true" <<<"$closed"; then
        echo "keep    $branch (has work that is not in main)"
        continue
    fi

    if [ "${DRY_RUN:-false}" = true ]; then
        echo "would delete $branch ($sha)"
    # The lease refuses the delete if someone pushed to the branch in the meantime.
    elif git push --quiet --force-with-lease="refs/heads/$branch:$sha" origin ":refs/heads/$branch" </dev/null; then
        echo "deleted $branch ($sha)"
    else
        echo "::warning::could not delete $branch"
    fi
done
