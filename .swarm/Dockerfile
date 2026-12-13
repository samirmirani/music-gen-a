# SwarmWall agent image for a Rust repository.
#
# Copy it into the repo as .swarm/Dockerfile and build it from the repo root:
#
#   docker build -f .swarm/Dockerfile -t swarmwall-agent-<repo> .swarm
#
# Nothing is copied from the build context, so that directory only has to
# exist.
#
# Everything the gate needs is baked in, because a sandbox reaches only the
# hosts its swarm.toml allows, over CONNECT on port 443, and
# static.rust-lang.org is not one of them: a toolchain can't be fetched
# there. Nothing here is project-specific: add the project's own extras (the
# -dev package a -sys crate links, protoc, a wasm target) at the end.
# swarm-repo: owner/<repo>   # the repo this image is for
FROM debian:trixie-20261104-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2

# gcc, libc6-dev, make and pkg-config: the linker, build scripts and the cc
# crate. libssl-dev: openssl-sys, which much of the HTTP ecosystem pulls in;
# drop it if `cargo tree -i openssl-sys` finds nothing. git: the clone and
# push. tmux: the wall attaches to the agent's session. gosu: the entrypoint
# drops root to the agent user. jq: the entrypoint edits ~/.claude.json.
# procps and curl: the entrypoint, swarm-agent and selftest use them.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git gcc libc6-dev make pkg-config libssl-dev \
      tmux gosu jq procps sqlite3 \
 && rm -rf /var/lib/apt/lists/*

# Chromium and page-shot (#1221): a headless browser, so an agent can render
# its own pages to PNG (mock pictures, before and after shots for a PR, UI
# tests) with `page-shot <url> <width> <height> <out.png>`, and needs no
# browser download (the sandbox can't reach one).
# The pin is swarm-shot's (images/shot/build-args in SwarmWall, #1216): one
# moment of Debian's archive on snapshot.debian.org and the exact chromium it
# holds (trixie-security, published 2026-11-24). A snapshot never changes,
# and apt checks every package against that moment's signed Release. It is
# Debian's own build, for amd64 and arm64 alike. Only this layer reads the
# snapshot; the base's own apt sources are back in place after it, for your
# extras. The version installed is written to /etc/page-shot-chromium.
# Playwright or Puppeteer: point them at $CHROMIUM_PATH (Playwright:
# `launchOptions: { executablePath: process.env.CHROMIUM_PATH }`); their own
# browser downloads are switched off, since they would fail in the sandbox.
ARG DEBIAN_SNAPSHOT=20261124T000000Z
ARG CHROMIUM=156.0.8078.108-1~deb13u1
RUN set -eu; \
    src=/etc/apt/sources.list.d/debian.sources; \
    grep -q '^VERSION_CODENAME=trixie$' /etc/os-release \
      || { echo "the Chromium pin is Debian trixie's: this base isn't trixie" >&2; exit 1; }; \
    cp "$src" /tmp/debian.sources; \
    sed -i "s#^URIs: http://deb.debian.org/\(debian[a-z-]*\)\$#URIs: http://snapshot.debian.org/archive/\1/${DEBIAN_SNAPSHOT}#" "$src"; \
    if grep -q 'deb.debian.org' "$src"; then \
      echo "the base's apt sources aren't deb.debian.org's as expected" >&2; exit 1; fi; \
    apt-get -o Acquire::Check-Valid-Until=false -o Acquire::Retries=3 update; \
    apt-get install -y --no-install-recommends "chromium=${CHROMIUM}" fonts-liberation; \
    dpkg-query -W -f '${Version}\n' chromium > /etc/page-shot-chromium; \
    mv /tmp/debian.sources "$src"; \
    rm -rf /var/lib/apt/lists/*; \
    chromium --version
# Chromium's managed policy (#1481): no sign-in, sync, autofill, translate,
# component updates, safe browsing, metrics, default search engine or AI
# Mode, for every launch of this Chromium (page-shot, a project's Playwright
# or Puppeteer), so it makes no request but the page's own.
COPY <<'POLICY' /etc/chromium/policies/managed/swarm.json
{
  "BrowserSignin": 0,
  "SyncDisabled": true,
  "ComponentUpdatesEnabled": false,
  "AutofillAddressEnabled": false,
  "AutofillCreditCardEnabled": false,
  "PasswordManagerEnabled": false,
  "TranslateEnabled": false,
  "SafeBrowsingProtectionLevel": 0,
  "MetricsReportingEnabled": false,
  "UrlKeyedAnonymizedDataCollectionEnabled": false,
  "SearchSuggestEnabled": false,
  "SpellCheckServiceEnabled": false,
  "NetworkPredictionOptions": 2,
  "BackgroundModeEnabled": false,
  "PromotionalTabsEnabled": false,
  "DefaultBrowserSettingEnabled": false,
  "DefaultSearchProviderEnabled": false,
  "AIModeSettings": 1
}
POLICY
COPY --chmod=755 <<'PAGE_SHOT' /usr/local/bin/page-shot
#!/bin/bash
# page-shot <url> <width> <height> <out.png>
#
# A PNG of one web page, rendered by the image's headless Chromium (#1221):
# mock pictures (`{"png": ...}` in mocks.json), before and after shots for a
# PR, a UI test's screenshot. The page is drawn in a <width> x <height> window
# (at most 3840 x 2160, what a mock or a PR shot may be) and only that window
# is kept. <url> is http://, https:// or file://: a dev server on localhost
# is the usual one. It has to be there (a 2xx or 3xx answer, or an existing
# file) before Chromium starts; otherwise page-shot fails and draws nothing.
#
# The canonical copy is templates/page-shot in SwarmWall; every template's
# Dockerfile carries it word for word (crates/swarmwall/tests/page_shot.rs).
set -euo pipefail

die() { echo "page-shot: $*" >&2; exit 2; }
[ $# -eq 4 ] || die "usage: page-shot <url> <width> <height> <out.png>"
url="$1" w="$2" h="$3" out="$4"

case "$url" in
  http://?* | https://?* | file:///*) ;;
  *) die "the url must start with http://, https:// or file:///, not '${url:0:80}'" ;;
esac
case "$url" in *[[:space:][:cntrl:]]*) die "the url has a space or a control character in it" ;; esac

size() { # name value max
  case "$2" in '' | *[!0-9]*) die "$1 must be a whole number of pixels, not '${2:0:20}'" ;; esac
  [ "${#2}" -le 5 ] || die "$1 must be at most $3"
  local n=$((10#$2))
  [ "$n" -ge 1 ] && [ "$n" -le "$3" ] || die "$1 must be between 1 and $3, not $n"
  echo "$n"
}
w="$(size width "$w" 3840)"
h="$(size height "$h" 2160)"

case "$out" in *.png) ;; *) die "the output must be a .png file, not '${out:0:80}'" ;; esac
dir="$(dirname -- "$out")"
[ -d "$dir" ] || die "no directory $dir for the picture"

browser="${PAGE_SHOT_CHROMIUM:-chromium}"
command -v "$browser" >/dev/null || {
  echo "page-shot: no $browser in this image: it needs the template's Chromium layer (templates/*/Dockerfile)" >&2
  exit 1
}

