#!/bin/sh
# Create a CA (once per output directory) and a server certificate signed by it.
#
# Usage: certs.sh <out dir> [options]
#   --rsa            RSA 2048 server key instead of ECDSA P-256
#   --cn NAME        subject CN (default lab-spike)
#   --san LIST       subjectAltName (default DNS:localhost,IP:127.0.0.1); "none" to leave it out
#   --uuid UUID      SiLA server UUID extension (OID 1.3.6.1.4.1.58583), value as raw ASCII
#   --uuid-der UUID  the same extension, but with the value DER-encoded as a UTF8String
#
# Writes ca.key, ca.pem, server.key and server.pem.
set -eu

out=$1
shift
key=ec cn=lab-spike san=DNS:localhost,IP:127.0.0.1 uuid_ext=
while [ $# -gt 0 ]; do
    case $1 in
        --rsa) key=rsa ;;
        --cn) cn=$2; shift ;;
        --san) san=$2; shift ;;
        --uuid) uuid_ext="DER:$(printf %s "$2" | od -An -tx1 | tr -d ' \n')"; shift ;;
        --uuid-der) uuid_ext="ASN1:UTF8String:$2"; shift ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

mkdir -p "$out"
cd "$out"

genkey() {
    if [ "$1" = rsa ]; then
        openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$2"
    else
        openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$2"
    fi
}

{
    printf '[req]\ndistinguished_name = dn\nprompt = no\n[dn]\nCN = lab spike CA\n'
    printf '[ca]\nbasicConstraints = critical,CA:TRUE\nkeyUsage = critical,keyCertSign,cRLSign\n'
    printf 'subjectKeyIdentifier = hash\n'
    printf '[server]\nbasicConstraints = critical,CA:FALSE\nkeyUsage = critical,digitalSignature\n'
    printf 'extendedKeyUsage = serverAuth\nsubjectKeyIdentifier = hash\nauthorityKeyIdentifier = keyid\n'
    [ "$san" = none ] || printf 'subjectAltName = %s\n' "$san"
    [ -z "$uuid_ext" ] || printf '1.3.6.1.4.1.58583 = %s\n' "$uuid_ext"
} > openssl.cnf

if [ ! -f ca.pem ]; then
    genkey ec ca.key
    openssl req -x509 -new -config openssl.cnf -extensions ca -key ca.key -days 365 -out ca.pem
fi

genkey "$key" server.key
openssl req -new -config openssl.cnf -key server.key -subj "/CN=$cn" -out server.csr
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -days 365 \
    -extfile openssl.cnf -extensions server -out server.pem 2> /dev/null
rm server.csr openssl.cnf
