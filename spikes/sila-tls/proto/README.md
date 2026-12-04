# Vendored SiLA 2 files

From the official [sila_base](https://gitlab.com/SiLA2/sila_base) repo at commit `58290aab68172dcab4ce52d74478b9b97910964f`, MIT licensed (`LICENSE-sila_base`).

- `SiLAFramework.proto`: `protobuf/SiLAFramework.proto`, unchanged.
- `SiLAService-v1_0.sila.xml`: `feature_definitions/org/silastandard/core/SiLAService-v1_0.sila.xml`, unchanged; the server returns it verbatim.
- `SiLAService.proto`: generated from that FDL with the repo's own XSLT:
  `xsltproc xslt/fdl2proto.xsl feature_definitions/org/silastandard/core/SiLAService-v1_0.sila.xml`