# Chromium draws something even for a page that isn't there (a blank or an
# error page), so look first: a dev server that isn't up yet, or is on
# another port, fails here instead of giving a picture of nothing.
case "$url" in
  file://*)
    path="${url#file://}"
    path="${path%%[?#]*}"
    path="$(printf '%b' "${path//%/\\x}")"
    [ -f "$path" ] || { echo "page-shot: no file $path" >&2; exit 1; }
    ;;
  *)
    if ! why="$(curl -sS -o /dev/null -L --fail --max-time "${PAGE_SHOT_CHECK_TIMEOUT:-10}" "$url" 2>&1)"; then
      echo "page-shot: $url isn't there (is its server up, on that port?): ${why##*curl: }" >&2
      exit 1
    fi
    ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
shot="$work/shot.png"
# Without a writable HOME, Chromium's crash handler dies before it draws
# (exit 133, found by swarm-shot in #1216).
[ -n "${HOME:-}" ] && [ -w "$HOME" ] || export HOME="$work"
# The browser's own phone-home (#1481): sign-in, sync, autofill, translate,
# the optimization guide, component and field-trial fetches, and the default
# search engine's preconnect and AI Mode eligibility check (www.google.com). The switches
# turn each off at its source; the image's managed policy file
# (/etc/chromium/policies/managed/swarm.json) does the same for any other
# launch of this Chromium. What still slips out goes to a dead port by the
# proxy script below, never to the sandbox's proxy: these hosts are the
# swarm's quiet denials (QUIET_HOSTS in swarmwall-wall's live.rs, which a
# test keeps equal to this list).
quiet_hosts=(
  accounts.google.com
  clients1.google.com
  clients2.google.com
  clients4.google.com
  content-autofill.googleapis.com
  optimizationguide-pa.googleapis.com
  redirector.gvt1.com
  safebrowsing.googleapis.com
  update.googleapis.com
)
# The proxy script: the quiet hosts to a port nothing listens on, the hosts
# of no_proxy (and localhost) direct, and the rest through the environment's
# proxy as before, or direct when there is none. It is built from the
# environment only, never from <url>. A proxy it can't name plainly (one
# with a user and password, say) gets no script: Chromium then uses the
# environment as it always did, and the proxy denies the quiet hosts.
pac_arg=()
proxy="${HTTPS_PROXY:-${https_proxy:-${HTTP_PROXY:-${http_proxy:-}}}}"
proxy="${proxy#http://}"
proxy="${proxy%/}"
if [ -z "$proxy" ] || [[ "$proxy" =~ ^[A-Za-z0-9.-]+:[0-9]{1,5}$ ]]; then
  pac='function FindProxyForURL(url, host) {'
  pac+=' host = host.toLowerCase();'
  pac+=' if (host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]") return "DIRECT";'
  for q in "${quiet_hosts[@]}"; do
    pac+=" if (host == \"$q\") return \"PROXY 127.0.0.1:9\";"
  done
  IFS=, read -r -a skip <<<"${NO_PROXY:-${no_proxy:-}}"
  for n in "${skip[@]}"; do
    n="${n//[[:space:]]/}"
    n="${n#\*}" n="${n#.}"
    n="${n,,}"
    [[ "$n" =~ ^[a-z0-9.:-]+$ ]] || continue
    pac+=" if (host == \"$n\" || dnsDomainIs(host, \".$n\")) return \"DIRECT\";"
  done
  if [ -n "$proxy" ]; then pac+=" return \"PROXY $proxy\"; }"; else pac+=' return "DIRECT"; }'; fi
  pac_arg=(--proxy-pac-url="data:application/x-ns-proxy-autoconfig;base64,$(printf '%s' "$pac" | base64 -w0)")
