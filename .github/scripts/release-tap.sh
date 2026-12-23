#!/usr/bin/env bash
# Commits <formula> as Formula/lowtide.rb of the Homebrew tap $TAP_REPO and pushes it, over SSH
# with the tap's deploy key ($TAP_DEPLOY_KEY, a write key of that repository only). GitHub's
# host keys come from its API, so the connection never trusts an unknown key. With DRY_RUN=1
# everything but the push happens, and `git push --dry-run` checks that the key may write.
# A tap that has a newer lowtide is left alone.
# Without the key a dry run checks nothing and says so in a warning; a real run fails.
# Usage: release-tap.sh <tag> <formula>
set -euo pipefail

tag=$1
formula=$(realpath "$2")
if [[ -z ${TAP_DEPLOY_KEY:-} && ${DRY_RUN:-} == 1 ]]; then
  echo "::warning title=Homebrew tap not checked::the secret HOMEBREW_TAP_DEPLOY_KEY is not set, so nothing says that a release could update $TAP_REPO; a tagged release will fail without it"
  exit 0
fi
if [[ -z ${TAP_DEPLOY_KEY:-} ]]; then
  echo "::error::the deploy key of $TAP_REPO (secret HOMEBREW_TAP_DEPLOY_KEY) is not set" >&2
  exit 1
fi

ssh_dir=$(mktemp -d)
trap 'rm -rf "$ssh_dir"' EXIT
printf '%s\n' "$TAP_DEPLOY_KEY" > "$ssh_dir/key"
chmod 600 "$ssh_dir/key"
# With the job's token ($GITHUB_TOKEN) when there is one: unauthenticated calls share one rate
# limit per runner address and fail with 403 when other jobs used it up. The header goes to curl
# on its standard input, not on its command line.
meta() {
  if [[ -n ${GITHUB_TOKEN:-} ]]; then
    printf 'header = "Authorization: Bearer %s"\n' "$GITHUB_TOKEN" | curl -fsSL --retry 9 --retry-all-errors --retry-max-time 300 -K - https://api.github.com/meta
  else
    curl -fsSL --retry 9 --retry-all-errors --retry-max-time 300 https://api.github.com/meta
  fi
}
meta | jq -r '.ssh_keys[] | "github.com " + .' > "$ssh_dir/known_hosts"
export GIT_SSH_COMMAND="ssh -i $ssh_dir/key -o IdentitiesOnly=yes -o UserKnownHostsFile=$ssh_dir/known_hosts -o StrictHostKeyChecking=yes"

# version <formula>: the X.Y.Z of the archive it downloads.
version() {
  sed -nE 's|^ *url ".*/lowtide-v([0-9]+\.[0-9]+\.[0-9]+)-aarch64-apple-darwin\.tar\.gz"$|\1|p' "$1"
}
new=$(version "$formula")
if [[ -z $new || $new != "${tag#v}" ]]; then
  echo "::error::$2 is not the formula of $tag (a version X.Y.Z)" >&2
  exit 1
fi

git clone -q --depth 1 "git@github.com:$TAP_REPO.git" "$ssh_dir/tap"
cd "$ssh_dir/tap"

# Other projects push to the tap too. A refused push starts over from what is there now, a few
# times; it is never forced.
attempts=5
for ((attempt = 1; attempt <= attempts; attempt++)); do
  if ((attempt > 1)); then
    sleep "$((attempt * 2))"
    git fetch -q --depth 1 origin HEAD
    git reset -q --hard FETCH_HEAD
  fi
  if [[ -f Formula/lowtide.rb ]]; then
    current=$(version Formula/lowtide.rb)
    if [[ -z $current ]]; then
      echo "::error::cannot read the version of Formula/lowtide.rb in $TAP_REPO" >&2
      exit 1
    fi
    if [[ $(printf '%s\n' "$current" "$new" | sort -V | tail -n 1) != "$new" ]]; then
      echo "::error::$TAP_REPO has lowtide $current, newer than $new: not going back" >&2
      exit 1
    fi
  fi
  mkdir -p Formula
  cp "$formula" Formula/lowtide.rb
  git add Formula/lowtide.rb
  if git diff --cached --quiet; then
    echo "Formula/lowtide.rb is already the formula of $tag"
    exit 0
  fi
  git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
    commit -q -m "lowtide $new"
  if [[ ${DRY_RUN:-} == 1 ]]; then
    if git push --dry-run origin HEAD; then
      echo "dry run: the deploy key may push to $TAP_REPO; nothing was pushed"
      exit 0
    fi
  elif git push -q origin HEAD; then
    echo "pushed the formula of $tag to $TAP_REPO"
    exit 0
  fi
  echo "push $attempt of $attempts to $TAP_REPO failed" >&2
done
echo "::error::could not push the formula of $tag to $TAP_REPO" >&2
exit 1
