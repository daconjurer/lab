# SiLA 2 test features

From the official [sila_base](https://gitlab.com/SiLA2/sila_base) repo at commit `58290aab68172dcab4ce52d74478b9b97910964f`, unchanged, MIT licensed (`LICENSE-sila_base`): `feature_definitions/org/silastandard/test/`.

They are the features the SiLA interoperability tests use, so any SiLA 2 client already knows them.
`build.rs` generates their code, and only the `sila_test_server` example includes it, so the gateway never carries them.