fi

# --no-sandbox: a container has no user namespaces for Chromium's own
# sandbox. --virtual-time-budget lets the page's scripts and fonts settle
# before the picture is taken. The --disable-* switches keep it from
# fetching field trials and components, which can stall a one-shot render,
# and from calling home (above).
status=0
timeout -k 5 "${PAGE_SHOT_TIMEOUT:-60}" "$browser" --headless=new --no-sandbox --disable-gpu \
  --disable-dev-shm-usage --no-first-run --no-default-browser-check \
  --disable-field-trial-config --disable-background-networking --disable-component-update \
  --disable-sync --disable-client-side-phishing-detection --disable-domain-reliability \
  --disable-features=Translate,OptimizationHints,OptimizationGuideModelDownloading,AutofillServerCommunication,MediaRouter,DialMediaRouteProvider,PreconnectToSearch,AimEligibilityService,AimServerEligibilityEnabled,AimServerRequestOnStartupEnabled,NetworkTimeServiceQuerying \
  --metrics-recording-only --password-store=basic --use-mock-keychain "${pac_arg[@]}" \
  --user-data-dir="$work/profile" --hide-scrollbars --virtual-time-budget=8000 \
  --window-size="$w,$h" --screenshot="$shot" "$url" >"$work/log" 2>&1 || status=$?
if [ ! -s "$shot" ]; then
  echo "page-shot: Chromium drew no picture of $url (exit $status). Its last lines:" >&2
  tail -n 5 "$work/log" >&2
  exit 1
fi
cp -- "$shot" "$out"
echo "page-shot: $out ($w x $h)"
PAGE_SHOT
ENV CHROMIUM_PATH=/usr/bin/chromium \
    PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 \
    PUPPETEER_SKIP_DOWNLOAD=1

# Node is here only to install Claude Code from npm, the way SwarmWall's own
# images do it. Checksums: https://nodejs.org/dist/v24.22.3/SHASUMS256.txt
# (Node 24 LTS, released 2026-11-10).
ARG NODE_VERSION=24.22.3
ARG NODE_SHA256_AMD64=061ec3e3062115705b56b51fa9cc330ab50d34b6969387d4e4b1a50c6809acc2
ARG NODE_SHA256_ARM64=261af2af250dfd7e9f25cf151d1b2713a0adf8f10a9ad116c4947f68627affe8
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) arch=x64; sum="${NODE_SHA256_AMD64}" ;; \
      arm64) arch=arm64; sum="${NODE_SHA256_ARM64}" ;; \
      *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/node.tgz "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${arch}.tar.gz"; \
    echo "${sum}  /tmp/node.tgz" | sha256sum -c -; \
    tar -C /usr/local --strip-components=1 --no-same-owner -xzf /tmp/node.tgz \
      --exclude=CHANGELOG.md --exclude=LICENSE --exclude=README.md; \
    rm /tmp/node.tgz

