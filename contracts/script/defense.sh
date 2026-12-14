#!/bin/bash
set -euo pipefail
# Run from the repository root. No wallet, persistent state or external RPC.
export PATH="$PWD/.local/foundry/node_modules/.bin:$PATH"
export ETH_RPC_URL=http://127.0.0.1:19547
anvil --silent --host 127.0.0.1 --chain-id 31337 --port 19547 > /dev/null 2>&1 &
node_pid=$!
trap 'kill "$node_pid" 2>/dev/null || true' EXIT
sleep 1
kill -0 "$node_pid"
test "$(cast chain-id)" = 31337
accounts=$(cast rpc eth_accounts)
account() { echo "$accounts" | python3 -c 'import sys,json;print(json.load(sys.stdin)[int(sys.argv[1])])' "$1"; }
admin=$(account 0)
publisher=$(account 1)
guardian=$(account 2)
treasury=$(account 3)
recipient=$(account 4)
relayer=$(account 5)
deploy() {
  forge create --root contracts --rpc-url "$ETH_RPC_URL" --unlocked --from "$admin" --broadcast "$1" --constructor-args "${@:2}" | awk '/Deployed to:/ {print $3}'
}
registry=$(deploy src/BatchRegistry.sol:BatchRegistry "$admin" "$publisher")
echo "Registry $registry"
batch=$(cast keccak demo-batch)
root=$(cast keccak demo-root)
token=$(deploy src/SagappsToken.sol:SagappsToken "$treasury")
dist=$(deploy src/Distributor.sol:Distributor "$token" "$registry" "$admin" "$publisher" "$guardian")
echo "Token $token distributor $dist"
test "$(cast call "$token" 'decimals()(uint8)')" = 6
test "$(cast call "$token" 'totalSupply()(uint256)' | cut -d' ' -f1)" = 1000000000000
send() { cast send --unlocked --from "$@" --json | python3 -c 'import json,sys;r=json.load(sys.stdin);assert r["status"]=="0x1";print(r["transactionHash"])'; }
echo "Anchor the synthetic proof batch"
send "$publisher" "$registry" 'anchorBatch(bytes32,bytes32)' "$batch" "$root"
test "$(cast call "$registry" 'rootOf(bytes32)(bytes32)' "$batch")" = "$root"
evidence=$(cast keccak "$(cast abi-encode 'f((bytes32,bytes32)[])' "[($batch,$root)]")")
echo "Transfer 35 test SGP from the treasury to the distributor"
send "$treasury" "$token" 'transfer(address,uint256)' "$dist" 35000000
epoch=$(cast keccak demo-epoch)
payout=$(cast keccak demo-payout)
inner=$(cast keccak "$(cast abi-encode 'f(bytes32,uint256,address,bytes32,bytes32,address,uint256)' "$(cast keccak SAGAPPS_PAYOUT_V1)" 31337 "$dist" "$epoch" "$payout" "$recipient" 7000000)")
echo "Open an epoch reserving 7 test SGP"
send "$publisher" "$dist" 'openEpoch(bytes32,bytes32,uint256,bytes32,bytes32)' "$epoch" "$(cast keccak "$inner")" 7000000 "$evidence" "$(cast keccak demo-policy)"
echo "Relay the committed payment to a separate recipient"
send "$relayer" "$dist" 'pay(bytes32,bytes32,address,uint256,bytes32[])' "$epoch" "$payout" "$recipient" 7000000 '[]'
cast rpc anvil_mine 0xc >/dev/null
test "$(cast call "$dist" 'isPaid(bytes32)(bool)' "$payout")" = true
test "$(cast call "$token" 'balanceOf(address)(uint256)' "$recipient" | cut -d' ' -f1)" = 7000000
test "$(cast call "$dist" 'reserved()(uint256)')" = 0
test "$(cast call "$token" 'balanceOf(address)(uint256)' "$dist" | cut -d' ' -f1)" = 28000000
echo 'Recipient balance 7.000000 test SGP'
echo 'Distributor balance 28.000000 test SGP, reserved 0.000000'
if replay=$(cast call "$dist" 'pay(bytes32,bytes32,address,uint256,bytes32[])' "$epoch" "$payout" "$recipient" 7000000 '[]' 2>&1); then
  echo "Unexpected replay success" >&2
  exit 1
fi
grep -qiE "$(cast sig 'AlreadyPaid()')|AlreadyPaid" <<<"$replay"
echo 'Duplicate payment rejected (AlreadyPaid). Stopping the local chain.'
