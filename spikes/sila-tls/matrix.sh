#!/bin/sh
# Run every TLS case against the spike server and print the results as a Markdown table.
# Exits 1 if any case does not end as expected.
set -eu
cd "$(dirname "$0")"
root=$(pwd)
uuid=2f8e7a52-6f1c-4c43-9d0e-5b1a3c7d9e01
other_uuid=00000000-0000-4000-8000-000000000000
port=${SPIKE_PORT:-50052}

(cd server && cargo build -q)
(cd client && uv sync -q)
rm -rf out
./certs.sh out/other > /dev/null 2>&1 # a CA the server's certificate does not chain to

n=0 mismatches=0
rows=$root/out/results.tsv
printf '#\tCase\tExpected\tResult\tClient output\n' > "$rows"

# run <expected ok|fail> <server tls|plaintext> <host to dial> <client trust ca|other-ca|system|insecure> <certs.sh options> <case>
run() {
    expected=$1 mode=$2 host=$3 trust=$4 certs=$5 name=$6
    n=$((n + 1))
    dir=$root/out/$n
    # shellcheck disable=SC2086 # certs holds several options
    ./certs.sh "$dir" $certs > /dev/null 2>&1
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
    last=$(echo "$output" | tail -1 | tr '\t' ' ' | sed 's/|/\\|/g')
    printf '%s\t%s\t%s\t%s\t%s\n' "$n" "$name" "$expected" "$result$mark" "$last" >> "$rows"
    printf . >&2
}

# expected  server     dial       trust     certs.sh options                          case
run ok      tls        localhost  ca        "--uuid $uuid"                            "ECDSA P-256, SAN localhost and 127.0.0.1, dial localhost"
run ok      tls        127.0.0.1  ca        "--uuid $uuid"                            "Same, dial 127.0.0.1"
run ok      tls        localhost  ca        "--rsa --uuid $uuid"                      "RSA 2048 key"
run fail    tls        127.0.0.1  ca        "--san DNS:localhost --uuid $uuid"        "SAN DNS:localhost only, dial 127.0.0.1"
run ok      tls        localhost  ca        "--san none --cn localhost --uuid $uuid"  "No SAN, CN=localhost, dial localhost"
run ok      tls        localhost  ca        ""                                        "No UUID extension"
run fail    tls        localhost  ca        "--uuid $other_uuid"                      "UUID extension does not match Get_ServerUUID"
run fail    tls        localhost  ca        "--uuid-der $uuid"                        "UUID extension as a DER UTF8String"
run fail    tls        localhost  other-ca  "--uuid $uuid"                            "Client trusts another CA"
run fail    tls        localhost  system    "--uuid $uuid"                            "Client uses the system trust store"
run fail    tls        localhost  insecure  "--uuid $uuid"                            "Insecure client, TLS server"
run fail    plaintext  localhost  ca        "--uuid $uuid"                            "TLS client, plaintext server"
run ok      plaintext  localhost  insecure  "--uuid $uuid"                            "Insecure client, plaintext server"

echo >&2

# Print the rows as a Markdown table with padded columns, readable in a terminal as well as rendered.
awk -F '\t' '
    { for (i = 1; i <= NF; i++) { cell[NR, i] = $i; if (length($i) > width[i]) width[i] = length($i) } }
    END {
        for (r = 1; r <= NR; r++) {
            line = "|"
            for (i = 1; i <= NF; i++) line = line sprintf(" %-" width[i] "s |", cell[r, i])
            print line
            if (r > 1) continue
            line = "|"
            for (i = 1; i <= NF; i++) { dashes = ""; for (j = 0; j < width[i]; j++) dashes = dashes "-"; line = line " " dashes " |" }
            print line
        }
    }' "$rows"

[ $mismatches -eq 0 ] || { echo "$mismatches case(s) unexpected" >&2; exit 1; }