# gh: the agent reads its issue and opens the PR with it. Debian trixie ships
# gh 2.46 (2024), so take the release instead.
# IMPORTANT: not /usr/local/bin/gh. The entrypoint writes a wrapper there that
# feeds gh the stack's push token, and it finds the real gh by searching PATH
# with /usr/local/bin removed. A gh installed there is invisible to that
# search, so no wrapper is written and every `gh` call is unauthenticated.
ARG GH_VERSION=2.104.0
ARG GH_SHA256_AMD64=98cb101ad87dbbd3f6b2f2bfcbd43197ccd07643140121d8a9cfaa91eadbc24e
ARG GH_SHA256_ARM64=cb34cefc6f4e77b90731374a2b737516bb8f3033c6ca46aa949e5344f68069e3
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) arch=amd64; sum="${GH_SHA256_AMD64}" ;; \
      arm64) arch=arm64; sum="${GH_SHA256_ARM64}" ;; \
      *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac; \
    f="gh_${GH_VERSION}_linux_${arch}"; \
    curl -fsSL -o /tmp/gh.tgz "https://github.com/cli/cli/releases/download/v${GH_VERSION}/${f}.tar.gz"; \
    echo "${sum}  /tmp/gh.tgz" | sha256sum -c -; \
    tar -xzf /tmp/gh.tgz -C /tmp; \
    install -m 755 "/tmp/${f}/bin/gh" /usr/bin/gh; \
    rm -rf /tmp/gh.tgz "/tmp/${f}"

# sccache: compiled crates shared across stacks and hosts through the host's
# build cache (docs/build-cache.md). SwarmWall turns it on only when that
# cache answers, and its wrapper falls back to plain rustc when sccache
# fails, so a missing or dead cache costs speed, never a build. Checksums:
# the release's .sha256 files (v0.19.0, released 2026-10-24).
ARG SCCACHE_VERSION=0.19.0
ARG SCCACHE_SHA256_AMD64=aa73c7270c997894038c0d8f0d297865f57569e1687883322bc431713d4bb9dd
ARG SCCACHE_SHA256_ARM64=3e47fc4a71b1ddd1b4294a0de9d34498922fdf41e3cd0bda5df3954e3d6deb9d
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) target=x86_64; sum="${SCCACHE_SHA256_AMD64}" ;; \
      arm64) target=aarch64; sum="${SCCACHE_SHA256_ARM64}" ;; \
      *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac; \
    f="sccache-v${SCCACHE_VERSION}-${target}-unknown-linux-musl"; \
    curl -fsSL -o /tmp/sccache.tgz "https://github.com/mozilla/sccache/releases/download/v${SCCACHE_VERSION}/${f}.tar.gz"; \
    echo "${sum}  /tmp/sccache.tgz" | sha256sum -c -; \
    tar -xzf /tmp/sccache.tgz -C /tmp; \
    install -m 755 "/tmp/${f}/sccache" /usr/local/bin/sccache; \
    rm -rf /tmp/sccache.tgz "/tmp/${f}"

# The agent runtime. An exact pin, at least two weeks old (repo policy),
# because the sandbox denies downloads.claude.ai: the image is the only place
# the version changes. 2.1.325 was published 2026-11-13.
# --allow-scripts is needed: npm 11 skips a global package's postinstall by
# default and only warns, and Claude Code's postinstall is what links its
# native binary into place. The `claude --version` check at the end of this
# file is what proves that link happened.
ARG CLAUDE_CODE_VERSION=2.1.325
RUN npm install -g --allow-scripts=@anthropic-ai/claude-code \
      "@anthropic-ai/claude-code@${CLAUDE_CODE_VERSION}" \
 && npm cache clean --force

# UID 1001: /cache is one Docker volume shared by every stack on this host,
# its existing subdirectories are owned by 1001, and the entrypoint chowns
# only /cache itself. So every agent image on a host has to use this UID
# (per-UID caches are a follow-up).
RUN useradd -m -u 1001 -s /bin/bash agent
ENV SWARM_AGENT_USER=agent

