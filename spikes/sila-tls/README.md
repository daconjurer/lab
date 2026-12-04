# Spike: SiLA 2 over TLS

**Question:** can the official Python `sila2` client talk to a Rust server on tonic over TLS, with certificates from our own CA, and what does it require of those certificates?

**Answer:** yes, with nothing beyond tonic's `ServerTlsConfig` on the server.
The client checks the host name against the certificate's SAN, and the server UUID against a SiLA-specific certificate extension whose encoding is easy to get wrong.
The rules the gateway and the compose stack follow are [below](#certificate-rules).

## What is here

| Path | What it is |
|---|---|
| `certs.sh` | Creates a CA and a server certificate signed by it with `openssl`, in POSIX `sh`: ECDSA or RSA key, chosen SAN and CN, and the SiLA server UUID extension in either encoding. |
| `server/` | A tonic server with rustls that implements only the mandatory `SiLAService` feature and serves its FDL verbatim. |
| `client/` | A `uv` project on the official `sila2` client: connects, lists features, calls `SetServerName`, reads the name back and fetches the FDL. |
| `proto/` | The framework proto and `SiLAService` FDL from the official `sila_base` repo, and the proto generated from that FDL; see `proto/README.md`. |
| `matrix.sh` | Runs every case below and exits non-zero if any ends differently than expected. |

## Run it

Needs Rust, `uv`, `openssl` and `nc`.

```sh
./matrix.sh
```

## Results

Run on 2026-12-04 on macOS arm64, with `sila2` 0.14.0 on Python 3.13 (grpcio 1.86.0, cryptography 51.0.1), tonic 0.14.9 with rustls 0.23 (ring), and OpenSSL 4.0.3.
"ok" means the client connected and every call returned what it should.

| #  | Case                                                     | Expected | Result | Client output                                                                                  |
| -- | -------------------------------------------------------- | -------- | ------ | ---------------------------------------------------------------------------------------------- |
| 1  | ECDSA P-256, SAN localhost and 127.0.0.1, dial localhost | ok       | ok     | ok                                                                                             |
| 2  | Same, dial 127.0.0.1                                     | ok       | ok     | ok                                                                                             |
| 3  | RSA 2048 key                                             | ok       | ok     | ok                                                                                             |
| 4  | SAN DNS:localhost only, dial 127.0.0.1                   | fail     | fail   | SilaConnectionError: UNAVAILABLE - Failed to establish connection to the server                |
| 5  | No SAN, CN=localhost, dial localhost                     | ok       | ok     | ok                                                                                             |
| 6  | No UUID extension                                        | ok       | ok     | ok; warning: Server certificate is missing the extension 1.3.6.1.4.1.58583 to specify its UUID |
| 7  | UUID extension does not match Get_ServerUUID             | fail     | fail   | RuntimeError: Server UUID does not match the UUID specified in the server certificate          |
| 8  | UUID extension as a DER UTF8String                       | fail     | fail   | ValueError: badly formed hexadecimal UUID string                                               |
| 9  | Client trusts another CA                                 | fail     | fail   | SilaConnectionError: UNAVAILABLE - Failed to establish connection to the server                |
| 10 | Client uses the system trust store                       | fail     | fail   | SilaConnectionError: UNAVAILABLE - Failed to establish connection to the server                |
| 11 | Insecure client, TLS server                              | fail     | fail   | SilaConnectionError: UNAVAILABLE - Failed to establish connection to the server                |
| 12 | TLS client, plaintext server                             | fail     | fail   | SSLError: [SSL: WRONG_VERSION_NUMBER] wrong version number (_ssl.c:1032)                       |
| 13 | Insecure client, plaintext server                        | ok       | ok     | ok                                                                                             |

What the results show:

- **Host name.** gRPC checks the dialled name against the SAN (case 4), and falls back to the CN when there is no SAN at all (case 5).
  Other TLS stacks, rustls among them, do not fall back, so our certificates always carry a SAN.
- **Server UUID.** With the CA given, the client first opens a separate, unverified TLS connection to read extension `1.3.6.1.4.1.58583`, and refuses to connect if it differs from `Get_ServerUUID` (case 7).
  The client expects the extension's value to be the UUID's ASCII bytes, as `sila2`'s own server writes it.
  openssl's usual `ASN1:UTF8String:` syntax wraps the value in a DER header, which makes the client crash with a `ValueError` (case 8).
  Without the extension, the client only warns (case 6).
- **`cryptography` is needed for the UUID check.** It is an optional extra; with plain `sila2` the client skips the check silently, so cases 7 and 8 connect.
  This project depends on `sila2[cryptography]`.
- **No silent fallback.** A plaintext client cannot reach a TLS server, and the other way round (cases 11 and 12); in case 12 the UUID check's own TLS connection fails first, with an `SSLError` instead of a gRPC error.
- **Both key types work** (cases 1 and 3), and the extra TLS connection works against tonic even though it offers no ALPN.

## Certificate rules

For the gateway's certificate, created by the compose stack:

1. Sign it with the stack's own CA, and give that CA to every client; the system trust store is not used.
2. Put every name a client dials in the SAN: the compose service name, `localhost` and `127.0.0.1`.
3. Use an ECDSA P-256 key.
4. Add extension `1.3.6.1.4.1.58583` with the gateway's server UUID as raw ASCII bytes; with openssl, `1.3.6.1.4.1.58583 = DER:<hex of the UUID string>`, as `certs.sh --uuid` does.
5. The UUID in the certificate and the one the gateway reports must be the same value, so the stack fixes it once and passes it to both.

## Not covered

Mutual TLS, discovery, SiLA error encoding, and the `sila2-rs` API.
