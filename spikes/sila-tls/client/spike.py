"""Connect to the spike server with the official sila2 client and exercise SiLAService.

Prints "ok" on success; on failure, the exception type and message, and exits 1.
"""

import argparse
import sys
import warnings
from pathlib import Path

from sila2.client import SilaClient

FEATURE_ID = "org.silastandard/core/SiLAService/v1"
FDL = Path(__file__).parent.parent / "proto" / "SiLAService-v1_0.sila.xml"


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("host")
    p.add_argument("port", type=int)
    p.add_argument("--ca", type=Path, help="PEM file of the CA to trust")
    p.add_argument("--insecure", action="store_true", help="plaintext, no TLS")
    a = p.parse_args()

    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        try:
            root_certs = a.ca.read_bytes() if a.ca else None
            client = SilaClient(
                a.host, a.port, root_certs=root_certs, insecure=a.insecure
            )
            svc = client.SiLAService
            assert svc.ImplementedFeatures.get() == [FEATURE_ID]
            svc.SetServerName("spike")
            assert svc.ServerName.get() == "spike"
            assert (
                svc.GetFeatureDefinition(FEATURE_ID).FeatureDefinition
                == FDL.read_text()
            )
        except Exception as e:  # noqa: BLE001 - any failure is a result to report
            print(f"{type(e).__name__}: {' '.join(str(e).split())[:160]}")
            sys.exit(1)
    print("ok" + "".join(f"; warning: {w.message}" for w in caught))


if __name__ == "__main__":
    main()
