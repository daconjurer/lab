"""Interoperability of the gateway's SiLA 2 server with the official Python `sila2` client, over TLS.

The server is the `sila_test_server` example of `lab-gateway`: the gateway's server configuration with the standard
`UnobservableCommandTest` feature. Each session makes its own CA and server certificate, following the rules the TLS
spike found (`spikes/sila-tls/README.md`).
"""

# The client builds each feature's attributes at runtime from the feature definition it fetches, which is the point of
# these tests, so the type checker cannot know them.
# pyright: reportUnknownMemberType=false, reportUnknownVariableType=false, reportAttributeAccessIssue=false

from __future__ import annotations

import datetime as dt
import ipaddress
import os
import socket
import subprocess
import time
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID
from sila2.client import SilaClient
from sila2.framework import DefinedExecutionError, SilaConnectionError

if TYPE_CHECKING:
    from collections.abc import Iterator

ROOT = Path(__file__).resolve().parents[2]
FEATURES = ROOT / "crates" / "lab-gateway" / "examples" / "features"
SILA_SERVICE = "org.silastandard/core/SiLAService/v1"
UNOBSERVABLE_COMMAND_TEST = "org.silastandard/test/UnobservableCommandTest/v1"
# The SiLA server UUID certificate extension, holding the UUID as raw ASCII bytes.
SILA_UUID_OID = x509.ObjectIdentifier("1.3.6.1.4.1.58583")
START_TIMEOUT_S = 300  # the first run compiles the example


@dataclass(frozen=True)
class Server:
    """A running test server and what a client needs to reach it."""

    host: str
    port: int
    ca_pem: bytes
    uuid: str


def make_certificates(directory: Path, server_uuid: str) -> tuple[bytes, Path, Path]:
    """Write a server certificate and key signed by a new CA; return the CA's PEM and the two paths."""
    now = dt.datetime.now(tz=dt.UTC)
    ca_key = ec.generate_private_key(ec.SECP256R1())
    ca_name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "lab test CA")])
    ca_cert = (
        x509.CertificateBuilder()
        .subject_name(ca_name)
        .issuer_name(ca_name)
        .public_key(ca_key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now)
        .not_valid_after(now + dt.timedelta(days=1))
        .add_extension(x509.BasicConstraints(ca=True, path_length=0), critical=True)
        .sign(ca_key, hashes.SHA256())
    )
    key = ec.generate_private_key(ec.SECP256R1())
    cert = (
        x509.CertificateBuilder()
        .subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost")]))
        .issuer_name(ca_name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now)
        .not_valid_after(now + dt.timedelta(days=1))
        .add_extension(
            x509.SubjectAlternativeName([x509.DNSName("localhost"), x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]),
            critical=False,
        )
        .add_extension(x509.UnrecognizedExtension(SILA_UUID_OID, server_uuid.encode("ascii")), critical=False)
        .sign(ca_key, hashes.SHA256())
    )
    cert_path = directory / "server.crt"
    key_path = directory / "server.key"
    cert_path.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    key_path.write_bytes(
        key.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption(),
        ),
    )
    return ca_cert.public_bytes(serialization.Encoding.PEM), cert_path, key_path


def wait_until_listening(host: str, port: int, deadline: float) -> None:
    """Return once a TCP connection to the server succeeds, since it prints its address before binding."""
    while True:
        try:
            with socket.create_connection((host, port), timeout=1):
                return
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.05)


@pytest.fixture(scope="session")
def server(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Server]:
    """Build and start the test server for the session, with its own CA and certificate."""
    server_uuid = str(uuid.uuid4())
    ca_pem, cert_path, key_path = make_certificates(tmp_path_factory.mktemp("tls"), server_uuid)
    env = os.environ | {"LAB_SILA_CERT": str(cert_path), "LAB_SILA_KEY": str(key_path), "LAB_SILA_UUID": server_uuid}
    process = subprocess.Popen(
        ["cargo", "run", "--quiet", "-p", "lab-gateway", "--example", "sila_test_server"],
        cwd=ROOT,
        env=env,
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdout is not None
        line = process.stdout.readline()
        assert line.startswith("listening on "), f"unexpected first line from the server: {line!r}"
        host, port = line.removeprefix("listening on ").strip().rsplit(":", 1)
        wait_until_listening(host, int(port), time.monotonic() + START_TIMEOUT_S)
        yield Server(host="localhost", port=int(port), ca_pem=ca_pem, uuid=server_uuid)
    finally:
        process.terminate()
        process.wait(timeout=10)
        if process.stdout is not None:
            process.stdout.close()


@pytest.fixture
def client(server: Server) -> Iterator[SilaClient]:
    """A client that trusts only the session's CA, as every client of a gateway does."""
    client = SilaClient(server.host, server.port, root_certs=server.ca_pem)
    yield client
    client.close()


def test_reports_the_configured_server_over_tls(client: SilaClient, server: Server) -> None:
    service = client.SiLAService
    assert service.ServerUUID.get() == server.uuid
    assert service.ServerType.get() == "LabGateway"
    assert service.ServerVersion.get() == "0.1.0"
    assert set(service.ImplementedFeatures.get()) == {SILA_SERVICE, UNOBSERVABLE_COMMAND_TEST}


def test_serves_each_feature_definition_verbatim(client: SilaClient) -> None:
    served = client.SiLAService.GetFeatureDefinition(UNOBSERVABLE_COMMAND_TEST).FeatureDefinition
    assert served == (FEATURES / "UnobservableCommandTest-v1_0.sila.xml").read_text()


def test_calls_unobservable_commands_with_and_without_parameters(client: SilaClient) -> None:
    commands = client.UnobservableCommandTest
    commands.CommandWithoutParametersAndResponses()
    assert commands.ConvertIntegerToString(12345).StringRepresentation == "12345"
    assert commands.JoinIntegerAndString(123, "abc").JoinedParameters == "123abc"
    split = commands.SplitStringAfterFirstCharacter("abcde")
    assert (split.FirstCharacter, split.Remainder) == ("a", "bcde")


def test_sets_the_server_name(client: SilaClient) -> None:
    client.SiLAService.SetServerName("renamed")
    assert client.SiLAService.ServerName.get() == "renamed"


def test_unknown_feature_is_a_defined_execution_error(client: SilaClient) -> None:
    with pytest.raises(DefinedExecutionError) as error:
        client.SiLAService.GetFeatureDefinition("org.silastandard/test/NoSuchFeature/v1")
    assert str(error.value.fully_qualified_identifier) == f"{SILA_SERVICE}/DefinedExecutionError/UnimplementedFeature"


def test_plaintext_client_cannot_connect(server: Server) -> None:
    with pytest.raises(SilaConnectionError):
        SilaClient(server.host, server.port, insecure=True)
