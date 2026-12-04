# Receipt provenance

Date: 2026-12-04/05 (+0700). Host: shared workstation, load 2.2–3.8 during runs.

Runtime: `ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1`
(sha256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`).

## Binaries

| arm | sha256 | linked native lib |
|---|---|---|
| main, hash-bound rebuild (`03002241`) | `37142a36de1b628f2009dc5ed85902c28b486e48931fe441c741e697fe43d9f8` | 0.8.1 `f9d83ee1…` |
| main, earlier build of the same source (runs 1–2) | not preserved: that path was rebuilt with the E1 candidate; run 3 is the hash-bound receipt | 0.8.1 `f9d83ee1…` |
| pre-merge `b463708e` (+ instrumentation) | `1de973993682f87d795c8c4212095d2c1de88dcf8d330a75942ed45483e80635` | 0.8.0 `5093c7d7…` |
| pre-merge rust + 0.8.1 native | `1de97399…` (same binary, 0.8.1 `.so` beside it) | 0.8.1 `f9d83ee1…` |
| E1 candidate (per-commit branch, instrumented) | `5e5f38f6b8115eb8cb4f0234a5c063c0094625dcc4acf178519e5ab2a9097c49` | 0.8.1 `f9d83ee1…` |
| clean recovery branch `recovery/e1-bounded-20261204` | `858a200dfe96156a3b02b13275a83c7f7ac295ff8f2462c40c22379f4ab6b79f` | 0.8.1 `f9d83ee1…` |
| ablation variants B/C (temporary builds of `03002241`) | not preserved; patches described in D3 §5b | 0.8.1 `f9d83ee1…` |

## Files

| file | sha256 |
|---|---|
| `clean-branch-bounded-check.out` | `47227bb42bde1a9f17a65bd9a698bce690e295885a0ccc1c3ba42cfd50f98639` |
| `e1-bounded4-seq2.out` | `f27bc4519375ffa47b9d569a2c0796497b420534866706953b0e74a9278a07c5` |
| `e1-bounded4-seq3.out` | `0110e20b2893a65db072df8d8b5fd13a906938d2fca315fc7287eba8c87cb106` |
| `e1-bounded4-seq4.out` | `1b81a8c750a99fc2ad802add572a6b681052d0bab5267a35a99364b1dc4663a8` |
| `e1-bounded4.out` | `ce80c0fb81aed942eb55e2481545a9a1019cd79d6952797bac9004c5fde875b5` |
| `e1-bounded4.time` | `918bbe2b6510b5666bf39499f8eeb23b77734e769d80946df9e21e841a2424e4` |
| `e1-immediate.out` | `61edb7a6f6f984d64ae5b57a399dfcc3e2172965ea2ac27c5845e705007d9c70` |
| `e1-immediate.time` | `d92888db59e4d9bc45293776f042f9d4d21bcdd644a7cd91e37a29f8844eb521` |
| `lineshift-main.out` | `af84565fa26553aa5c4779449e975728229587644379277e7875b9f044352e5b` |
| `lineshift-main.time` | `3bb459ccb251cd31d65c9c7d6d7eec3f9e616899aee32ed12c681d6f46d7d736` |
| `main-081.out` | `8d64c7a8e40a1cb80268b1051a477028fd0809d7b6ca162ea319faabf25839f3` |
| `main-081.time` | `5a4cf7bcc10c2de2270f7780fbcb4f6d9fda835e31d936970271e30cfc5bfe15` |
| `main-081b.out` | `9eb5f42798d5a438ef731c96a20ea6bd6342cd0a0d0d2152984330eb0a5adf5a` |
| `main-081b.time` | `fcf194a0d3730025b79522ad661825107d3d9352a9f57fd135c842be8853cbc3` |
| `main-clean-081.out` | `2918b8321184b0a709bacea5a220e3d91b29012668054d1b668b84b99615765f` |
| `main-clean-081.time` | `14b815b1ee8d0523c3734447237bec087a62f802af1426fed13dd828043a93b8` |
| `noop-floor-rss.txt` | `deea2f3da299d8a81f082416f4bdabc78de1da375e56d6fc4e8dc4f062ca3989` |
| `noop-main-clean-081.out` | `d3abfa3a5df0d0732a81ccb6fc2cbac87d1eb8f6138ca66ca090fee6fd8d33b5` |
| `noop-main-clean-081.time` | `b4ff871b8224c35d56586fa26b7b534bec230009bdaee0b4e79814728ee95fe5` |
| `noop-main.out` | `589e276601e3068c4607b14e69d21b926076e179cdf36c6c83b8c9a10a997674` |
| `noop-main.time` | `0ff9dcb925d56fcf6d2d3ad173f3e1fea1e066dd82c77ff9ab2e0a6cf03ca4f8` |
| `noop-premerge-080.out` | `626d5da4c3bc520f81120abeeebfd992350bfbc026d75c7bd7dd7ef83aeffb05` |
| `noop-premerge-080.time` | `3b5c6a8d1ff63a2e2c3580b95a206023c88a163b31ea43f8bc1f4a8fa528ad51` |
| `noop-verify-ablation.txt` | `60f98e6dd3dcf578a6f12b8633c339d4c8b4e220b1c4c71a46f1597b672c0345` |
| `parity-fts-1-deferred.files.txt` | `e8f1b395a0d79314f70460b1eb374863260a0acd63935a41f0ab53d7afbe0117` |
| `parity-fts-1-optimized.files.txt` | `e8f1b395a0d79314f70460b1eb374863260a0acd63935a41f0ab53d7afbe0117` |
| `parity-fts-2-deferred.files.txt` | `70b09999aafb962101dfc0f14ca678e81dd29fa7fc1079c5ef0fe0a876288777` |
| `parity-fts-2-optimized.files.txt` | `70b09999aafb962101dfc0f14ca678e81dd29fa7fc1079c5ef0fe0a876288777` |
| `parity-fts-3-deferred.files.txt` | `465806529f48c8843d6567a386533d297ec1e40f54a1fd525a84b6e140fd3f47` |
| `parity-fts-3-optimized.files.txt` | `465806529f48c8843d6567a386533d297ec1e40f54a1fd525a84b6e140fd3f47` |
| `parity-fts-4-deferred.files.txt` | `6a241791d799438281dd0a0776d9c7646f1d004e80e5d240fa8abd989ee52a12` |
| `parity-fts-4-optimized.files.txt` | `6a241791d799438281dd0a0776d9c7646f1d004e80e5d240fa8abd989ee52a12` |
| `parity-hybrid-1-deferred.files.txt` | `73dc1e0a4e2f1a7e9bc35fd029b7bb6d07ef79e9d322c46e39a9268ad5f8329a` |
| `parity-hybrid-1-optimized.files.txt` | `e5668d52bfa7d4147041c1545a42a908a3b6e9970a4d76ccb1a22125cf58e962` |
| `parity-hybrid-2-deferred.files.txt` | `fcd628e7966b4502a23abd42fe0578960da96e2f3fd896b998bdae9a122a5153` |
| `parity-hybrid-2-optimized.files.txt` | `fcd628e7966b4502a23abd42fe0578960da96e2f3fd896b998bdae9a122a5153` |
| `parity-hybrid-3-deferred.files.txt` | `4befe76f6c52a51e390a3c885e9fd16c4515c6a13f469a108bc044dd923d9c18` |
| `parity-hybrid-3-optimized.files.txt` | `4befe76f6c52a51e390a3c885e9fd16c4515c6a13f469a108bc044dd923d9c18` |
| `parity-hybrid-4-deferred.files.txt` | `058986ac5faecc47dd5e34b2337ca355d1c80d6461b0580a1db470da026f847c` |
| `parity-hybrid-4-optimized.files.txt` | `058986ac5faecc47dd5e34b2337ca355d1c80d6461b0580a1db470da026f847c` |
| `parity-vector-1-deferred.files.txt` | `b0095d31e2582670d9212a6d278d91c72f16ea21238faa833648ba4f98edc4ac` |
| `parity-vector-1-optimized.files.txt` | `00120cefe8a8b394668d0467d57bcf2d3a769d2f8234144dc45aba465eaa834c` |
| `parity-vector-2-deferred.files.txt` | `445401e7cf78b8b0b5b7a1fe4eab839cbefb55d22a75aebeb4c388e6c69de4a2` |
| `parity-vector-2-optimized.files.txt` | `445401e7cf78b8b0b5b7a1fe4eab839cbefb55d22a75aebeb4c388e6c69de4a2` |
| `parity-vector-3-deferred.files.txt` | `067a6759137b88565456a50eedd211154952d86c8a755665ba3ece829274e273` |
| `parity-vector-3-optimized.files.txt` | `067a6759137b88565456a50eedd211154952d86c8a755665ba3ece829274e273` |
| `parity-vector-4-deferred.files.txt` | `6090389c8ec7a0ae28bd3e2bdfee387184894426fb2df70c1c18880d35369f83` |
| `parity-vector-4-optimized.files.txt` | `6090389c8ec7a0ae28bd3e2bdfee387184894426fb2df70c1c18880d35369f83` |
| `premerge-080.out` | `2fec6e7d2e0694cbb6f571ba8362f774b9cd8a2a6f91cae9b4536a131089b301` |
| `premerge-080.time` | `4d6ca75fe9a9784afd7e0d816b9ac00721357255636c0e5ade9680af5be9cda5` |
| `premerge-080b.out` | `3e271751708c5db4702c674f2b4cf4f7e926c22707c2a4994c738284be6f9cde` |
| `premerge-080b.time` | `17c8f0388a1fdf26e03dccc35c925399a86a6bcaa847233edc9f7292b93c8d26` |
| `premerge-081.out` | `c9267c6c093ee0ef05965abfbaf438c0cbd8dd92b962668b86c3ac5d12f56571` |
| `premerge-081.time` | `e3b174418e712756eee0160d7841d5bee4116c065edc68e9874b4a609462833a` |
| `run_arm.sh` | `ffdc2c0e13c58a977a9efcbdb4606f6e00bada070bb84e817f79353b82c0ef89` |
| `ws2-bounded4.out` | `099ab5e46c76371328ad396507aa2d74721ff2236f2418912382a10508efaf0f` |
| `ws2-bounded4.time` | `10c818d6766cefd4108244f625e0e52be223e85c278a62206284bb46c544aaa3` |
| `ws2-catchup.out` | `a4d9439ca9837d92ed9807fe6047606be26ddc1d8da29b5eefa204167d7b754a` |
| `ws2-cold-main.out` | `1e88c854132d003891f0c302552383b57887c80916e78bbd5724dbdd9482ab71` |
| `ws2-cold-main.time` | `ffd1108da7283c40a060cfa2670455b344558470da7c3f564ad1a474b3eeed58` |
| `ws2-lineshift-main.out` | `d0d083a7aac95266b9e338d09f2560320dd85a22ba410f117e1cf8d9bec74923` |
| `ws2-lineshift-main.time` | `90e5828c7831908d369c06846493cb2c0de97c24aec35c8f6edb3d42e8774116` |
| `ws2-noop-main.out` | `425c657db8710e3a24601f3db2d3df6ba59dbe4d3b620c11b262c87089e2f6d9` |
| `ws2-noop-main.time` | `52b6a95f0266c89080b1d4f0a958ae8309b4a283edbbda2cf284c10ecb3c4e76` |
