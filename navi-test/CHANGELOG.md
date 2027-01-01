# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
## [0.2.0] - 2027-01-01

### Miscellaneous
- mark examples/test-crates as publish = false by @elcoosp ([8a8599f](https://github.com/elcoosp/navi/commit/8a8599fcab73c4d07a5df4016221390e6e833d10))
- adapt integration test dependencies for headless execution by @elcoosp ([2da7840](https://github.com/elcoosp/navi/commit/2da784003ea974a5b4a4f50080625c28a165958d))
- explicitly enable gpui test-support feature by @elcoosp ([13608b3](https://github.com/elcoosp/navi/commit/13608b3aa9ba4ff9363d7a6634daa3ca84262df5))
- bump all crate versions to 0.2.0 using workspace version by @elcoosp in [#2](https://github.com/elcoosp/navi/pull/2) ([7e7fcf9](https://github.com/elcoosp/navi/commit/7e7fcf93ca75679f10cd18ac7eb8821cd3d8bb70))

### Refactor
- update codegen for core/adapter split by @elcoosp in [#2](https://github.com/elcoosp/navi/pull/2) ([aafec04](https://github.com/elcoosp/navi/commit/aafec041ac9d91689d54439a046b24e805c5bfae))

### Testing
- pin loader outcomes and route context end to end by @elcoosp in [#67](https://github.com/elcoosp/navi/pull/67) ([7b8fdc6](https://github.com/elcoosp/navi/commit/7b8fdc6f4ae6925989b389612f321a645143c0ba))
- invoke the quoin node seams headlessly by @elcoosp in [#66](https://github.com/elcoosp/navi/pull/66) ([d0d6aa0](https://github.com/elcoosp/navi/commit/d0d6aa0704d86ea6594e2f0b21872e84a9823274))
- pin router state seams headlessly by @elcoosp in [#66](https://github.com/elcoosp/navi/pull/66) ([1528ed2](https://github.com/elcoosp/navi/commit/1528ed266f60e753ecff543db3f4a4c6590a1542))
- pin intent-preload cancellation semantics by @elcoosp in [#65](https://github.com/elcoosp/navi/pull/65) ([a6097cd](https://github.com/elcoosp/navi/commit/a6097cdc326ec112df2614af85b9d9d9f83c6f37))
- pin waterfall deferral, release and drop semantics by @elcoosp in [#64](https://github.com/elcoosp/navi/pull/64) ([55dfe56](https://github.com/elcoosp/navi/commit/55dfe560cbea6208700015f01057654d838d6d10))
- initialize loader_mode in coverage route fixture by @elcoosp in [#64](https://github.com/elcoosp/navi/pull/64) ([eb34476](https://github.com/elcoosp/navi/commit/eb34476732e1760b9e02a71304fdc537913136b2))
- pin Navigator invalidate and abort surface by @elcoosp in [#63](https://github.com/elcoosp/navi/pull/63) ([ad0da80](https://github.com/elcoosp/navi/commit/ad0da80a6e529d00fce0353c0aa604ebc24fe285))
- extend coverage node factory for new fields by @elcoosp in [#61](https://github.com/elcoosp/navi/pull/61) ([4b4e142](https://github.com/elcoosp/navi/commit/4b4e142a7090e82f2e0e5a55888ff25ca1b9d0a9))
- pin search resolution and blocker messages by @elcoosp in [#61](https://github.com/elcoosp/navi/pull/61) ([650839c](https://github.com/elcoosp/navi/commit/650839c81ee487705f08794a339f26e5de02dc92))
- pin loader cancellation and error-boundary behavior by @elcoosp in [#60](https://github.com/elcoosp/navi/pull/60) ([c6386c3](https://github.com/elcoosp/navi/commit/c6386c35976e36e3aa58c6e6e959f5d5e555989f))
- pin loader status lifecycle and parallel loaders by @elcoosp in [#59](https://github.com/elcoosp/navi/pull/59) ([ebf36cf](https://github.com/elcoosp/navi/commit/ebf36cf6b51940b9b66503d660d4ff86e6eb906d))
- pin lifecycle hooks and suspense timing by @elcoosp in [#58](https://github.com/elcoosp/navi/pull/58) ([6cf39df](https://github.com/elcoosp/navi/commit/6cf39df8eafa2079a1e7e42ad4691a1de4c9332b))
- pin notFoundMode rendering and loaderDeps keys by @elcoosp in [#57](https://github.com/elcoosp/navi/pull/57) ([84846b6](https://github.com/elcoosp/navi/commit/84846b65a7db452ebcdcb1f55de9a51e5ec33444))
- adapt factories to search-aware signature by @elcoosp in [#57](https://github.com/elcoosp/navi/pull/57) ([beca596](https://github.com/elcoosp/navi/commit/beca596db24afdf4dd3ec864a93f622d3fe462b8))
- drive optional-segment tree through RouterCore by @elcoosp in [#56](https://github.com/elcoosp/navi/pull/56) ([74ea386](https://github.com/elcoosp/navi/commit/74ea386bbb45ab64229101d5518db1f497fa027c))
- deploy comprehensive headless integration regression suites by @elcoosp ([a5a82e7](https://github.com/elcoosp/navi/commit/a5a82e7701b3c888383661a370a51709d75b9325))
- deploy comprehensive headless integration regression suites by @elcoosp ([51c9e93](https://github.com/elcoosp/navi/commit/51c9e93cbf7a1817d7f8592b2d96498517b924a3))
- deploy headless integration test suites over queued hosts by @elcoosp ([99ba18f](https://github.com/elcoosp/navi/commit/99ba18fd194b16fbb262252e0b5108a377154a8a))
- expand integration tests: macro expansion, RouterState, transactions, events by @elcoosp ([c14642f](https://github.com/elcoosp/navi/commit/c14642fbad071d49b8e6cc26c46e8d40a289a1c4))
- fix optional segment skipped test assertions by @elcoosp ([f8ce755](https://github.com/elcoosp/navi/commit/f8ce7555df911fd9459d1cd95a5cbbf0daf7311a))

### build
- add quoin-core dev-dependency for timers by @elcoosp in [#58](https://github.com/elcoosp/navi/pull/58) ([6b9734c](https://github.com/elcoosp/navi/commit/6b9734c07bce94ecc8311adf8f9e4be9f80affdf))
- add dependencies for expanded integration test suite by @elcoosp ([c771d5c](https://github.com/elcoosp/navi/commit/c771d5c9ac1f49e95144c5fff10d6bab5a547e92))
**Full Changelog**: https://github.com/elcoosp/navi/releases/tag/v0.2.0
