#!/bin/sh
# Run every TLS case against the spike server and print the results as a Markdown table.
# Exits 1 if any case does not end as expected.
set -eu
cd "$(dirname "$0")"
root=$(pwd)
uuid=2f8e7a52-6f1c-4c43-9d0e-5b1a3c7d9e01
port=${SPIKE_PORT:-50052}

(cd server && cargo build -q)
(cd client && uv sync -q)
rm -rf out
./certs.sh out/other > /dev/null 2>&1 # a CA the server's certificate does not chain to

n=0 mismatches=0
echo "| # | Case | Expected | Result | Client output |"
echo "|---|---|---|---|---|"

# run <expected ok|fail> <case> <server tls|plaintext> <host to dial> <client trust ca|other-ca|system|insecure> [certs.sh options]
run() {
    expected=$1 name=$2 mode=$3 host=$4 trust=$5
    shift 5
    n=$((n + 1))
    dir=$root/out/$n
    ./certs.sh "$dir" "$@" > /dev/null 2>&1
    if [ "$mode" = tls ]; then
        export SPIKE_CERT="$dir/server.pem" SPIKE_KEY="$dir/server.key"
    else
        unset SPIKE_CERT SPIKE_KEY
    fi
    SPIKE_PORT=$port SPIKE_UUID=$uuid server/target/debug/sila-tls-spike 2> "$dir/server.log" &
    pid=$!
    tries=0
    until nc -z 127.0.0.1 "$port" 2> /dev/null; do
        tries=$((tries + 1))
        [ $tries -lt 50 ] || { echo "server did not start, see $dir/server.log" >&2; exit 1; }
        sleep 0.2
    done
    case $trust in
        ca) flags="--ca $dir/ca.pem" ;;
        other-ca) flags="--ca $root/out/other/ca.pem" ;;
        system) flags= ;;
        insecure) flags=--insecure ;;
    esac
    # shellcheck disable=SC2086 # flags is deliberately split
    if output=$(cd client && uv run -q python spike.py "$host" "$port" $flags 2>&1); then result=ok; else result=fail; fi
    kill $pid
    wait $pid 2> /dev/null || true
    mark=
    [ "$result" = "$expected" ] || { mark=" (unexpected)"; mismatches=$((mismatches + 1)); }
    echo "| $n | $name | $expected | $result$mark | $(echo "$output" | tail -1 | sed 's/|/\\|/g') |"
}

run ok "ECDSA P-256, SAN localhost and 127.0.0.1, dial localhost" tls localhost ca --uuid $uuid
run ok "Same, dial 127.0.0.1" tls 127.0.0.1 ca --uuid $uuid
run ok "RSA 2048 key" tls localhost ca --rsa --uuid $uuid
run fail "SAN DNS:localhost only, dial 127.0.0.1" tls 127.0.0.1 ca --san DNS:localhost --uuid $uuid
run ok "No SAN, CN=localhost, dial localhost" tls localhost ca --san none --cn localhost --uuid $uuid
run ok "No UUID extension" tls localhost ca
run fail "UUID extension does not match Get_ServerUUID" tls localhost ca --uuid 00000000-0000-4000-8000-000000000000
run fail "UUID extension as a DER UTF8String" tls localhost ca --uuid-der $uuid
run fail "Client trusts another CA" tls localhost other-ca --uuid $uuid
run fail "Client uses the system trust store" tls localhost system --uuid $uuid
run fail "Insecure client, TLS server" tls localhost insecure --uuid $uuid
run fail "TLS client, plaintext server" plaintext localhost ca --uuid $uuid
run ok "Insecure client, plaintext server" plaintext localhost insecure --uuid $uuid

[ $mismatches -eq 0 ] || { echo "$mismatches case(s) unexpected" >&2; exit 1; }