# Rust, installed as the agent, so cargo can write its home (~/.cargo). The
# entrypoint points ~/.cargo/registry and ~/.cargo/git at the host's shared
# download cache, so crates are fetched once per host.
# rustup-init is pinned and checked against the published .sha256 (1.29.3,
# released 2026-11-03); rustup then checks every component against the
# release's manifest. The toolchain is an exact version (1.100.0, released
# 2026-11-12): keep it equal to the project's rust-toolchain.toml or CI.
# rust-src and rust-analyzer: the language server the agent gets through the
# rust-analyzer-lsp plugin (below). Components of this toolchain, so the
# proc-macro server matches the compiler; rust-src is where it reads std.
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_INIT_SHA256_AMD64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG RUSTUP_INIT_SHA256_ARM64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
ARG RUST_VERSION=1.100.0
RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      amd64) target=x86_64; sum="${RUSTUP_INIT_SHA256_AMD64}" ;; \
      arm64) target=aarch64; sum="${RUSTUP_INIT_SHA256_ARM64}" ;; \
      *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/${target}-unknown-linux-gnu/rustup-init"; \
    echo "${sum}  /tmp/rustup-init" | sha256sum -c -; \
    chmod 755 /tmp/rustup-init; \
    gosu agent /tmp/rustup-init -y --no-modify-path --profile minimal \
      --default-toolchain "${RUST_VERSION}" \
      --component rustfmt,clippy,rust-src,rust-analyzer; \
    rm /tmp/rustup-init
ENV PATH=/home/agent/.cargo/bin:$PATH
# RUSTUP_TOOLCHAIN beats a rust-toolchain.toml. Without it, a toolchain file
# that names anything else ("stable", or a newer version) makes rustup
# download that toolchain, which the sandbox denies, and every cargo command
# fails. With it, the baked toolchain always runs. swarm.toml sets it too.
ENV RUSTUP_TOOLCHAIN=${RUST_VERSION}

# Code intelligence: Claude Code's rust-analyzer-lsp plugin, from the
# claude-plugins-official marketplace at a pinned commit (2026-11-14), checked
# by sha256. Not `claude plugin install`: at start SwarmWall links ~/.claude
# to the stack's state volume, which hides anything installed here, and an
# install fetches the marketplace at run time. CLAUDE_CODE_PLUGIN_DIRS loads
# it in place instead. To add another plugin, put it in its own directory
# beside this one and add that to the list (':' between paths).
# cargo.targetDir: rust-analyzer runs its own `cargo check`. This puts it in
# $CARGO_TARGET_DIR/rust-analyzer, so it never holds the build directory's
# lock while the agent or the gate builds.
ARG CLAUDE_PLUGINS_COMMIT=b5b01ac4f889fec0c4c6bb89f27ca7c8574473f6
ARG RUST_ANALYZER_LSP_SHA256=235997b2a0269e3414236544d76420d05f8b35561515f9487d739f24c94e2cbe
RUN set -eu; d=/opt/claude-plugins/rust-analyzer-lsp/.claude-plugin; \
    curl -fsSL -o /tmp/plugin.json "https://raw.githubusercontent.com/anthropics/claude-plugins-official/${CLAUDE_PLUGINS_COMMIT}/plugins/rust-analyzer-lsp/.claude-plugin/plugin.json"; \
    echo "${RUST_ANALYZER_LSP_SHA256}  /tmp/plugin.json" | sha256sum -c -; \
    mkdir -p "$d"; \
    jq '.lspServers["rust-analyzer"].initializationOptions = {cargo: {targetDir: true}}' /tmp/plugin.json > "$d/plugin.json"; \
    rm /tmp/plugin.json
ENV CLAUDE_CODE_PLUGIN_DIRS=/opt/claude-plugins/rust-analyzer-lsp

# Claude Code's update check (downloads.claude.ai) is denied by design.
# SwarmWall already sets CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1, which
# covers auto-updates, telemetry and error reporting; this is the single
# documented switch for the updater alone, set so the image is safe on its
# own. Both are presence-based: any value, even 0, means off.
ENV DISABLE_AUTOUPDATER=1

# Fail here rather than in a sandbox: every tool the gate needs has to run,
# the plugin has to load, and the tools the agent itself runs have to work
# as the agent user.
RUN set -eu; \
    gosu agent claude --version | grep -qF "${CLAUDE_CODE_VERSION}"; \
    gosu agent claude --version; \
    gosu agent claude plugin list --json \
      | jq -e '.[] | select(.id == "rust-analyzer-lsp@inline" and .enabled)' >/dev/null; \
    gosu agent cargo --version; \
    gosu agent cargo clippy --version; \
    gosu agent cargo fmt --version; \
    gosu agent rust-analyzer --version; \
    sccache --version; \
    gh --version | head -1; \
    git --version; \
    command -v tmux jq gosu curl >/dev/null

# SwarmWall mounts its own entrypoint, swarm-agent, the sccache wrapper,
# SWARM.md and the stack guides read-only at start, and sets the entrypoint
# itself, so this image carries none of them.
WORKDIR /work/src
