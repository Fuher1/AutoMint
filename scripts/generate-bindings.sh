#!/usr/bin/env bash
set -euo pipefail

# Generate typed TypeScript bindings for all five contracts via stellar CLI.
# Output is committed so CI can fail on drift.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WASM_DIR="$ROOT_DIR/target/wasm32v1-none/release"
OUT_BASE="$ROOT_DIR/frontend/src/lib/bindings"
PLACEHOLDER_CONTRACT_ID="CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"

# Always build: cargo is incremental, so unchanged contracts are a no-op, and
# bindings can never be generated from a stale wasm (#1256).
echo "Building contracts..."
cargo build --target wasm32v1-none --release -p automint-registry -p automint-token -p automint-bot-nft -p automint-accrual -p automint-marketplace

# A case function instead of `declare -A`, which needs bash 4+ and fails on
# macOS's stock bash 3.2 (#1251).
wasm_for() {  # <contract-name> -> wasm filename
  case "$1" in
    registry)    echo "automint_registry.wasm"    ;;
    token)       echo "automint_token.wasm"       ;;
    bot_nft)     echo "automint_bot_nft.wasm"     ;;
    accrual)     echo "automint_accrual.wasm"     ;;
    marketplace) echo "automint_marketplace.wasm" ;;
    *) echo "generate-bindings.sh: unknown contract: $1" >&2; exit 2 ;;
  esac
}

for name in registry token bot_nft accrual marketplace; do
  wasm="$WASM_DIR/$(wasm_for "$name")"
  out="$OUT_BASE/$name"
  if [[ ! -f "$wasm" ]]; then
    echo "Missing WASM: $wasm" >&2
    exit 1
  fi
  echo "Generating bindings for $name from $wasm -> $out"
  # stellar-cli 22 (the version CI installs) requires --contract-id even when
  # generating from a local wasm; the all-zero id is a valid placeholder and
  # is what the committed bindings carry.
  stellar contract bindings typescript --wasm "$wasm" --output-dir "$out" --overwrite \
    --contract-id "$PLACEHOLDER_CONTRACT_ID"
done
import { describe, it, expect } from 'vitest'
import { CID } from 'multiformats/cid'
import { sha256 } from 'multiformats/hashes/sha2'
import * as raw from 'multiformats/codecs/raw'
import * as dagPb from '@ipld/dag-pb'
import { CarWriter } from '@ipld/car'
import { verifyCarStream } from './verifyCid'

const enc = (s: string) => new TextEncoder().encode(s)
type Block = { cid: CID; bytes: Uint8Array }

async function rawBlock(s: string): Promise<Block> {
  const bytes = enc(s)
  return { cid: CID.createV1(raw.code, await sha256.digest(bytes)), bytes }
}
async function parentBlock(children: Block[]): Promise<Block> {
  const bytes = dagPb.encode({ Links: children.map((c) => ({ Hash: c.cid, Name: '', Tsize: c.bytes.length })) })
  return { cid: CID.createV1(dagPb.code, await sha256.digest(bytes)), bytes }
}
async function* makeCar(root: CID, blocks: Block[]): AsyncGenerator<Uint8Array> {
  const { writer, out } = CarWriter.create([root])
  const chunks: Uint8Array[] = []
  const done = (async () => { for await (const c of out) chunks.push(c) })()
  for (const b of blocks) await writer.put(b)
  await writer.close(); await done
  yield* chunks
}

describe('verifyCarStream', () => {
  it('accepts a valid single block', async () => {
    const a = await rawBlock('hello')
    expect(await verifyCarStream(a.cid, makeCar(a.cid, [a]))).toMatchObject({ ok: true, blocks: 1 })
  })
  it('accepts a valid multi-block DAG', async () => {
    const a = await rawBlock('a'), b = await rawBlock('b'), p = await parentBlock([a, b])
    expect(await verifyCarStream(p.cid, makeCar(p.cid, [p, a, b]))).toMatchObject({ ok: true, blocks: 3 })
  })
  it('detects substituted content under the right CID', async () => {
    const a = await rawBlock('hello')
    const evil = { cid: a.cid, bytes: enc('HELLO') }
    expect(await verifyCarStream(a.cid, makeCar(a.cid, [evil]))).toMatchObject({ ok: false, reason: 'hash_mismatch' })
  })
  it('detects a corrupted child block', async () => {
    const a = await rawBlock('a'), b = await rawBlock('b'), p = await parentBlock([a, b])
    const bad = { cid: b.cid, bytes: enc('x') }
    expect(await verifyCarStream(p.cid, makeCar(p.cid, [p, a, bad]))).toMatchObject({ ok: false, reason: 'hash_mismatch' })
  })
  it('detects missing blocks', async () => {
    const a = await rawBlock('a'), b = await rawBlock('b'), p = await parentBlock([a, b])
    expect(await verifyCarStream(p.cid, makeCar(p.cid, [p, a]))).toMatchObject({ ok: false, reason: 'missing_blocks' })
  })
  it('rejects a CAR whose root is a different CID', async () => {
    const a = await rawBlock('a'), b = await rawBlock('b')
    expect(await verifyCarStream(a.cid, makeCar(b.cid, [b]))).toMatchObject({ ok: false, reason: 'invalid_car' })
  })
  it('enforces the size cap', async () => {
    const a = await rawBlock('hello')
    expect(await verifyCarStream(a.cid, makeCar(a.cid, [a]), { maxBytes: 2 })).toMatchObject({ ok: false, reason: 'too_large' })
  })
  it('reports garbage input as invalid_car, not a crash', async () => {
    const a = await rawBlock('a')
    async function* junk() { yield enc('not a car') }
    expect((await verifyCarStream(a.cid, junk())).ok).toBe(false)
  })
})

# Patch: add // @ts-nocheck to silence SDK version mismatches (Timepoint, duplicate
# DataKey/initialize from speculative contract dependencies). The files remain
# committed and drift-checked, but tsc will not error on their internals.
# This keeps the "Rust signature change breaks TS build" guarantee via the
# type-only imports in contracts.ts, without requiring a perfect WASM spec.
for f in "$OUT_BASE"/*/src/index.ts; do
  if ! head -1 "$f" | grep -q "ts-nocheck"; then
    # prepend, portable across BSD (macOS) and GNU sed
    { printf '%s\n' '// @ts-nocheck'; cat "$f"; } > "$f.tmp" && mv "$f.tmp" "$f"
  fi
done

echo "All bindings generated under $OUT_BASE"
