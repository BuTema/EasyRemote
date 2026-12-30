#!/usr/bin/env bash
# Publishes files to the repository's Releases page: the rolling "latest" pre-release on pushes to main,
# a normal release for tags like v0.1.0.
#
#   publish-release.sh agent   <file>...    (Windows, Linux, Flatpak)
#   publish-release.sh android <file>...    (APK, AAB)
#
# The two kinds are published by separate jobs, so a failed Windows build cannot hold back the APK and the
# other way round. The release notes carry one line per kind, which the clients read:
#   Automatic build of <sha> (run N).     first line, always the newest build (older clients read this one)
#   Agent build: <sha7>                   the build of the PC programs on this page
#   Android build: <sha> (run N)          the build of the APK on this page (N is its version code)
set -euo pipefail
kind=$1; shift
sha=${GITHUB_SHA}; run=${GITHUB_RUN_NUMBER}
if [[ "$GITHUB_REF" == refs/tags/v* ]]; then
  tag=$GITHUB_REF_NAME; title=$tag; pre=()
else
  tag=latest; title="Latest build"; pre=(--prerelease)
fi

if ! gh release view "$tag" >/dev/null 2>&1; then
  # the other job may create it at the same moment: then the view below succeeds
  gh release create "$tag" "${pre[@]}" --title "$title" --target "$sha" --notes "Automatic build of $sha (run $run)." \
    || gh release view "$tag" >/dev/null
fi
gh release upload "$tag" "$@" --clobber

compose() {  # $1 = current notes
  local old=$1 agent android first
  agent=$(sed -n 's/^Agent build: //p' <<<"$old" | head -1)
  android=$(sed -n 's/^Android build: //p' <<<"$old" | head -1)
  [[ $kind == agent ]] && agent=${sha:0:7}
  [[ $kind == android ]] && android="$sha (run $run)"
  # the newest build of either kind wins the first line
  first="Automatic build of $sha (run $run)."
  local prev; prev=$(head -1 <<<"$old")
  local prev_run; prev_run=$(sed -n 's/.*(run \([0-9]*\)).*/\1/p' <<<"$prev")
  if [[ -n $prev_run && $prev_run -gt $run && $prev == "Automatic build of "* ]]; then first=$prev; fi
  {
    echo "$first"
    [[ -n $agent ]] && echo "Agent build: $agent"
    [[ -n $android ]] && echo "Android build: $android"
    cat <<'TXT'

**Phone:** install `EasyRemote.apk` (or `EasyRemote-debug.apk`).
**Linux (any distro, incl. Linux Mint):** install `easyremote.flatpak` — see the README. Alternative for Mint / Ubuntu / Debian: `sudo apt install ./easyremote_*_amd64.deb`.
**Windows:** run `EasyRemote-Setup.exe` (one file, no administrator rights needed; it asks once for permission to open the firewall and enable wake-up).
TXT
  }
}

# the other job edits the same notes: write, read back, and repeat if our line did not survive
mark=$([[ $kind == agent ]] && echo "Agent build: ${sha:0:7}" || echo "Android build: $sha (run $run)")
for _ in 1 2 3 4; do
  notes=$(compose "$(gh release view "$tag" --json body -q .body)")
  gh release edit "$tag" --notes "$notes"
  sleep 3
  if gh release view "$tag" --json body -q .body | grep -qxF "$mark"; then break; fi
done

# move the rolling tag to this commit; allowed or not depending on the commit's files, so never fatal
if [[ $tag == latest ]]; then
  gh api -X PATCH "repos/${GITHUB_REPOSITORY}/git/refs/tags/latest" -f sha="$sha" -F force=true >/dev/null 2>&1 || true
fi
