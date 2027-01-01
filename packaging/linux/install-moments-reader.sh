#!/usr/bin/env bash
# Optional local reader for authorized WeChat Moments, separate from the bot.
set -euo pipefail
umask 077
rev=dd18662e7f057823479b9f1a308ee0db0efaa7de
base="$HOME/.local/share/mosu/readers"
dest="$base/agent-wechat-$rev"
mkdir -p "$base"
if [[ -d "$dest" ]]; then
    /usr/bin/python3 -IB -c 'import sys; sys.path.insert(0,sys.argv[1]); import agent_wechat.sns_media' "$dest"
    exit 0
fi
work=$(mktemp -d "$base/.install.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
if [[ $# == 1 ]]; then
    cp "$1" "$work/reader.tgz"
else
    curl --fail --silent --show-error --location --proto '=https' --max-time 90 \
        "https://codeload.github.com/LightYourJourney/agent-wechat/tar.gz/$rev" -o "$work/reader.tgz"
fi
cd "$work"
echo '9d4a1d8ff596d059c0b19e6bf9b4e526418413bc9686f230f1579e2ef3cc7d00  reader.tgz' | sha256sum -c -
tar -xzf reader.tgz "agent-wechat-$rev/src/agent_wechat" "agent-wechat-$rev/LICENSE"
mv "agent-wechat-$rev/LICENSE" "agent-wechat-$rev/src/"
/usr/bin/python3 -IB -c 'import sys; sys.path.insert(0,sys.argv[1]); import agent_wechat.sns_media' "$work/agent-wechat-$rev/src"
mv -T "agent-wechat-$rev/src" "$dest"
