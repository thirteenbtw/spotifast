#!/usr/bin/env bash
# Signs every download in the current folder for the fork's updater.
#
# Writes checksums.txt in sha256sum format, and checksums.txt.sig: the raw
# 64-byte Ed25519 signature over its exact bytes, which the updater checks
# against assets/fork-update-public-key.hex before downloading.
#
# Usage: sign-fork-release.sh <public key hex file>
# FORK_UPDATE_SIGNING_KEY holds the private key as PEM.
set -euo pipefail

public=$(realpath "$1")
if [ -z "${FORK_UPDATE_SIGNING_KEY:-}" ]; then
  echo "::error::Add the FORK_UPDATE_SIGNING_KEY secret (the private key PEM) in Settings > Secrets and variables > Actions"
  exit 1
fi

shopt -s nullglob
downloads=(*.zip *.dmg)
if [ ${#downloads[@]} -eq 0 ]; then
  echo "::error::Nothing to sign in $PWD"
  exit 1
fi
sha256sum -- "${downloads[@]}" > checksums.txt
cat checksums.txt

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(umask 077 && printf '%s\n' "$FORK_UPDATE_SIGNING_KEY" > "$work/key.pem")
openssl pkeyutl -sign -rawin -inkey "$work/key.pem" -in checksums.txt -out checksums.txt.sig
# The key must be the one the app trusts.
derived=$(openssl pkey -in "$work/key.pem" -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
rm -f "$work/key.pem"
expected=$(tr -d ' \r\n' < "$public")
if [ "$derived" != "$expected" ]; then
  echo "::error::FORK_UPDATE_SIGNING_KEY does not match $1"
  exit 1
fi
test "$(stat -c %s checksums.txt.sig)" -eq 64
# Check the signature with the committed public key alone.
perl -e 'print pack "H*", shift' "302a300506032b6570032100$expected" > "$work/public.der"
openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$work/public.der" \
  -in checksums.txt -sigfile checksums.txt.sig
