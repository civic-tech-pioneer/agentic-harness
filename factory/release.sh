#!/usr/bin/env bash
# A2: build, sign, and publish the provider and kernel on one Watane channel.
set -euo pipefail
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
usage() {
  echo "Usage: $0 <publisher-home> <publisher-channel-link> [--repo <owner/name> --site <https-site-url/>] [--loopback]" >&2
}
if [[ $# -lt 2 ]]; then
  usage
  exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
publisher_home=$(cd "$1" && pwd -P)
channel=$2
shift 2
repo= site= default_site= release_mode=--public
while [[ $# -gt 0 ]]; do
  case $1 in
    --repo) [[ $# -ge 2 ]] && [[ -z $repo && $2 != --* ]] || { echo "Missing or duplicate --repo value." >&2; usage; exit 2; }; repo=$2; shift 2;;
    --site) [[ $# -ge 2 ]] && [[ -z $site && $2 != --* ]] || { echo "Missing or duplicate --site value." >&2; usage; exit 2; }; site=$2; shift 2;;
    --loopback) release_mode=loopback; shift;;
    *) echo "Unknown release option: $1" >&2; exit 2;;
  esac
done
if [[ $release_mode == loopback && ( -n $repo || -n $site ) ]]; then
  echo "Loopback takes neither --repo nor --site." >&2
  exit 2
fi
if [[ -n $repo && -z $site || -z $repo && -n $site ]]; then
  echo "--repo and --site must be supplied together for a public release." >&2
  exit 2
fi
if [[ -n $repo && ! $repo =~ ^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9._-]+$ ]]; then
  echo "Invalid GitHub repository: $repo" >&2; exit 2
fi
if [[ -n $site && ! $site =~ ^https://[^/@#]+(/[^@#]*)?/$ ]]; then
  echo "Invalid HTTPS site URL (expected https://<host>[/path]/): $site" >&2; exit 2
fi
if [[ $release_mode == loopback ]]; then
  pattern='^watane:([ybndrfg8ejkmcpqxot1uwisza345h769]{52})@http://(127\.0\.0\.1|localhost):[0-9]+/$'
else
  pattern='^watane:([ybndrfg8ejkmcpqxot1uwisza345h769]{52})@https://[^/@#]+(/[^@#]*)?/$'
fi
if [[ ! $channel =~ $pattern ]]; then
  echo "Invalid channel link: $channel" >&2
  echo "Expected watane:<52-character-key>@https://<site>/ (trailing slash), or loopback HTTP with --loopback." >&2
  exit 2
fi
publisher=${BASH_REMATCH[1]}
site_checkout() {
  local site=$1 top
  top=$(git -C "$site" rev-parse --show-toplevel 2>/dev/null || true)
  [[ $top == "$site" ]] || {
    echo "Site Git work tree ${top:-<missing>} does not match site checkout $site; remove dist/site/.git before publishing." >&2
    return 2
  }
}
if [[ $release_mode != loopback ]]; then
  if [[ -z $repo ]]; then
    default_site=yes
    gh_owner=$(gh api user --jq .login)
    [[ -n $gh_owner ]] || { echo "Sign in to GitHub with gh auth login before publishing." >&2; exit 2; }
    repo="$gh_owner/watane-channel"
    site="https://raw.githubusercontent.com/$repo/main/"
  fi
  channel_site=${channel#*@}
  [[ $channel_site == "$site" ]] || {
    echo "Channel site $channel_site does not match chosen site $site." >&2
    [[ $default_site != yes ]] || echo "For another site, pass --repo <owner/name> --site $channel_site." >&2
    exit 2
  }
  if [[ -L $publisher_home/dist ]]; then
    echo "Publisher dist symlink $publisher_home/dist must be removed before publishing." >&2
    exit 2
  fi
  if [[ -L $publisher_home/dist/site ]]; then
    echo "Publisher dist/site symlink $publisher_home/dist/site must be removed before publishing." >&2
    exit 2
  fi
  if [[ -e $publisher_home/dist/site/.git ]]; then
    site_checkout "$publisher_home/dist/site"
    site_origin=$(git -C "$publisher_home/dist/site" remote get-url origin 2>/dev/null || true)
    [[ $site_origin == "https://github.com/$repo.git" ]] || {
      echo "Site Git origin ${site_origin:-<missing>} does not match $repo; re-point origin or remove dist/site/.git before publishing." >&2
      exit 2
    }
  fi
fi

# A later release must update the kernel import and vendored interface before
# any signature. watane-dev add updates the staged dependency after publication.
provider_version=$(sed -n 's/^package mods:claude-code@\([0-9][0-9.]*\);/\1/p' "$root/provider/wit/world.wit")
[[ -n $provider_version ]] || { echo "Missing Claude Code WIT package version." >&2; exit 2; }
for file in "$root/kernel/wasm/wit/world.wit" "$root/kernel/wasm/wit/deps/claude-code/world.wit"; do
  if ! grep -q "mods:claude-code.*@$provider_version" "$file"; then
    echo "Update $file to claude-code@$provider_version before publishing." >&2
    exit 2
  fi
done

stage=$(mktemp -d "${TMPDIR:-/tmp}/agent-release.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

# Only copy package inputs. In particular, omit the provider's source so dev
# uses the prebuilt logic that pins the publishing channel's agent identity.
mkdir -p "$stage/claude-code" "$stage/agent"
for file in mod.toml wit tests; do
  cp -R "$root/provider/$file" "$stage/claude-code/"
  cp -R "$root/kernel/wasm/$file" "$stage/agent/"
done

build_component() {
  local crate=$1 artifact=$2 destination=$3
  shift 3
  cargo build --locked --manifest-path "$root/$crate/Cargo.toml" \
    --release --target wasm32-wasip2 "$@" >&2
  local target
  target=$(cargo metadata --manifest-path "$root/$crate/Cargo.toml" --no-deps --format-version 1 |
    node -e 'console.log(JSON.parse(require("fs").readFileSync(0, "utf8")).target_directory)')
  cp "$target/wasm32-wasip2/release/$artifact.wasm" "$stage/$destination/logic.wasm"
}

export AGENT_KERNEL_IDENTITY="$publisher/agent"
cargo test --locked --manifest-path "$root/provider/logic/Cargo.toml" --lib ac2_ >&2
build_component kernel agent_mod agent -p agent-mod
build_component provider/logic claude_code claude-code
(
  cd "$root/console"
  npm ci
  npm exec -- vite build --outDir "$stage/agent/ui" --emptyOutDir
  npm exec -- vite build -c vite.manager.config.ts --outDir "$stage/agent/ui/manager"
  node scripts/hash.mjs "$stage/agent/ui"
) >&2
[[ -f $stage/agent/ui/manager/index.html ]] || {
  echo "The release is missing the profile manager page." >&2
  exit 1
}

# Push only the checked site. The app signed and wrote it locally before this.
push_site() {
  [[ $release_mode == loopback ]] && return 0
  local site="$publisher_home/dist/site"
  if [[ ! -e $site/.git ]]; then
    git -C "$site" init -q -b main >&2
    git -C "$site" remote add origin "https://github.com/$repo.git" >&2
    if git -C "$site" ls-remote --exit-code origin refs/heads/main >/dev/null 2>&1; then
      git -C "$site" fetch -q origin main >&2
      git -C "$site" reset -q origin/main >&2
    fi
  fi
  site_checkout "$site"
  local origin
  origin=$(git -C "$site" remote get-url origin)
  [[ $origin == "https://github.com/$repo.git" ]] || {
    echo "Site Git origin $origin does not match $repo." >&2
    return 1
  }
  if ! gh repo view "$repo" >/dev/null 2>&1; then gh repo create "$repo" --public >&2; fi
  git -C "$site" add -A -- head entries packages >&2
  if ! git -C "$site" diff --cached --quiet; then
    git -C "$site" commit -q -m "agent channel release" >&2
  fi
  git -C "$site" push -q origin HEAD:main >&2
}

# Validate the app's own signed release/link before anything goes public.
# A version already signed on this home is a resumable first half of a run:
# watane-dev then returns only the error publish.version_exists, no result, so
# the release and link come from what this run asked for.
publish() {
  local slug=$1 result expected_link code release link version
  expected_link="$channel#$slug"
  version=$(sed -n "s/^package mods:$slug@\([0-9][0-9.]*\);/\1/p" "$stage/$slug/wit/world.wit")
  [[ -n $version ]] || { echo "Missing $slug WIT package version." >&2; return 1; }
  echo "Approve the $slug release in the publisher app (unless already signed)." >&2
  if result=$(watane-dev publish --json --no-source --home "$publisher_home" --dir "$stage/$slug"); then
    if ! node -e 'const x=JSON.parse(require("fs").readFileSync(0,"utf8")); const r=x.result; process.exit(r?.link===process.argv[1] && r?.release?.startsWith(process.argv[2]+"/"+process.argv[3]+"@") ? 0 : 1)' "$expected_link" "$publisher" "$slug" <<<"$result"; then
      echo "Signed release does not match this home's channel: $expected_link" >&2
      return 1
    fi
    read -r release link < <(node -e 'const r=JSON.parse(require("fs").readFileSync(0,"utf8")).result; console.log(`${r.release} ${r.link}`)' <<<"$result")
  else
    code=$(node -e 'const x=JSON.parse(require("fs").readFileSync(0,"utf8")); console.log(x.errors?.[0]?.code ?? "")' <<<"$result" || true)
    if [[ $code != publish.version_exists ]]; then printf '%s\n' "$result" >&2; return 1; fi
    echo "$slug@$version is already released on this home; continuing." >&2
    release="$publisher/$slug@$version"
    link=$expected_link
  fi
  push_site
  echo "$slug $release $link"
}

publish claude-code
watane-dev add --release "$channel#claude-code" --json --home "$publisher_home" --dir "$stage/agent" >&2
watane-dev check --json --dir "$stage/agent" >&2
publish agent
